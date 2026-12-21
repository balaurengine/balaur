//! The Android entry point.
//!
//! Android never calls `fn main`. The NativeActivity declared in the APK loads
//! `libmain.so` and invokes `android_main` on a thread of its own, handing over
//! the activity handle that opening a window needs — which is why this is a
//! cdylib and not a binary.
//!
//! It also means a game cannot be fused the way a desktop game is. Appending a
//! pack to the executable works on a desktop because the OS runs that file;
//! here `current_exe` is the app process, not this library, and the library
//! lives inside a zip. So the pack travels as an APK asset, and exporting for
//! Android means writing `game.bpak` into `assets/` and re-signing.
//!
//! One game runs a process (ARCHITECTURE.md): Android calls `android_main`
//! for every `Game` activity it makes, each on a new thread, and only the
//! first call boots. A later one is a second activity's, which `Game` closes.
#![cfg(target_os = "android")]

mod thread_slots;

use std::ffi::CString;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use kiss3d::winit::platform::android::activity::ndk::asset::AssetManager;
use kiss3d::winit::platform::android::activity::{AndroidApp, MainEvent, PollEvent};

/// Whether this process has its game: set by the first `android_main`.
static GAME: AtomicBool = AtomicBool::new(false);

/// Answer a second activity's callbacks until Android destroys it, which
/// `Game` asked for as it was made. Returning at once would drop the handle,
/// and android-activity logs each later callback as an error.
fn see_out(app: &AndroidApp) {
    let mut destroyed = false;
    while !destroyed {
        app.poll_events(None, |event| {
            destroyed |= matches!(event, PollEvent::Main(MainEvent::Destroy));
        });
    }
}

#[allow(
    clippy::no_mangle_with_rust_abi,
    reason = "android-activity declares it `extern \"Rust\"` and calls it so"
)]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    if GAME.swap(true, Ordering::SeqCst) {
        tracing::info!("a second activity over the running game: it closes, the game goes on");
        see_out(&app);
        return;
    }
    // The boot's clock, for its `to first frame` row, as a desktop's `main`.
    balaur::timings::mark_start();
    balaur::logbuf::capture(tracing::level_filters::LevelFilter::INFO);

    // The assets before the handle goes: `init_android` takes the
    // `AndroidApp` by value, and the asset manager comes off it.
    let assets = app.asset_manager();
    if let Some(dir) = app.internal_data_path() {
        balaur::engine_api::set_platform_data_dir(dir);
    }
    balaur::render::keep_android_app(&app);
    kiss3d::window::init_android(app);

    let booted = in_the_apk(&assets, balaur::standalone::BUNDLED_PACK)
        .context("no game in this APK, as in the bare template")
        .and_then(|bytes| balaur::Pack::decode_in_place(&bytes))
        .and_then(|pack| {
            let open = move |file: &str, delivery: balaur::packs::Delivery| {
                delivery.done(in_the_apk(&assets, file));
            };
            balaur::boot_packed(balaur::AppConfig::packed(pack).with_packs(Rc::new(open)))
        });
    if let Err(err) = booted {
        tracing::error!("the game stopped: {err:#}");
    }
}

/// An asset's bytes: mapped where the APK stores it uncompressed, as the
/// exporter does a pack, so the game's files are read in place; inflated
/// where something compressed it since.
fn in_the_apk(assets: &AssetManager, file: &str) -> Result<balaur::PackBytes> {
    let mut asset = assets
        .open(&CString::new(file)?)
        .with_context(|| format!("no {file} in the APK's assets"))?;
    if let Ok(opened) = asset.open_file_descriptor() {
        return balaur::standalone::map_part(
            &std::fs::File::from(opened.fd),
            opened.offset as u64,
            opened.size,
        );
    }
    let bytes = asset
        .buffer()
        .with_context(|| format!("reading {file} from the APK"))?;
    // copy: the asset's own buffer goes with it.
    Ok(Arc::new(bytes.to_vec()))
}
