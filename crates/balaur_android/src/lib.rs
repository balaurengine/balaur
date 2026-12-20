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
//! One game runs a process. Android calls `android_main` once for every
//! `Game` activity it makes, each on a new thread of the same process, and it
//! makes a second one when the launcher activity is started over something
//! else in its task or into another task. winit builds one event loop a
//! process and the engine's statics are one game's, so only the first call
//! boots. `Game` (crates/balaur_platform's Java) closes a second activity in
//! favour of the game's, and a later call here only sees that activity out.
//! The same class ends the process when the game's own activity is destroyed,
//! so the next launch is a new process and its first call.
#![cfg(target_os = "android")]

use std::sync::atomic::{AtomicBool, Ordering};

use kiss3d::winit::platform::android::activity::{AndroidApp, MainEvent, PollEvent};

/// Whether this process has its game: set by the first `android_main`.
static GAME: AtomicBool = AtomicBool::new(false);

/// Answer a second activity's callbacks until Android destroys it, which
/// `Game` asked for as it was made: each one waits on the main thread for
/// this thread to take it, and the handle has to outlive them all.
fn see_out(app: &AndroidApp) {
    let mut destroyed = false;
    while !destroyed {
        app.poll_events(None, |event| {
            destroyed |= matches!(event, PollEvent::Main(MainEvent::Destroy));
        });
    }
}

/// Where an exported game puts its pack inside the APK.
const PACK_ASSET: &std::ffi::CStr = c"game.bpak";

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

    // Read the pack before handing the handle over: `init_android` takes the
    // `AndroidApp` by value, and the asset manager comes off it.
    let assets = app.asset_manager();
    if let Some(dir) = app.internal_data_path() {
        balaur::engine_api::set_platform_data_dir(dir);
    }
    balaur::render::keep_android_app(&app);
    kiss3d::window::init_android(app);

    let Some(mut asset) = assets.open(PACK_ASSET) else {
        tracing::error!(
            "no {PACK_ASSET:?} in the APK assets: this is the bare template, \
             not an exported game"
        );
        return;
    };
    // Mapped where the APK stores the pack uncompressed, so the game's files
    // are read in place; a compressed one is inflated, decoded, and let go.
    let pack = match asset.open_file_descriptor() {
        Ok(opened) => {
            let file = std::fs::File::from(opened.fd);
            balaur::standalone::map_part(&file, opened.offset as u64, opened.size)
                .and_then(|bytes| balaur::Pack::decode_in_place(&bytes))
        }
        Err(_) => match asset.buffer() {
            Ok(bytes) => balaur::Pack::decode(bytes),
            Err(err) => {
                tracing::error!("reading {PACK_ASSET:?} from the APK: {err}");
                return;
            }
        },
    };
    drop(asset);
    if let Err(err) = pack.and_then(balaur::boot_pack) {
        tracing::error!("the game stopped: {err:#}");
    }
}
