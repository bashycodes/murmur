//! Saving a user's file so that a crash or a power cut can't empty it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Replace the file at `path`, creating its folder: after a crash it holds the
/// old bytes or the new ones. The new ones are on the disk before the rename,
/// which may otherwise get there first and leave an empty file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write(path, bytes, true)
}

/// [`write_atomic`] without the wait for the disk, so a power cut can leave an
/// empty file: only for a counter or a cache that takes one for "nothing yet".
pub fn write_unsynced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write(path, bytes, false)
}

fn write(path: &Path, bytes: &[u8], sync: bool) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = tmp_of(path);
    let write = || {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        if sync {
            f.sync_all()?;
        }
        drop(f);
        std::fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// A name of its own: two writers of one file never share (and tear) it.
fn tmp_of(path: &Path) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".murmur-{}-{n}.tmp", std::process::id()));
    tmp.into()
}

/// Delete the temp files that saves cut off by a crash left in `dir`. At a
/// start, before anything saves there.
pub fn remove_leftovers(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if f.file_name().to_str().is_some_and(is_leftover) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// A name [`tmp_of`] makes, and nothing else.
fn is_leftover(name: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    name.strip_suffix(".tmp")
        .and_then(|n| n.rsplit_once(".murmur-"))
        .filter(|(file, _)| !file.is_empty())
        .and_then(|(_, id)| id.split_once('-'))
        .is_some_and(|(process, n)| number(process) && number(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_the_file_and_leaves_no_tmp_also_when_it_fails() {
        let d = std::env::temp_dir().join(format!("murmur-core-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let f = d.join("new folder").join("a.json");
        write_atomic(&f, b"old").unwrap();
        write_atomic(&f, b"new").unwrap();
        assert_eq!(std::fs::read(&f).unwrap(), b"new");
        // A folder in the file's place: the rename fails.
        let taken = f.with_file_name("taken");
        std::fs::create_dir_all(taken.join("x")).unwrap();
        write_atomic(&taken, b"new").unwrap_err();
        let left = std::fs::read_dir(f.parent().unwrap()).unwrap().count();
        assert_eq!(left, 2, "a.json and taken");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn only_our_own_leftovers_are_deleted() {
        let d = std::env::temp_dir().join(format!("murmur-core-left-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        remove_leftovers(&d); // no folder yet
        std::fs::create_dir_all(&d).unwrap();
        let keep = [
            "note-1.txt",
            "my.tmp",
            "report.2027-1.tmp",
            "x.murmur-1.tmp",
            "x.murmur-1-a.tmp",
            "x.murmur-1-2.tmp.txt",
            ".murmur-1-2.tmp",
        ];
        for f in keep {
            std::fs::write(d.join(f), "x").unwrap();
        }
        std::fs::write(tmp_of(&d.join("note-1.txt")), "x").unwrap();
        remove_leftovers(&d);
        let left = std::fs::read_dir(&d).unwrap();
        let mut left: Vec<_> = left.map(|f| f.unwrap().file_name()).collect();
        left.sort();
        let mut keep = keep.map(std::ffi::OsString::from);
        keep.sort();
        assert_eq!(left, keep);
        let _ = std::fs::remove_dir_all(&d);
    }
}
