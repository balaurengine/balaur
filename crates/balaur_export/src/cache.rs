//! What an export makes that its inputs alone decide, kept in a directory by
//! the hash of those inputs (`--cache`, or `BALAUR_EXPORT_CACHE`), so the
//! next export of the same game skips it: every target's, a rebuild's.
//!
//! Exports may share one directory at once. An entry is written beside its
//! place and renamed into it, so a reader finds a whole entry or none; each
//! carries the hash of its bytes, and one that does not match is made again.
//! A read sets an entry's time, and what is left over the size cap goes
//! oldest first, as does what nothing has read in `MAX_AGE`, 30 days.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

/// Where an export looks for its cache when `--cache` names none.
pub const DIR_VAR: &str = "BALAUR_EXPORT_CACHE";
/// The most the cache keeps, in megabytes, when it names one.
pub const MB_VAR: &str = "BALAUR_EXPORT_CACHE_MB";
/// What the cache keeps when [`MB_VAR`] says nothing.
const DEFAULT_MB: u64 = 4096;
/// An entry nothing has read for this long goes.
const MAX_AGE: Duration = Duration::from_hours(30 * 24);
/// The wall clock, which ages entries on disk; never a simulation input.
#[allow(
    clippy::disallowed_methods,
    reason = "a cache entry's age is wall time on the machine that exports"
)]
fn now() -> SystemTime {
    SystemTime::now()
}

/// The bytes of a sha256.
const DIGEST: usize = 32;

/// One export's cache directory.
#[derive(Clone)]
pub struct Cache {
    dir: PathBuf,
    max_bytes: u64,
}

/// The hash `parts` come to, each part's length before it so no two lists of
/// parts share one: the name of the entry they make.
#[must_use]
pub fn key(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hex(&hash.finalize())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

impl Cache {
    /// The cache at `dir`, or at [`DIR_VAR`] when `dir` is `None`; `None`
    /// when neither names one, or it cannot be made, which an export goes on
    /// without.
    #[must_use]
    pub fn open(dir: Option<&Path>) -> Option<Self> {
        let dir = match dir {
            Some(dir) => dir.to_path_buf(),
            None => PathBuf::from(std::env::var_os(DIR_VAR).filter(|d| !d.is_empty())?),
        };
        if let Err(err) = std::fs::create_dir_all(&dir) {
            tracing::warn!("no export cache at {}: {err}", dir.display());
            return None;
        }
        let max_mb = std::env::var(MB_VAR)
            .ok()
            .and_then(|mb| mb.trim().parse().ok())
            .unwrap_or(DEFAULT_MB);
        Some(Self {
            dir,
            max_bytes: max_mb.saturating_mul(1 << 20),
        })
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(&key[..2]).join(key)
    }

    /// The entry under `key`, when there is a whole one.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.path(key);
        let mut bytes = std::fs::read(&path).ok()?;
        let at = bytes.len().checked_sub(DIGEST)?;
        if Sha256::digest(&bytes[..at]).as_slice() != &bytes[at..] {
            let _ = std::fs::remove_file(&path);
            return None;
        }
        bytes.truncate(at);
        // The time [`Cache::prune`] goes by; an entry still read stays.
        let _ = std::fs::File::options() // whole: opened to set its time, never written
            .write(true)
            .open(&path)
            .and_then(|file| file.set_modified(now()));
        Some(bytes)
    }

    /// Keep `bytes` under `key`. A write that fails is said and passed over:
    /// the export has what it made either way.
    pub fn put(&self, key: &str, bytes: &[u8]) {
        let path = self.path(key);
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| {
                let mut whole = Vec::with_capacity(bytes.len() + DIGEST);
                whole.extend_from_slice(bytes);
                whole.extend_from_slice(&Sha256::digest(bytes));
                balaur::whole::write_cached(&path, whole)
            });
        if let Err(err) = written {
            tracing::warn!("not kept in the export cache, {}: {err}", path.display());
        }
    }

    /// Drop what nothing has read for `MAX_AGE`, 30 days, then the oldest entries
    /// until the cache is under its cap.
    pub fn prune(&self) {
        let mut entries: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        for shard in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            for entry in std::fs::read_dir(shard.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                let Ok(meta) = entry.metadata() else { continue };
                if meta.is_file() {
                    let at = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    entries.push((at, meta.len(), entry.path()));
                }
            }
        }
        entries.sort();
        let mut total: u64 = entries.iter().map(|(_, len, _)| len).sum();
        let now = now();
        for (at, len, path) in entries {
            let idle = now.duration_since(at).unwrap_or_default();
            if total <= self.max_bytes && idle < MAX_AGE {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Cache, key};

    fn cache(dir: &std::path::Path, max_bytes: u64) -> Cache {
        Cache {
            dir: dir.to_path_buf(),
            max_bytes,
        }
    }

    #[test]
    fn an_entry_reads_back_as_it_was_kept() {
        let dir = tempfile::tempdir().unwrap();
        let cache = cache(dir.path(), u64::MAX);
        let k = key(&[b"object", b"int x;"]);
        assert_eq!(cache.get(&k), None);
        cache.put(&k, b"bytes");
        assert_eq!(cache.get(&k).as_deref(), Some(&b"bytes"[..]));
    }

    #[test]
    fn a_key_tells_its_parts_apart() {
        assert_ne!(key(&[b"ab", b"c"]), key(&[b"a", b"bc"]));
        assert_eq!(key(&[b"a"]), key(&[b"a"]));
    }

    #[test]
    fn an_entry_that_does_not_match_its_hash_is_made_again() {
        let dir = tempfile::tempdir().unwrap();
        let cache = cache(dir.path(), u64::MAX);
        let k = key(&[b"pack"]);
        cache.put(&k, b"whole bytes");
        let path = cache.path(&k);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[0] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(cache.get(&k), None);
        assert!(!path.exists());
    }

    #[test]
    fn the_least_lately_read_entries_go_first_past_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let cache = cache(dir.path(), 200);
        let (old, new) = (key(&[b"old"]), key(&[b"new"]));
        cache.put(&old, &[0; 100]);
        let past = super::now() - std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(cache.path(&old))
            .unwrap()
            .set_modified(past)
            .unwrap();
        cache.put(&new, &[1; 100]);
        cache.prune();
        assert_eq!(cache.get(&old), None);
        assert_eq!(cache.get(&new).map(|b| b.len()), Some(100));
    }

    #[test]
    fn an_entry_nothing_read_for_a_month_goes_under_the_cap_too() {
        let dir = tempfile::tempdir().unwrap();
        let cache = cache(dir.path(), u64::MAX);
        let k = key(&[b"stale"]);
        cache.put(&k, b"x");
        let past = super::now() - super::MAX_AGE * 2;
        std::fs::File::options()
            .write(true)
            .open(cache.path(&k))
            .unwrap()
            .set_modified(past)
            .unwrap();
        cache.prune();
        assert!(!cache.path(&k).exists());
    }
}
