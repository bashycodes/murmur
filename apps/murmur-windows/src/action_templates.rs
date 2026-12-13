//! The starter scripts of the plugin templates (Plugins → New plugin →
//! a template). They are bundled into the app; picking a
//! template copies its script to `%APPDATA%\Murmur\actions\` once and never
//! overwrites it, so the copy is the user's to edit. Each reads the action's
//! envelope with `json.load(sys.stdin)` (src/action_script.rs runs it).

use std::io::Write;
use std::path::{Path, PathBuf};

/// File name and contents of each bundled script.
pub const SCRIPTS: &[(&str, &str)] = &[
    (
        "ticktick_add.py",
        include_str!("actions/templates/ticktick_add.py"),
    ),
    (
        "start_agent.py",
        include_str!("actions/templates/start_agent.py"),
    ),
    ("example.py", include_str!("actions/templates/example.py")),
    (
        "append_note.py",
        include_str!("actions/templates/append_note.py"),
    ),
];

/// `%APPDATA%\Murmur\actions`: where the copies live.
pub fn dir(appdata: Option<&str>) -> PathBuf {
    crate::prefs::Prefs::default_path(appdata).with_file_name("actions")
}

/// The path of template script `name` in `dir`, written there first when
/// no file of that name exists. An existing file is never touched.
pub fn install(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let (_, body) = SCRIPTS
        .iter()
        .find(|(n, _)| *n == name)
        .ok_or_else(|| format!("There is no template script {name}"))?;
    let path = dir.join(name);
    let fail = |e: std::io::Error| format!("Couldn't copy {name} to {}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(fail)?;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut f) => {
            if let Err(e) = f.write_all(body.as_bytes()) {
                // A half-written copy would be kept forever: drop it.
                drop(f);
                let _ = std::fs::remove_file(&path);
                return Err(fail(e));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(fail(e)),
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("murmur-tpl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_copies_live_next_to_prefs() {
        let d = dir(Some("C:/AppData"));
        assert!(d.ends_with(Path::new(crate::prefs::APP_DIR).join("actions")));
    }

    #[test]
    fn a_script_is_copied_once_and_never_overwritten() {
        let d = tmpdir("once").join("actions");
        let p = install(&d, "example.py").unwrap();
        assert_eq!(p, d.join("example.py"));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), SCRIPTS[2].1);
        std::fs::write(&p, "print('mine')\n").unwrap();
        assert_eq!(install(&d, "example.py").unwrap(), p);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "print('mine')\n");
        assert!(install(&d, "../evil.py").is_err());
        let _ = std::fs::remove_dir_all(d.parent().unwrap());
    }

    #[test]
    fn picking_any_template_again_keeps_the_users_edits() {
        let d = tmpdir("every").join("actions");
        for (name, _) in SCRIPTS {
            let p = install(&d, name).unwrap();
            std::fs::write(&p, "print('mine')\n").unwrap();
            assert_eq!(install(&d, name).unwrap(), p);
            assert_eq!(
                std::fs::read_to_string(&p).unwrap(),
                "print('mine')\n",
                "{name}"
            );
        }
        let _ = std::fs::remove_dir_all(d.parent().unwrap());
    }

    /// Loaded before each script (`PYTHONPATH`): no socket can connect,
    /// TickTick's API answers from here, `claude` is never started; every
    /// call is logged to `MURMUR_SMOKE_LOG` as one JSON line.
    const STUB: &str = r#"
import io, json, os, shutil, socket, subprocess, urllib.error, urllib.request

def log(**k):
    with open(os.environ["MURMUR_SMOKE_LOG"], "a", encoding="utf-8") as f:
        f.write(json.dumps(k) + "\n")

def no_network(*a, **k):
    raise OSError("the network is stubbed in this test")

socket.socket.connect = no_network
socket.create_connection = no_network

def urlopen(req, timeout=None):
    log(kind="http", method=req.get_method(), url=req.full_url,
        auth=req.get_header("Authorization"), body=json.loads(req.data) if req.data else None)
    if req.get_header("Authorization") == "Bearer tok_refused":
        raise urllib.error.HTTPError(req.full_url, 401, "Unauthorized", {}, io.BytesIO())
    if req.get_header("Authorization") == "Bearer tok_offline":
        raise urllib.error.URLError("no route to host")
    if req.full_url.endswith("/project"):
        return io.BytesIO(json.dumps([{"id": "p_synthetic", "name": "Errands"}]).encode())
    return io.BytesIO(b'{"id": "t_synthetic"}')

urllib.request.urlopen = urlopen

class Popen:
    def __init__(self, args, **kw):
        self.stdin = io.BytesIO()
        self.stdin.close = lambda: log(kind="spawn", args=args, cwd=kw.get("cwd"),
                                       stdin=self.stdin.getvalue().decode())

subprocess.Popen = Popen
shutil.which = lambda name, *a, **k: "claude-stub" if name == "claude" else None
"#;

    /// Runs one bundled script on `body` the way a voice action does (no
    /// arguments, envelope on stdin, its folder as working directory).
    fn smoke(d: &Path, name: &str, body: &str, env: &[(&str, &str)]) -> (bool, String, String) {
        let script = install(d, name).unwrap();
        let python = if cfg!(windows) { "python" } else { "python3" };
        let mut cmd = Command::new(python);
        cmd.arg(&script)
            .current_dir(d)
            .env("PYTHONPATH", d.join("stub"))
            .env("PYTHONUTF8", "1")
            .env("MURMUR_SMOKE_LOG", d.join("log.jsonl"))
            .envs(env.iter().copied());
        let r = crate::action_script::run_command(cmd, body, crate::action_script::TEST_TIMEOUT)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let ok = r.status.is_some_and(|s| s.success());
        (ok, r.stdout.trim().to_string(), r.stderr)
    }

    fn logged(d: &Path) -> Vec<serde_json::Value> {
        let log = std::fs::read_to_string(d.join("log.jsonl")).unwrap_or_default();
        let _ = std::fs::remove_file(d.join("log.jsonl"));
        log.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// The CI smoke test of every bundled script (needs Python on PATH).
    #[test]
    fn each_bundled_script_runs_on_a_sample_envelope() {
        let _one = crate::action_script::one_interpreter_at_a_time();
        let d = tmpdir("smoke");
        std::fs::create_dir_all(d.join("stub")).unwrap();
        std::fs::write(d.join("stub").join("sitecustomize.py"), STUB).unwrap();
        let fields =
            serde_json::json!({"title": "Buy oat milk", "due": "2030-01-02", "list": "errands"});
        let body = crate::webhook::body(
            "buy oat milk tomorrow, put it on errands",
            "uh buy oat milk tomorrow put it on errands",
            "notepad.exe",
            0,
            fields.as_object().cloned(),
        );
        assert_eq!(SCRIPTS.len(), 4, "a new script needs its smoke run below");

        let (ok, out, err) = smoke(&d, "example.py", &body, &[]);
        assert!(ok, "{err}");
        assert_eq!(out, "buy oat milk tomorrow, put it on errands");

        let notes = d.join("notes.md");
        let (ok, out, err) = smoke(
            &d,
            "append_note.py",
            &body,
            &[("MURMUR_NOTES_FILE", notes.to_str().unwrap())],
        );
        assert!(ok, "{err}");
        assert_eq!(out, "Noted in notes.md");
        let note = std::fs::read_to_string(&notes).unwrap();
        // One line, in the platform's line ending (CRLF on Windows).
        let lines: Vec<_> = note.lines().collect();
        assert!(
            note.ends_with('\n')
                && lines.len() == 1
                && lines[0].starts_with("- ")
                && lines[0].ends_with(" buy oat milk tomorrow, put it on errands"),
            "{note:?}"
        );

        let (ok, out, err) = smoke(
            &d,
            "start_agent.py",
            &body,
            &[("MURMUR_AGENT_DIR", d.to_str().unwrap())],
        );
        assert!(ok, "{err}");
        assert_eq!(out, "Agent started");
        let spawn = &logged(&d)[0];
        assert_eq!(spawn["args"], serde_json::json!(["claude-stub", "-p"]));
        assert_eq!(spawn["stdin"], "buy oat milk tomorrow, put it on errands");

        let (ok, _, err) = smoke(&d, "ticktick_add.py", &body, &[("TICKTICK_TOKEN", "")]);
        assert!(!ok && err.contains("Add your TickTick token"), "{err}");
        // A refused or unreachable API: one line, no traceback.
        for (tok, says) in [
            ("tok_refused", "TickTick said 401 Unauthorized"),
            ("tok_offline", "Couldn't reach TickTick: no route to host"),
        ] {
            let (ok, _, err) = smoke(&d, "ticktick_add.py", &body, &[("TICKTICK_TOKEN", tok)]);
            assert!(!ok && err.trim() == says, "{err}");
        }
        let _ = logged(&d);
        let (ok, out, err) = smoke(
            &d,
            "ticktick_add.py",
            &body,
            &[("TICKTICK_TOKEN", "tok_synthetic")],
        );
        assert!(ok, "{err}");
        assert_eq!(out, "Added to Errands: Buy oat milk");
        let calls = logged(&d);
        assert_eq!(calls.len(), 2, "{calls:?}");
        assert_eq!(calls[1]["url"], "https://api.ticktick.com/open/v1/task");
        assert_eq!(calls[1]["auth"], "Bearer tok_synthetic");
        // Local midnight with this PC's offset, e.g. `+0200`.
        let due = calls[1]["body"]["dueDate"].as_str().unwrap().to_string();
        assert!(
            due.starts_with("2030-01-02T00:00:00")
                && due.len() == 24
                && due[19..].starts_with(['+', '-']),
            "{due}"
        );
        assert_eq!(
            calls[1]["body"],
            serde_json::json!({"title": "Buy oat milk", "dueDate": due, "isAllDay": true, "projectId": "p_synthetic"})
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
