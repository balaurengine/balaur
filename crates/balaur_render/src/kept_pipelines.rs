//! What the graphics driver compiled, kept between launches. A phone takes a
//! tenth of a second for one pipeline and leaves it to the program to keep
//! them; a desktop's driver, and Metal, keep their own and answer nothing here.

use std::path::PathBuf;

use balaur_core::Engine;

/// Where this project's are kept: its own folder, which nothing else writes,
/// since the driver reads the file as it is.
pub(crate) fn dir(eng: &Engine) -> PathBuf {
    balaur_core::engine_api::user_data_dir_of(eng).join("pipelines")
}

/// Pipelines were just built: write them down once the page they came with has
/// had time to build the rest, on a thread of their own.
#[cfg(target_family = "wasm")]
pub(crate) const fn keep() {}

/// Pipelines were just built: write them down once the page they came with has
/// had time to build the rest, on a thread of their own.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn keep() {
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Whether a write is on its way that will hold what was just built.
    static OWED: AtomicBool = AtomicBool::new(false);

    let Some(compiled) = kiss3d::context::Context::get().compiled_pipelines() else {
        return;
    };
    if OWED.swap(true, Ordering::Relaxed) {
        return;
    }
    let started = std::thread::Builder::new()
        .name("kept pipelines".into())
        .spawn(move || {
            // A deadline, not a poll: one wake, and no event says a page is done.
            std::thread::sleep(SETTLED);
            // Before the read: what is built from here on asks for its own.
            OWED.store(false, Ordering::Relaxed);
            if let Some(data) = compiled.data()
                && let Err(why) = write(compiled.file(), &data)
            {
                tracing::warn!("the compiled pipelines were not kept: {why}");
            }
        });
    if let Err(why) = started {
        OWED.store(false, Ordering::Relaxed);
        tracing::warn!("no thread to keep the compiled pipelines: {why}");
    }
}

/// How long after a pipeline was built the write waits for the others.
#[cfg(not(target_family = "wasm"))]
const SETTLED: std::time::Duration = std::time::Duration::from_secs(2);

/// The most a file may hold. A driver never forgets a pipeline no project uses
/// any more, so past this the next launch starts over.
#[cfg(not(target_family = "wasm"))]
const MOST: usize = 32 << 20;

/// Whether `file` was written: one holding `data` already is left alone, as after
/// a launch that compiled nothing new.
#[cfg(not(target_family = "wasm"))]
fn write(file: &std::path::Path, data: &[u8]) -> std::io::Result<bool> {
    let held = std::fs::read(file).ok(); // os files: kiss3d reads it before the app has files
    if data.len() > MOST {
        if held.is_some() {
            std::fs::remove_file(file)?; // os files: as read above
        }
        return Ok(false);
    }
    if held.is_some_and(|held| held == data) {
        return Ok(false);
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?; // os files: as read above
    }
    balaur_core::whole::write_cached(file, data)?;
    Ok(true)
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::{MOST, write};

    #[test]
    fn a_file_is_written_when_it_changes_and_dropped_when_it_outgrows_its_room() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pipelines/driver");
        assert!(write(&file, b"one").unwrap());
        assert!(!write(&file, b"one").unwrap(), "the same bytes again");
        assert!(write(&file, b"two").unwrap());
        let too_much = vec![0; MOST + 1];
        assert!(!write(&file, &too_much).unwrap());
        assert!(!file.exists());
        assert!(!write(&file, &too_much).unwrap(), "with no file to drop");
    }
}
