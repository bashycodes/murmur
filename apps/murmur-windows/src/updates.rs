//! App updates through the Murmur server (D232): is there a newer release,
//! and one click that downloads, checks, installs and reopens Murmur.
//!
//! Interface: [`Updates::check`] (at start and once a day,
//! [`Updates::keep_checking`]) and [`Updates::install`] (the click). Both
//! block; the shell gives them threads and is the [`Host`]. What the window
//! shows is one [`View`].
//!
//! * Only a manifest signed with the key built into this app
//!   (`murmur_remote::updates`) and newer than this build is offered. The
//!   version and notes shown come from it, never from the server's own words.
//! * The installer's SHA-256 is checked again on the file about to run, which
//!   stays locked against changes until this app has quit.
//! * Never while a dictation or a meeting runs: the click then downloads, and
//!   installs when they are done. [`Updates::cancel`] takes the click back
//!   until then.
//! * A server that is away, too old, without an update or that refuses the key
//!   shows nothing.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use murmur_protocol::library::LibraryFile;
use murmur_protocol::updates::{parse_version, WINDOWS_X64};
use murmur_remote::library::{ErrorKind, LibraryClient, LibraryError};
use murmur_remote::updates::{verify, UpdateKey};
use murmur_router::ServerConfig;
use serde::Serialize;
use sha2::{Digest, Sha256};

const HOUR: Duration = Duration::from_secs(3600);

/// What an install waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Busy {
    Dictation,
    Meeting,
}

/// What the window shows (`update:changed`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum View {
    None,
    Available { version: String, notes: Vec<String> },
    Downloading { version: String, percent: u64 },
    Waiting { version: String, busy: Busy },
    Installing { version: String },
    Failed { version: String, error: String },
}

/// The app around it.
pub trait Host: Send + Sync {
    /// The Murmur server the app uses now.
    fn server(&self) -> Option<ServerConfig>;
    fn busy(&self) -> Option<Busy>;
    fn show(&self, v: &View);
    /// [`start_installer`] and quit the app, so it can be replaced.
    fn run(&self, installer: &Path) -> Result<(), String>;
}

/// A progress bar and no questions, start Murmur again, keep shortcuts and
/// data (the flags of Tauri's installer). It ends a Murmur that is still
/// running itself, so it can start before this one has quit.
pub fn start_installer(installer: &Path) -> Result<Child, String> {
    let started = Command::new(installer)
        .args(["/P", "/R", "/UPDATE"])
        .spawn();
    started.map_err(|e| format!("The installer didn't start: {e}"))
}

/// A verified release, newer than this build.
#[derive(Debug, Clone, PartialEq)]
struct Release {
    version: String,
    notes: Vec<String>,
    file: LibraryFile,
}

struct Inner {
    view: View,
    release: Option<Release>,
    /// A click is being worked on; the next one and the checks do nothing.
    installing: bool,
    /// That click counts no more: the person took it back, or the server has
    /// another release by now. The offer comes back.
    cancelled: bool,
}

pub struct Updates {
    host: Arc<dyn Host>,
    key: UpdateKey,
    current: String,
    dir: PathBuf,
    /// How often a waiting install looks whether the app is free, and how
    /// long the window has to save what is being typed before the app quits.
    /// shortcut: a fixed time, a save says when it is done if one ever takes
    /// longer than a small file.
    poll: Duration,
    inner: Mutex<Inner>,
}

impl Updates {
    /// `None` without a key: this build has no updates and never asks.
    /// `current` = this build's version, `dir` = a folder of its own.
    pub fn new(
        host: Arc<dyn Host>,
        key: Option<UpdateKey>,
        current: &str,
        dir: PathBuf,
        poll: Duration,
    ) -> Option<Self> {
        Some(Self {
            host,
            key: key?,
            current: current.into(),
            dir,
            poll,
            inner: Mutex::new(Inner {
                view: View::None,
                release: None,
                installing: false,
                cancelled: false,
            }),
        })
    }

    pub fn view(&self) -> View {
        self.inner.lock().unwrap().view.clone()
    }

    /// [`Self::check`] now and once a day, for as long as the app runs. A
    /// server that couldn't be reached is asked again within the hour: a PC
    /// often starts before its VPN.
    pub fn keep_checking(&self) {
        loop {
            let wait = if self.check() { 24 * HOUR } else { HOUR };
            // By the wall clock, so the time the PC sleeps counts.
            let due = SystemTime::now() + wait;
            while SystemTime::now() < due {
                std::thread::sleep(HOUR / 6);
            }
        }
    }

    /// Ask the server once and offer what is newer. `false` = no answer.
    pub fn check(&self) -> bool {
        if self.host.server().is_none() {
            return false;
        }
        let found = self.look(&|| false);
        if let Err(e) = &found {
            log(&format!("check: {e}"));
        }
        let mut i = self.inner.lock().unwrap();
        if i.installing {
            return true;
        }
        match found {
            Ok(r) => {
                self.offer(&mut i, r);
                true
            }
            // What was offered before stays.
            Err(e) => e.kind == ErrorKind::Auth,
        }
    }

    /// The server's release, if it is signed, newer and for this platform.
    fn look(&self, cancel: &dyn Fn() -> bool) -> Result<Option<Release>, LibraryError> {
        let u = match self.client()?.update(cancel) {
            Err(e) if matches!(e.kind, ErrorKind::NotFound | ErrorKind::Protocol) => {
                return Ok(None);
            }
            r => r?,
        };
        let m = match verify(&u, &self.key) {
            Ok(m) => m,
            Err(e) => {
                log(&format!("the server's update is refused: {e}"));
                return Ok(None);
            }
        };
        if parse_version(&m.version) <= parse_version(&self.current) {
            return Ok(None);
        }
        let file = m.files.into_iter().find(|f| f.platform == WINDOWS_X64);
        Ok(file.map(|f| Release {
            notes: crate::whats_new::releases(&format!("## [{}]\n{}", m.version, m.notes), 1)
                .into_iter()
                .flat_map(|r| r.items)
                .collect(),
            version: m.version,
            file: f.file,
        }))
    }

    fn client(&self) -> Result<LibraryClient, LibraryError> {
        LibraryClient::new(
            self.host.server().unwrap_or_default(),
            &crate::server_admin::client_name(),
        )
    }

    fn offer(&self, i: &mut Inner, r: Option<Release>) {
        let view = match &r {
            Some(r) => View::Available {
                version: r.version.clone(),
                notes: r.notes.clone(),
            },
            None => {
                // Up to date: the installer of this version is done with.
                keep_only(&self.dir, &[]);
                View::None
            }
        };
        i.release = r;
        self.set(i, view);
    }

    fn set(&self, i: &mut Inner, view: View) {
        if i.view != view {
            i.view = view;
            self.host.show(&i.view);
        }
    }

    fn show(&self, view: View) {
        self.set(&mut self.inner.lock().unwrap(), view);
    }

    /// The click: download, check, wait until the app is free, install. When
    /// it works the app is quitting as this returns.
    pub fn install(&self) {
        let (release, again) = {
            let mut i = self.inner.lock().unwrap();
            let Some(r) = i.release.clone().filter(|_| !i.installing) else {
                return;
            };
            (i.installing, i.cancelled) = (true, false);
            let again = matches!(i.view, View::Failed { .. });
            let version = r.version.clone();
            let percent = 0;
            self.set(&mut i, View::Downloading { version, percent });
            (r, again)
        };
        let Err(error) = self.work(&release, again) else {
            return;
        };
        let mut i = self.inner.lock().unwrap();
        i.installing = false;
        if i.cancelled {
            let r = i.release.take();
            return self.offer(&mut i, r);
        }
        let version = release.version;
        log(&format!("{version}: {error}"));
        self.set(&mut i, View::Failed { version, error });
    }

    /// "Cancel": the offer comes back, a moment later. Too late once the
    /// installer is about to start.
    pub fn cancel(&self) {
        let mut i = self.inner.lock().unwrap();
        i.cancelled |= matches!(i.view, View::Downloading { .. } | View::Waiting { .. });
    }

    fn cancelled(&self) -> bool {
        self.inner.lock().unwrap().cancelled
    }

    /// Everything after the click. `Ok` = the app is quitting; the error
    /// means nothing when the click was cancelled.
    fn work(&self, r: &Release, again: bool) -> Result<(), String> {
        // "Try again": the server may have another release by now. That one
        // gets a click of its own.
        if again {
            let now = self.look(&|| self.cancelled()).map_err(|e| say(&e))?;
            if now.as_ref() != Some(r) {
                let mut i = self.inner.lock().unwrap();
                (i.release, i.cancelled) = (now, true);
                return Err(String::new());
            }
        }
        let installer = self.download(r)?;
        self.start(r, &installer)
    }

    /// The installer, whole and checked. The names are ours, not the
    /// server's; a cut off download goes on at the next click.
    fn download(&self, r: &Release) -> Result<PathBuf, String> {
        let dest = self.dir.join(format!("Murmur-{}-setup.exe", r.version));
        let part = self.dir.join(format!("{}.part", r.file.sha256));
        keep_only(&self.dir, &[&dest, &part]);
        let mut progress = |n: u64| {
            self.show(View::Downloading {
                version: r.version.clone(),
                percent: n * 100 / r.file.size.max(1),
            })
        };
        let cancel = || self.cancelled();
        self.client()
            .and_then(|c| c.download_update(&r.file, &dest, &part, &mut progress, &cancel))
            .map_err(|e| say(&e))?;
        Ok(dest)
    }

    fn start(&self, r: &Release, installer: &Path) -> Result<(), String> {
        loop {
            if self.cancelled() {
                return Err(String::new());
            }
            if let Some(busy) = self.host.busy() {
                self.show(View::Waiting {
                    version: r.version.clone(),
                    busy,
                });
                std::thread::sleep(self.poll);
                continue;
            }
            let locked = open_checked(installer, &r.file)?;
            {
                let mut i = self.inner.lock().unwrap();
                if i.cancelled {
                    continue;
                }
                let version = r.version.clone();
                self.set(&mut i, View::Installing { version });
            }
            // The window saves what is being typed.
            std::thread::sleep(self.poll);
            if self.host.busy().is_some() {
                continue;
            }
            log(&format!("installing {}", r.version));
            self.host.run(installer)?;
            // Locked until this app is gone: the installer reads its own file
            // for as long as it runs.
            std::mem::forget(locked);
            return Ok(());
        }
    }
}

/// `p`, if it is exactly the signed file. While the handle is open Windows
/// lets nobody write, replace or delete it.
fn open_checked(p: &Path, f: &LibraryFile) -> Result<std::fs::File, String> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut o, 1); // FILE_SHARE_READ
    let read = o.open(p).and_then(|mut file| {
        let mut h = Sha256::new();
        let n = std::io::copy(&mut file, &mut h)?;
        Ok((file, n, format!("{:x}", h.finalize())))
    });
    match read {
        Ok((file, n, sha)) if n == f.size && sha == f.sha256 => Ok(file),
        Ok(_) => Err(CHANGED.into()),
        Err(e) => Err(format!("Couldn't read the installer: {e}")),
    }
}

/// Delete everything in `dir`, a folder only this module writes, but `keep`.
fn keep_only(dir: &Path, keep: &[&Path]) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if !keep.contains(&e.path().as_path()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

const CHANGED: &str = "The file isn't the signed one, so nothing was installed.";

/// Why it failed, in one line.
fn say(e: &LibraryError) -> String {
    match e.kind {
        ErrorKind::Auth => "The Murmur server refused your key.".into(),
        ErrorKind::Mismatch => CHANGED.into(),
        ErrorKind::NotFound => "The Murmur server no longer has this version.".into(),
        ErrorKind::Io => e.message.clone(),
        _ => "The Murmur server can't be reached.".into(),
    }
}

fn log(what: &str) {
    eprintln!("[updates] {what}");
    crate::debug_log::event("updates", what);
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// The promise of [`open_checked`], which only a real Windows can keep.
    #[test]
    fn a_checked_installer_starts_but_nobody_can_change_it() {
        let dir = std::env::temp_dir().join(format!("murmur-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("setup.exe");
        let system = PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32");
        std::fs::copy(system.join("cmd.exe"), &exe).unwrap();
        let bytes = std::fs::read(&exe).unwrap();
        let file = LibraryFile {
            name: "setup.exe".into(),
            size: bytes.len() as u64,
            sha256: format!("{:x}", Sha256::digest(&bytes)),
        };
        let locked = open_checked(&exe, &file).unwrap();
        assert!(std::fs::write(&exe, "other").is_err());
        assert!(std::fs::rename(&exe, dir.join("other.exe")).is_err());
        assert!(std::fs::remove_file(&exe).is_err());
        // It runs and, like an installer, reads its own file meanwhile.
        let ran = Command::new(&exe)
            .args(["/C", "copy /b setup.exe read.bin && exit 7"])
            .current_dir(&dir)
            .status()
            .unwrap();
        assert_eq!(ran.code(), Some(7));
        assert_eq!(std::fs::read(dir.join("read.bin")).unwrap(), bytes);
        drop(locked);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
