//! `balaur check` reads a project and plays nothing: no plugin it loads asks
//! for a sound device, which a machine with none would warn about.

#![cfg(feature = "audio")]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A plugin that plays a sound while it loads and says whether that asked
/// for the device.
struct Plays(Arc<AtomicBool>);

impl balaur_plugin::Plugin for Plays {
    fn name(&self) -> &'static str {
        "plays"
    }

    fn declare(&mut self, reg: &mut balaur_plugin::Registry<'_>) -> anyhow::Result<()> {
        let state = reg.engine().resource::<balaur_audio::AudioState>();
        state
            .borrow_mut()
            .play(b"not audio".to_vec(), 1.0, 1.0, false);
        self.0
            .store(state.borrow().device_asked(), Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn a_check_asks_for_no_sound_device() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("project.toml"), "name = \"quiet\"\n").unwrap();
    let asked = Arc::new(AtomicBool::new(true));
    balaur::check_project_using(dir.path(), &mut [Box::new(Plays(Arc::clone(&asked)))]).unwrap();
    assert!(
        !asked.load(Ordering::SeqCst),
        "a plugin the check loads opened the sound device"
    );
}
