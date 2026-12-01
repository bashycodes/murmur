//! The script sink of a voice action (D125): run the program or script the
//! user picked with the action's envelope as JSON on stdin.
//!
//! * No shell: the program is spawned directly (`CreateProcessW`), with
//!   [`CREATION_FLAGS`] (no console window). The dictation goes only on
//!   stdin, never in the arguments or the environment, so text like
//!   `"; rm -rf` stays data. (Windows itself runs a `.bat`/`.cmd` through
//!   `cmd.exe`; with no arguments that is safe.)
//! * Interpreter by extension ([`command_line`]): `.py` → the `py -3`
//!   launcher, else `python.exe` on PATH but never the Microsoft Store stub;
//!   `.ps1` → PowerShell; `.js` → node; anything else runs itself.
//! * The script's folder is the working directory; the environment is the
//!   user's (secrets come from there) plus `MURMUR_ACTION_ID`,
//!   `MURMUR_ACTION_NAME` and `PYTHONUTF8=1`. No Murmur secret is passed.
//! * [`TIMEOUT`]: then the whole tree is killed (a Job object with
//!   `KILL_ON_JOB_CLOSE`; a process group elsewhere). Whatever the script
//!   left running is killed when it exits too, unless it broke away from
//!   the job on purpose (`BREAKAWAY_OK`).
//! * Bar ([`outcome`]): exit 0 → the first line it printed; otherwise
//!   `Script failed (exit N): <first stderr line>`. At most [`CAP`] bytes
//!   of each stream are kept, the rest is drained.
//!
//! It runs with the user's own permissions; `prefs.json` is user-writable,
//! so the stored path is no privilege boundary.

use crate::voice_actions::Outcome;
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// The script is killed (with everything it started) after this.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// `CREATE_NO_WINDOW`: a console program gets no console window, so
/// nothing flashes on screen.
pub const CREATION_FLAGS: u32 = 0x0800_0000;

/// Bytes kept of stdout and of stderr each.
pub const CAP: usize = 64 * 1024;

/// Longest line the bar shows.
const BAR_CHARS: usize = 120;

/// Bar text of a script that succeeded without printing anything.
pub const RAN: &str = "Script ran";

const NO_PYTHON: &str = "Python isn't installed: get it from python.org, or pick a program instead";

/// How one run ended.
#[derive(Debug)]
pub struct Run {
    /// `None` = killed at the timeout.
    pub status: Option<ExitStatus>,
    pub stdout: String,
    pub stderr: String,
}

/// The program to start for `script` and its arguments (never the
/// dictation), looking interpreters up in `path_var` (`PATH`).
pub fn command_line(
    script: &Path,
    path_var: Option<&OsStr>,
) -> Result<(PathBuf, Vec<OsString>), String> {
    let ext = script
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let on_path = |exe: &str| {
        std::env::split_paths(path_var.unwrap_or_default())
            .map(|d| d.join(exe))
            .find(|p| p.is_file())
    };
    let s = script.as_os_str().to_owned();
    Ok(match ext.as_str() {
        "py" | "pyw" => match on_path("py.exe") {
            Some(py) => (py, vec!["-3".into(), s]),
            None => {
                // The Store stub only opens the Store: it is not Python.
                let python = on_path("python.exe").filter(|p| {
                    !p.to_string_lossy()
                        .to_ascii_lowercase()
                        .contains("\\windowsapps\\")
                });
                (python.ok_or(NO_PYTHON)?, vec![s])
            }
        },
        "ps1" => (
            "powershell.exe".into(),
            [
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ]
            .map(OsString::from)
            .into_iter()
            .chain([s])
            .collect(),
        ),
        "js" | "mjs" => ("node.exe".into(), vec![s]),
        _ => (script.to_path_buf(), Vec::new()),
    })
}

/// Run `script` with `body` on stdin and `env` added to the user's
/// environment, for at most [`TIMEOUT`].
pub fn run(script: &Path, body: &str, env: &[(&str, &str)]) -> Result<Run, String> {
    if !script.is_absolute() || !script.is_file() {
        return Err(format!("{} was not found", script.display()));
    }
    let (program, args) = command_line(script, std::env::var_os("PATH").as_deref())?;
    let mut cmd = Command::new(&program);
    cmd.args(args)
        .env("PYTHONUTF8", "1")
        .envs(env.iter().copied());
    if let Some(dir) = script.parent() {
        cmd.current_dir(dir);
    }
    run_command(cmd, body, TIMEOUT)
}

/// Spawn `cmd` in its own job / process group, write `body` to its stdin
/// and close it, collect its output, and kill the tree at `timeout`.
pub fn run_command(mut cmd: Command, body: &str, timeout: Duration) -> Result<Run, String> {
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATION_FLAGS);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            format!("{} was not found", Path::new(cmd.get_program()).display())
        }
        _ => e.to_string(),
    })?;
    let tree = match Tree::contain(&child) {
        Ok(t) => t,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let body = body.as_bytes().to_vec();
        // Its own thread: a script that never reads must not block us.
        std::thread::spawn(move || {
            let _ = stdin.write_all(&body);
        });
    }
    let out = collect(child.stdout.take());
    let err = collect(child.stderr.take());
    let deadline = Instant::now() + timeout;
    let status = wait(&mut child, deadline).map_err(|e| e.to_string())?;
    // Kills the rest of the tree: everything at the timeout, a left-over
    // grandchild after a normal exit.
    drop(tree);
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    // With the tree gone the pipes close at once; a child that broke away
    // and kept them gets no more than this.
    let grace = Duration::from_millis(500);
    Ok(Run {
        status,
        stdout: out.recv_timeout(grace).unwrap_or_default(),
        stderr: err.recv_timeout(grace).unwrap_or_default(),
    })
}

fn wait(child: &mut Child, deadline: Instant) -> std::io::Result<Option<ExitStatus>> {
    loop {
        if let Some(s) = child.try_wait()? {
            return Ok(Some(s));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Read a stream to its end on a thread, keeping the first [`CAP`] bytes.
fn collect<R: Read + Send + 'static>(r: Option<R>) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(r) = r {
        std::thread::spawn(move || {
            let mut kept = Vec::new();
            let mut r = r;
            let _ = r.by_ref().take(CAP as u64).read_to_end(&mut kept);
            let _ = std::io::copy(&mut r, &mut std::io::sink());
            let _ = tx.send(String::from_utf8_lossy(&kept).into_owned());
        });
    }
    rx
}

/// The first non-empty line of `s`, at most [`BAR_CHARS`] long.
fn first_line(s: &str) -> Option<String> {
    let l = s.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(if l.chars().count() > BAR_CHARS {
        l.chars().take(BAR_CHARS - 1).chain(['…']).collect()
    } else {
        l.to_string()
    })
}

/// A run as the action's report has it.
pub fn outcome(r: Result<Run, String>) -> Outcome {
    let run = match r {
        Ok(run) => run,
        Err(why) => return Outcome::Failed(format!("Script failed: {why}")),
    };
    let Some(status) = run.status else {
        return Outcome::Failed(format!(
            "Script failed: stopped after {} s",
            TIMEOUT.as_secs()
        ));
    };
    if status.success() {
        return Outcome::Replied(first_line(&run.stdout).unwrap_or_else(|| RAN.into()));
    }
    let code = status
        .code()
        .map_or_else(|| "killed".to_string(), |c| format!("exit {c}"));
    Outcome::Failed(match first_line(&run.stderr) {
        Some(l) => format!("Script failed ({code}): {l}"),
        None => format!("Script failed ({code})"),
    })
}

/// The child and everything it starts; dropping it kills them all.
#[cfg(unix)]
struct Tree(i32);

#[cfg(unix)]
impl Tree {
    fn contain(child: &Child) -> Result<Tree, String> {
        // `process_group(0)`: its group id is its pid.
        i32::try_from(child.id())
            .map(Tree)
            .map_err(|e| e.to_string())
    }
}

#[cfg(unix)]
impl Drop for Tree {
    fn drop(&mut self) {
        // SAFETY: a plain syscall on the group we created.
        unsafe {
            libc::kill(-self.0, libc::SIGKILL);
        }
    }
}

/// The child's Job object: `KILL_ON_JOB_CLOSE`, so closing it kills the
/// tree; `BREAKAWAY_OK`, so a script can start a long-lived child on purpose.
#[cfg(windows)]
struct Tree(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Tree {
    fn contain(child: &Child) -> Result<Tree, String> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        // shortcut: the child runs for a moment before it joins the job, so
        // a grandchild it starts at once escapes; a suspended start
        // (PROC_THREAD_ATTRIBUTE_JOB_LIST) closes that if it ever matters.
        // SAFETY: Win32 calls on a handle we own (closed in Drop) and the
        // live child's process handle.
        unsafe {
            let job = Tree(CreateJobObjectW(None, None).map_err(|e| e.to_string())?);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                std::mem::size_of_val(&info) as u32,
            )
            .map_err(|e| e.to_string())?;
            AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle()))
                .map_err(|e| e.to_string())?;
            Ok(job)
        }
    }
}

#[cfg(windows)]
impl Drop for Tree {
    fn drop(&mut self) {
        // SAFETY: our own job handle, closed once.
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("murmur-script-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn no_console_window() {
        // CREATE_NO_WINDOW, and nothing else (no DETACHED_PROCESS: that
        // would lose the pipes).
        assert_eq!(CREATION_FLAGS, 0x0800_0000);
    }

    #[test]
    fn interpreters_by_extension() {
        let d = tmpdir("interp");
        let script = d.join("note.py");
        let bin = d.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let path = |dirs: &[&Path]| std::env::join_paths(dirs).unwrap();
        // No Python on PATH: a clear error.
        assert_eq!(command_line(&script, None).unwrap_err(), NO_PYTHON);
        std::fs::write(bin.join("python.exe"), "").unwrap();
        let (p, args) = command_line(&script, Some(&path(&[&bin]))).unwrap();
        assert_eq!(
            (p, args),
            (bin.join("python.exe"), vec![script.clone().into()])
        );
        std::fs::write(bin.join("py.exe"), "").unwrap();
        let (p, args) = command_line(&script, Some(&path(&[&bin]))).unwrap();
        assert_eq!(p, bin.join("py.exe"));
        assert_eq!(args, [OsString::from("-3"), script.clone().into()]);
        let exe = d.join("tool.exe");
        assert_eq!(command_line(&exe, None).unwrap(), (exe, vec![]));
        let (p, args) = command_line(&d.join("x.PS1"), None).unwrap();
        assert_eq!(p, PathBuf::from("powershell.exe"));
        assert!(args.contains(&"-File".into()) && args.contains(&"-NoProfile".into()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(windows)]
    #[test]
    fn the_store_stub_is_not_python() {
        let d = tmpdir("stub");
        let store = d.join("WindowsApps");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(store.join("python.exe"), "").unwrap();
        let path = std::env::join_paths([&store]).unwrap();
        assert_eq!(
            command_line(&d.join("a.py"), Some(&path)).unwrap_err(),
            NO_PYTHON
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    fn run_ok(o: Outcome) -> String {
        match o {
            Outcome::Replied(s) => s,
            o => panic!("{o:?}"),
        }
    }

    fn failed(o: Outcome) -> String {
        match o {
            Outcome::Failed(s) => s,
            o => panic!("{o:?}"),
        }
    }

    #[test]
    fn bar_text() {
        assert_eq!(first_line("\n  \n  first \nsecond"), Some("first".into()));
        assert_eq!(first_line(" \n"), None);
        let long = first_line(&"x".repeat(500)).unwrap();
        assert_eq!(long.chars().count(), BAR_CHARS);
        assert!(failed(outcome(Err("gone".into()))).starts_with("Script failed: gone"));
        assert_eq!(
            failed(outcome(Ok(Run {
                status: None,
                stdout: String::new(),
                stderr: String::new()
            }))),
            "Script failed: stopped after 10 s"
        );
    }

    #[test]
    fn a_missing_script_is_named() {
        let d = tmpdir("missing");
        let e = run(&d.join("gone.py"), "{}", &[]).unwrap_err();
        assert!(e.contains("gone.py") && e.contains("not found"), "{e}");
        let e = run(Path::new("relative.py"), "{}", &[]).unwrap_err();
        assert!(e.contains("not found"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A shell script the test runs as "any executable".
    #[cfg(unix)]
    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join(name);
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    /// [`run`] of a just-written script: another test thread that forks
    /// while the file was open for writing makes exec fail with "Text file
    /// busy" (ETXTBSY) for a moment, so retry that.
    #[cfg(unix)]
    fn run_fresh(script: &Path, body: &str, env: &[(&str, &str)]) -> Result<Run, String> {
        for _ in 0..50 {
            match run(script, body, env) {
                Err(e) if e.contains("busy") => std::thread::sleep(Duration::from_millis(20)),
                r => return r,
            }
        }
        run(script, body, env)
    }

    #[cfg(unix)]
    #[test]
    fn the_script_gets_the_exact_json_on_stdin_and_no_arguments() {
        let d = tmpdir("stdin");
        let got = d.join("got.json");
        // Writes stdin, its argument count and the env to files; prints a line.
        let s = script(
            &d,
            "hook.sh",
            &format!(
                "cat > '{}'\necho \"$#|$MURMUR_ACTION_ID|$PYTHONUTF8|$(pwd)\" > '{}'\necho\necho '  Saved it  '\necho more",
                got.display(),
                d.join("meta").display()
            ),
        );
        let body = crate::webhook::body(
            "Delete it\"; rm -rf ~ & echo hi | x",
            "delete it\"; rm -rf ~ & echo hi | x",
            "notepad.exe",
            0,
        );
        let o = outcome(run_fresh(&s, &body, &[("MURMUR_ACTION_ID", "va_x1")]));
        assert_eq!(run_ok(o), "Saved it");
        // Byte for byte, the text only on stdin: no arguments at all.
        assert_eq!(std::fs::read_to_string(&got).unwrap(), body);
        let meta = std::fs::read_to_string(d.join("meta")).unwrap();
        assert_eq!(meta.trim(), format!("0|va_x1|1|{}", d.display()));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_silent_success_and_a_failure_with_its_stderr_line() {
        let d = tmpdir("exit");
        let ok = script(&d, "ok.sh", "cat > /dev/null");
        assert_eq!(run_ok(outcome(run_fresh(&ok, "{}", &[]))), RAN);
        let bad = script(
            &d,
            "bad.sh",
            "echo 'not this'\necho >&2\necho 'no token set' >&2\nexit 3",
        );
        assert_eq!(
            failed(outcome(run_fresh(&bad, "{}", &[]))),
            "Script failed (exit 3): no token set"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn output_past_the_cap_is_drained_not_kept() {
        let d = tmpdir("cap");
        // 200 KiB on stdout: the script must not block on a full pipe.
        let s = script(&d, "big.sh", "head -c 204800 /dev/zero | tr '\\0' 'a'");
        let r = run_fresh(&s, "{}", &[]).unwrap();
        assert!(r.status.unwrap().success());
        assert_eq!(r.stdout.len(), CAP);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A script that sleeps and leaves a sleeping grandchild: both die at
    /// the timeout.
    #[cfg(unix)]
    #[test]
    fn the_whole_tree_is_killed_at_the_timeout() {
        let d = tmpdir("kill");
        let pid = d.join("grandchild.pid");
        let s = script(
            &d,
            "slow.sh",
            &format!("sleep 30 &\necho $! > '{}'\nsleep 30", pid.display()),
        );
        let t = Instant::now();
        let r = run_fresh(&s, "{}", &[]).unwrap();
        let took = t.elapsed();
        assert!(r.status.is_none(), "{r:?}");
        assert!(
            took >= TIMEOUT && took < TIMEOUT + Duration::from_secs(2),
            "{took:?}"
        );
        let gc: i32 = std::fs::read_to_string(&pid)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // SAFETY: signal 0 only checks that the process exists.
        let alive = || unsafe { libc::kill(gc, 0) } == 0;
        let t = Instant::now();
        while alive() && t.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(), "grandchild {gc} survived");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A PowerShell fixture (in every Windows install): the same checks as
    /// the shell scripts above, through the interpreter path.
    #[cfg(windows)]
    fn ps1(dir: &Path, name: &str, body: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        p
    }

    #[cfg(windows)]
    #[test]
    fn windows_the_script_gets_the_exact_json_on_stdin_and_no_arguments() {
        let d = tmpdir("stdin");
        let s = ps1(
            &d,
            "hook.ps1",
            "$in = [Console]::In.ReadToEnd()\n\
             [IO.File]::WriteAllText(\"$PWD\\got.json\", $in)\n\
             [IO.File]::WriteAllText(\"$PWD\\meta\", \"$($args.Count)|$env:MURMUR_ACTION_ID|$env:PYTHONUTF8\")\n\
             Write-Output ''\nWrite-Output '  Saved it  '\nWrite-Output 'more'\n",
        );
        let body = crate::webhook::body(
            "Delete it\"; rm -rf ~ & echo hi | x",
            "delete it\"; rm -rf ~ & echo hi | x",
            "notepad.exe",
            0,
        );
        let o = outcome(run(&s, &body, &[("MURMUR_ACTION_ID", "va_x1")]));
        assert_eq!(run_ok(o), "Saved it");
        assert_eq!(std::fs::read_to_string(d.join("got.json")).unwrap(), body);
        assert_eq!(
            std::fs::read_to_string(d.join("meta")).unwrap(),
            "0|va_x1|1"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(windows)]
    #[test]
    fn windows_a_failure_shows_its_stderr_line() {
        let d = tmpdir("exit");
        let s = ps1(
            &d,
            "bad.ps1",
            "Write-Output 'not this'\n[Console]::Error.WriteLine('no token set')\nexit 3\n",
        );
        assert_eq!(
            failed(outcome(run(&s, "{}", &[]))),
            "Script failed (exit 3): no token set"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(windows)]
    #[test]
    fn windows_the_whole_tree_is_killed_at_the_timeout() {
        use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };
        let d = tmpdir("kill");
        let s = ps1(
            &d,
            "slow.ps1",
            "$p = Start-Process -PassThru -WindowStyle Hidden ping -ArgumentList '-n','60','127.0.0.1'\n\
             [IO.File]::WriteAllText(\"$PWD\\gc.pid\", \"$($p.Id)\")\nStart-Sleep 60\n",
        );
        let t = Instant::now();
        let r = run(&s, "{}", &[]).unwrap();
        let took = t.elapsed();
        assert!(r.status.is_none(), "{r:?}");
        assert!(
            took >= TIMEOUT && took < TIMEOUT + Duration::from_secs(3),
            "{took:?}"
        );
        let gc: u32 = std::fs::read_to_string(d.join("gc.pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // SAFETY: a handle we open and close; waiting on it only reads.
        unsafe {
            // Gone already (open fails) or exits within 2 s: killed.
            if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, gc) {
                let w = WaitForSingleObject(h, 2000);
                let _ = CloseHandle(h);
                assert_eq!(w, WAIT_OBJECT_0, "grandchild {gc} survived");
            }
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_real_timeout_is_ten_seconds() {
        assert_eq!(TIMEOUT, Duration::from_secs(10));
    }
}
