//! A folder of files a run can make again, held under a size and an age: a
//! read marks a file used, and the least recently used go first.
//!
//! Processes may share one folder. A file pruned while another reads it reads
//! as missing, which a cache makes again.

use std::fs::{self, File}; // os files: a cache is a folder on this machine's disk
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The wall clock, which ages files on disk; never a simulation input.
#[allow(
    clippy::disallowed_methods,
    reason = "a cache file's age is wall time on this machine"
)]
fn now() -> SystemTime {
    SystemTime::now()
}

/// Mark `path` used now, so a prune keeps it over what nothing read.
pub fn touch(path: &Path) {
    let _ = File::options() // whole: opened to set its time, never written
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(now()));
}

/// Drop every file under `dir` unused for `max_age`, then the least recently
/// used until the rest fit in `max_bytes`.
pub fn prune(dir: &Path, max_bytes: u64, max_age: Duration) {
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                folders.push(entry.path());
            } else if meta.is_file() {
                let at = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                files.push((at, meta.len(), entry.path()));
            }
        }
    }
    files.sort();
    let mut total: u64 = files.iter().map(|(_, len, _)| len).sum();
    let now = now();
    for (at, len, path) in files {
        let idle = now.duration_since(at).unwrap_or_default();
        if total <= max_bytes && idle < max_age {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

/// [`prune`] once a process for each folder, off the frame: a cache a run
/// writes into otherwise only grows.
pub fn prune_once(dir: PathBuf, max_bytes: u64, max_age: Duration) {
    #[cfg(not(target_family = "wasm"))]
    {
        use std::sync::{Mutex, OnceLock};
        static PRUNED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
        static POOL: OnceLock<crate::task::Pool> = OnceLock::new();
        let Ok(mut pruned) = PRUNED.lock() else {
            return;
        };
        if pruned.contains(&dir) {
            return;
        }
        pruned.push(dir.clone());
        POOL.get_or_init(|| crate::task::Pool::new("balaur-cache-prune"))
            .submit(move || prune(&dir, max_bytes, max_age), 1);
    }
    #[cfg(target_family = "wasm")]
    let _ = (dir, max_bytes, max_age);
}

#[cfg(test)]
mod tests {
    use super::{prune, touch};
    use std::fs;
    use std::time::{Duration, SystemTime};

    fn aged(path: &std::path::Path, bytes: usize, days_ago: u64) {
        fs::write(path, vec![0u8; bytes]).unwrap();
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
            - Duration::from_secs(days_ago * 86_400);
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }

    #[test]
    fn the_least_recently_used_go_until_the_rest_fit() {
        let dir = tempfile::tempdir().unwrap();
        let (old, mid, new) = (
            dir.path().join("old"),
            dir.path().join("mid"),
            dir.path().join("new"),
        );
        aged(&old, 100, 3);
        aged(&mid, 100, 2);
        aged(&new, 100, 1);
        prune(dir.path(), 200, Duration::MAX);
        assert!(!old.exists() && mid.exists() && new.exists());
    }

    #[test]
    fn a_touched_file_outlives_an_untouched_newer_one() {
        let dir = tempfile::tempdir().unwrap();
        let (read, unread) = (dir.path().join("read"), dir.path().join("unread"));
        aged(&read, 100, 3);
        aged(&unread, 100, 1);
        touch(&read);
        prune(dir.path(), 100, Duration::MAX);
        assert!(read.exists() && !unread.exists());
    }

    #[test]
    fn a_file_past_the_age_goes_however_little_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("shard")).unwrap();
        let stale = dir.path().join("shard").join("stale");
        aged(&stale, 1, 1);
        prune(dir.path(), u64::MAX, Duration::from_secs(60));
        assert!(!stale.exists());
    }
}
