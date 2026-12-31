//! Saving a user's file so that a crash or a power cut can't empty it.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Replace the file at `path`, creating its folder: after a crash it holds the
/// old bytes or the new ones. The new ones are on the disk before the rename,
/// which may otherwise get there first and leave an empty file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // A name of its own: two writers of one file never share (and tear) it.
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".{}-{n}.tmp", std::process::id()));
    let write = || {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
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
}
