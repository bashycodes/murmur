//! The speaker-label model (D223): which voices speak when in a recording,
//! by NVIDIA's NeMo-Speech.cpp.
//!
//! It runs in a **child process**: this same program, started again with
//! [`CHILD_ARG`] ([`run_as_child`], ahead of any window, tray or settings).
//! Its memory is gone when it ends, a crash costs only the labels, and
//! below-normal priority holds for every thread of the runtime.
//!
//! * In, on stdin: the line [`MAGIC`], a line with the model's path, then
//!   the recording as 16 kHz mono PCM16 to its end. No path or text is in
//!   the command line. Anything else and the child ends
//!   ([`ODD_INPUT`]): all it can do is run that one model.
//! * Out, on stdout: one byte per 10 ms, bit n = voice n speaks. The exit
//!   code says what went wrong; nothing else is reported.
//! * The parent ([`Listen`]) sends no audio while a dictation runs, and
//!   kills the child at its time limit, when the meeting is deleted and
//!   (Job object) when the app ends.
//!
//! The runtime's DLLs are loaded by full path from the app's own folder,
//! their dependencies from there and System32 only.

use std::ffi::{c_char, c_void, CString};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::action_script;

/// Starts this program as the child, as its only argument.
pub const CHILD_ARG: &str = "--speaker-labels";
const MAGIC: &str = "murmur speaker labels 1";
/// The only file the child opens as a model.
pub const MODEL_FILE: &str = "Nemotron-3-Diarization.q8_0.gguf";
/// The runtime's folder, next to the program (`tools/ci/nemo-speech.sh`).
const RUNTIME_DIR: &str = "nemo-speech";

/// Voices the model can tell apart.
pub const VOICES: usize = 8;
/// ms of audio per byte of the child's answer.
pub const FRAME_MS: u64 = 10;
const RATE: usize = 16_000;

/// The child's exit codes.
const ODD_INPUT: i32 = 2;
const NO_RUNTIME: i32 = 3;
const NO_MODEL: i32 = 4;
const FAILED: i32 = 5;

/// The exit code when this process is the child, `None` when it is the app.
pub fn run_as_child() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != CHILD_ARG {
        return None;
    }
    if args.next().is_some() {
        return Some(ODD_INPUT);
    }
    #[cfg(windows)]
    if be_a_quiet_child().is_err() {
        return Some(NO_RUNTIME);
    }
    let runtime = std::env::current_exe().map(|exe| runtime_dir(&exe));
    let done = runtime.map_err(|_| NO_RUNTIME).and_then(|dir| {
        let (input, out) = (std::io::stdin().lock(), std::io::stdout().lock());
        child(input, out, &dir)
    });
    Some(done.err().unwrap_or(0))
}

fn runtime_dir(exe: &Path) -> PathBuf {
    exe.with_file_name(RUNTIME_DIR)
}

/// Below-normal priority, no error window if the runtime crashes, and no
/// DLL from the working folder or PATH, whoever asks for it (an error =
/// Windows did not promise that).
#[cfg(windows)]
fn be_a_quiet_child() -> windows::core::Result<()> {
    use windows::Win32::System::Diagnostics::Debug::{
        SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX,
    };
    use windows::Win32::System::LibraryLoader::{
        SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS,
    };
    // SAFETY: plain calls on this process, before it has other threads.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)
    }
}

/// The child's work; an error is its exit code.
fn child(mut input: impl BufRead, mut out: impl Write, runtime: &Path) -> Result<(), i32> {
    let mut line = || {
        let mut l = Vec::new();
        let read = input.by_ref().take(64 * 1024).read_until(b'\n', &mut l);
        let whole = read.is_ok() && l.pop() == Some(b'\n');
        whole.then(|| String::from_utf8(l).ok()).flatten()
    };
    if line().as_deref() != Some(MAGIC) {
        return Err(ODD_INPUT);
    }
    let model = PathBuf::from(line().ok_or(ODD_INPUT)?);
    let ours = model.file_name().is_some_and(|f| f == MODEL_FILE);
    if !ours || !model.is_absolute() || !model.is_file() {
        return Err(ODD_INPUT);
    }
    let mut stream = Stream::open(runtime, &model)?;
    let mut send = |voices: Vec<u8>| out.write_all(&voices).map_err(|_| FAILED);
    loop {
        let mut block = Vec::new();
        let read = input.by_ref().take(2 * RATE as u64).read_to_end(&mut block);
        if read.map_err(|_| FAILED)? == 0 {
            break;
        }
        let pcm = block
            .chunks_exact(2)
            .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0);
        stream.push(&pcm.collect::<Vec<f32>>())?;
        send(stream.new_voices()?)?;
    }
    stream.finish()?;
    send(stream.new_voices()?)?;
    out.flush().map_err(|_| FAILED)
}

/// `nemo_speech_diar_model_config` (nemo_speech/diar.h).
#[repr(C)]
struct Config {
    size: usize,
    model_path: *const c_char,
    /// -1 = the CPU.
    gpu: i32,
    preset: *const c_char,
    /// Chunk, right and left context, FIFO, speaker cache, update period:
    /// the preset's.
    geometry: [i32; 6],
}

type Handle = *mut c_void;

/// One recording going through the runtime. Nothing of it is freed: the
/// process ends right after.
struct Stream {
    handle: Handle,
    push: unsafe extern "C" fn(Handle, *const f32, usize, i32) -> i32,
    finish: unsafe extern "C" fn(Handle) -> i32,
    count: unsafe extern "C" fn(Handle) -> i64,
    start: unsafe extern "C" fn(Handle) -> i64,
    probs: unsafe extern "C" fn(Handle, *mut f32, usize) -> i32,
    seen: usize,
    buf: Vec<f32>,
}

impl Stream {
    fn open(runtime: &Path, model: &Path) -> Result<Stream, i32> {
        let lib = Box::leak(Box::new(load(runtime).map_err(|_| NO_RUNTIME)?));
        macro_rules! function {
            ($name:literal) => {
                // SAFETY: the signature is the one in nemo_speech/diar.h of
                // the pinned runtime.
                *unsafe { lib.get(concat!("nemo_speech_diar_", $name, "\0").as_bytes()) }
                    .map_err(|_| NO_RUNTIME)?
            };
        }
        let create: unsafe extern "C" fn(*const Config, *mut Handle) -> i32 = function!("create");
        let open: unsafe extern "C" fn(Handle, *mut Handle) -> i32 = function!("stream_open");
        let voices: unsafe extern "C" fn(Handle) -> i32 = function!("num_speakers");
        let frame: unsafe extern "C" fn(Handle) -> f64 = function!("seconds_per_frame");
        let path = model.to_str().and_then(|p| CString::new(p).ok());
        let path = path.ok_or(ODD_INPUT)?;
        let config = Config {
            size: std::mem::size_of::<Config>(),
            model_path: path.as_ptr(),
            gpu: -1,
            preset: c"v3-offline".as_ptr(),
            geometry: [0, 0, -1, 0, 0, 0],
        };
        let (mut m, mut handle): (Handle, Handle) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: `config` and its strings outlive the call, and each handle
        // is used only after the runtime said it is good.
        unsafe {
            if create(&config, &mut m) != 0 || open(m, &mut handle) != 0 {
                return Err(NO_MODEL);
            }
            let ours = (frame(m) * 1000.0 - FRAME_MS as f64).abs() < 0.01;
            if voices(m) != VOICES as i32 || !ours {
                return Err(NO_MODEL);
            }
        }
        Ok(Stream {
            handle,
            push: function!("stream_push_f32"),
            finish: function!("stream_finish"),
            count: function!("frame_count"),
            start: function!("frame_probs_start"),
            probs: function!("frame_probs"),
            seen: 0,
            buf: Vec::new(),
        })
    }

    fn push(&mut self, pcm: &[f32]) -> Result<(), i32> {
        // SAFETY: a live stream and a buffer of that length.
        ok(unsafe { (self.push)(self.handle, pcm.as_ptr(), pcm.len(), RATE as i32) })
    }

    fn finish(&mut self) -> Result<(), i32> {
        // SAFETY: a live stream.
        ok(unsafe { (self.finish)(self.handle) })
    }

    /// The frames since the last call. The runtime's own segments are no
    /// use: after 20 minutes it makes them with its default thresholds. So
    /// its probabilities are read before it drops them.
    fn new_voices(&mut self) -> Result<Vec<u8>, i32> {
        // SAFETY: a live stream, and a buffer as long as the runtime asks.
        let start = unsafe {
            let count = (self.count)(self.handle) as usize;
            if count == self.seen {
                return Ok(Vec::new());
            }
            let start = (self.start)(self.handle) as usize;
            if start > self.seen || count < self.seen {
                return Err(FAILED);
            }
            self.buf.resize((count - start) * VOICES, 0.0);
            ok((self.probs)(
                self.handle,
                self.buf.as_mut_ptr(),
                self.buf.len(),
            ))?;
            start
        };
        let new = &self.buf[(self.seen - start) * VOICES..];
        self.seen = start + self.buf.len() / VOICES;
        let bits = |f: &[f32]| (0..VOICES).fold(0, |b, v| b | u8::from(f[v] > 0.5) << v);
        Ok(new.chunks_exact(VOICES).map(bits).collect())
    }
}

fn ok(status: i32) -> Result<(), i32> {
    (status == 0).then_some(()).ok_or(FAILED)
}

fn load(runtime: &Path) -> Result<libloading::Library, libloading::Error> {
    let file = runtime.join(libloading::library_filename("nemo_speech_asr_c"));
    // SAFETY: NVIDIA's own library from the app's folder.
    #[cfg(windows)]
    unsafe {
        use libloading::os::windows::{
            Library, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
        };
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        Library::load_with_flags(file, flags).map(Into::into)
    }
    #[cfg(not(windows))]
    unsafe {
        libloading::Library::new(file)
    }
}

/// This program again, as the child.
pub fn command() -> Result<Command, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&exe);
    // ggml can look for more DLLs in the working folder and in the first
    // variable. The second: its threads sleep while they wait. With every
    // core busy, spinning ones made it 6 times slower.
    cmd.arg(CHILD_ARG)
        .current_dir(runtime_dir(&exe))
        .env_remove("GGML_BACKEND_PATH")
        .env("OMP_WAIT_POLICY", "passive");
    Ok(cmd)
}

/// How long the child may work on a recording: as long as it is. It needs
/// 1/35 of that on an idle laptop, and 2/5 on a machine with every core busy.
pub fn time_limit(samples: usize) -> Duration {
    Duration::from_secs(60 + (samples / RATE) as u64)
}

/// What is left of the time limit after `time`. A dictation costs none of it.
fn spend(left: Duration, time: Duration, busy: bool) -> Duration {
    left.saturating_sub(if busy { Duration::ZERO } else { time })
}

/// One recording for the child.
pub struct Listen<'a> {
    pub cmd: Command,
    pub model: &'a Path,
    pub samples: usize,
    pub limit: Duration,
    /// A dictation runs: the child is not started, and gets no audio.
    pub busy: &'a AtomicBool,
}

impl Listen<'_> {
    /// Which voices speak in each [`FRAME_MS`] of `audio` (bit n = voice n).
    /// `stop` is asked all the time; `on_progress` gets 0-100.
    pub fn run(
        mut self,
        audio: impl Iterator<Item = Vec<i16>> + Send,
        stop: &dyn Fn() -> bool,
        on_progress: &mut dyn FnMut(f32),
    ) -> Result<Vec<u8>, String> {
        const TICK: Duration = Duration::from_millis(50);
        let model = self.model.to_str().ok_or("the model's path is not text")?;
        let head = format!("{MAGIC}\n{model}\n");
        // Reading the model is work too.
        while self.busy.load(Ordering::SeqCst) {
            if stop() {
                return Err("cancelled".into());
            }
            std::thread::sleep(TICK);
        }
        self.cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let (mut child, tree) = action_script::start(self.cmd)?;
        let mut stdin = child.stdin.take().expect("piped");
        let mut stdout = child.stdout.take().expect("piped");
        let (busy, over, sent) = (self.busy, &AtomicBool::new(false), &AtomicUsize::new(0));
        std::thread::scope(|s| {
            let voices = s.spawn(move || {
                let mut v = Vec::new();
                stdout.read_to_end(&mut v).map(|_| v)
            });
            // A failed write: the child ended, which is seen below. Dropping
            // the pipe is the end of the recording.
            s.spawn(move || -> std::io::Result<()> {
                stdin.write_all(head.as_bytes())?;
                for block in audio {
                    while busy.load(Ordering::SeqCst) && !over.load(Ordering::SeqCst) {
                        std::thread::sleep(TICK);
                    }
                    let bytes: Vec<u8> = block.iter().flat_map(|x| x.to_le_bytes()).collect();
                    stdin.write_all(&bytes)?;
                    sent.fetch_add(block.len(), Ordering::SeqCst);
                }
                Ok(())
            });
            let (mut left, mut last) = (self.limit, Instant::now());
            let ended = loop {
                if stop() {
                    break Err("cancelled".to_string());
                }
                match child.try_wait() {
                    Ok(Some(status)) => break Ok(status),
                    Ok(None) => {}
                    Err(e) => break Err(e.to_string()),
                }
                // Never the hours the PC slept.
                let tick = last.elapsed().min(TICK * 20);
                last = Instant::now();
                left = spend(left, tick, busy.load(Ordering::SeqCst));
                if left.is_zero() {
                    break Err("it took too long".into());
                }
                let sent = sent.load(Ordering::SeqCst) as f32;
                on_progress(sent * 100.0 / self.samples.max(1) as f32);
                std::thread::sleep(TICK);
            };
            // Kills the child, so both threads end.
            drop(tree);
            over.store(true, Ordering::SeqCst);
            let _ = child.wait();
            let voices = voices.join().map_err(|_| "its answer was lost")?;
            let status = ended?;
            if !status.success() {
                return Err(format!("it stopped with {status}"));
            }
            let voices = voices.map_err(|e| e.to_string())?;
            let ms = voices.len() as u64 * FRAME_MS;
            if ms.abs_diff((self.samples / (RATE / 1000)) as u64) > 1_000 {
                return Err(format!("it answered for {ms} ms only"));
            }
            Ok(voices)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("murmur-speakers-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_child_ends_on_anything_but_its_model_and_audio() {
        let d = tmp("odd");
        let model = d.join(MODEL_FILE);
        std::fs::write(&model, b"not a model").unwrap();
        std::fs::write(d.join("other.gguf"), b"not a model").unwrap();
        let model = model.to_str().unwrap();
        let other = d.join("other.gguf");
        let run = |input: String| {
            let mut out = Vec::new();
            let r = child(input.as_bytes(), &mut out, &d.join("no-runtime"));
            assert!(out.is_empty());
            r.unwrap_err()
        };
        for odd in [
            String::new(),
            "\n".into(),
            "hello\n".into(),
            MAGIC.into(),
            format!("{MAGIC}\n"),
            format!("{MAGIC}\n{model}"),
            format!("murmur speaker labels 2\n{model}\n"),
            format!("{MAGIC}\n{MODEL_FILE}\n"),
            format!("{MAGIC}\n{}\n", other.display()),
            format!("{MAGIC}\n{}\n", d.join("gone").join(MODEL_FILE).display()),
            format!("{MAGIC}\n{}{model}\n", "x".repeat(70_000)),
        ] {
            assert_eq!(run(odd.clone()), ODD_INPUT, "{odd:.80}");
        }
        // The right words, and then its own folder has no runtime.
        assert_eq!(run(format!("{MAGIC}\n{model}\n")), NO_RUNTIME);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_app_is_not_the_child() {
        assert_eq!(run_as_child(), None);
    }

    #[test]
    fn a_dictation_costs_no_time_limit_however_long() {
        let (left, hour) = (Duration::from_secs(90), Duration::from_secs(3_600));
        assert_eq!(spend(left, hour, true), left);
        assert_eq!(spend(left, hour, false), Duration::ZERO);
    }

    /// The parent's side, on every OS: the child is this test program,
    /// started again as [`fake_child`](parent::fake_child).
    mod parent {
        use super::*;

        const ACT: &str = "MURMUR_FAKE_SPEAKER_CHILD";
        const LONG: Duration = Duration::from_secs(30);
        const NO: &dyn Fn() -> bool = &|| false;

        /// Not a test of its own: what [`listen`] starts.
        #[test]
        fn fake_child() {
            let Ok(act) = std::env::var(ACT) else {
                return;
            };
            if act == "fails at once" {
                std::process::exit(3);
            }
            if act == "hangs" {
                std::thread::sleep(Duration::from_secs(60));
            }
            let mut all = Vec::new();
            std::io::stdin().lock().read_to_end(&mut all).unwrap();
            // After the two lines; voice 1 speaks all along.
            let pcm = all.splitn(3, |b| *b == b'\n').last().unwrap();
            let voices = vec![1; if act == "works" { pcm.len() / 320 } else { 3 }];
            std::io::stdout().write_all(&voices).unwrap();
            std::process::exit(if act == "fails later" { 5 } else { 0 });
        }

        fn fake(act: &str) -> Command {
            let mut cmd = Command::new(std::env::current_exe().unwrap());
            let name = "speaker_model::tests::parent::fake_child";
            cmd.args([name, "--exact", "--nocapture"]).env(ACT, act);
            cmd
        }

        /// How many frames came back with voice 1. The test program says a
        /// few words of its own before the child's.
        fn listen(
            cmd: Command,
            limit: Duration,
            busy: &AtomicBool,
            audio: impl Iterator<Item = Vec<i16>> + Send,
            stop: &dyn Fn() -> bool,
        ) -> Result<usize, String> {
            let job = Listen {
                cmd,
                model: Path::new("/models/made-up.gguf"),
                samples: 10 * RATE,
                limit,
                busy,
            };
            let got = job.run(audio, stop, &mut |p| assert!((0.0..=100.0).contains(&p)));
            got.map(|voices| voices.iter().filter(|v| **v == 1).count())
        }

        fn ten_seconds() -> impl Iterator<Item = Vec<i16>> + Send {
            (0..10).map(|_| vec![5; RATE])
        }

        #[test]
        fn the_recording_goes_in_and_a_byte_per_10_ms_comes_out() {
            let busy = AtomicBool::new(false);
            let got = listen(fake("works"), LONG, &busy, ten_seconds(), NO);
            assert_eq!(got, Ok(1_000));
        }

        #[test]
        fn a_child_that_fails_hangs_or_answers_short_costs_only_the_labels() {
            let run = |act, limit, stop: &dyn Fn() -> bool| {
                let (t0, busy) = (Instant::now(), AtomicBool::new(false));
                let r = listen(fake(act), limit, &busy, ten_seconds(), stop);
                // It waits for the child's end, so a child that hangs was killed.
                assert!(t0.elapsed() < Duration::from_secs(20), "{act}");
                r.unwrap_err()
            };
            assert!(run("fails at once", LONG, NO).contains('3'));
            assert!(run("fails later", LONG, NO).contains('5'));
            assert!(run("answers short", LONG, NO).contains("ms only"));
            let short = Duration::from_millis(200);
            assert_eq!(run("hangs", short, NO), "it took too long");
            assert_eq!(run("hangs", LONG, &|| true), "cancelled");
        }

        #[test]
        fn a_dictation_holds_the_audio_back_and_costs_no_time_limit() {
            let busy = &AtomicBool::new(false);
            let taken = &std::sync::Mutex::new(Vec::new());
            let audio = ten_seconds().enumerate().map(move |(i, block)| {
                taken.lock().unwrap().push(Instant::now());
                // A dictation starts as the 5th second is about to go out.
                busy.fetch_or(i == 4, Ordering::SeqCst);
                block
            });
            let got = std::thread::scope(|s| {
                s.spawn(|| {
                    while !busy.load(Ordering::SeqCst) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    std::thread::sleep(Duration::from_millis(6_500));
                    busy.store(false, Ordering::SeqCst);
                });
                listen(fake("works"), Duration::from_secs(6), busy, audio, NO)
            });
            assert_eq!(got, Ok(1_000));
            let taken = taken.lock().unwrap();
            assert!(taken[5] - taken[4] >= Duration::from_millis(6_400));
        }

        #[test]
        fn nothing_starts_during_a_dictation() {
            // Starting it would be an error of its own.
            let cmd = Command::new("/no/such/program");
            let (t0, busy) = (Instant::now(), AtomicBool::new(true));
            let stop = || t0.elapsed() > Duration::from_millis(200);
            let got = listen(cmd, LONG, &busy, ten_seconds(), &stop);
            assert_eq!(got, Err("cancelled".into()));
        }
    }
}
