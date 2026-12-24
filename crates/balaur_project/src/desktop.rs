//! The shell around a running game: handing it a URL to open, or a file to
//! show in the file manager.
//!
//! Each shell hands work over its own way. A Mac's workspace is asked in
//! process, which a sandboxed app may do and a helper it runs may not; another
//! desktop's own handler goes through `opener`, a phone's browser through
//! `webbrowser` or an intent on Android, and a browser tab's is `window.open`.
//!
//! Both are effects on the world outside the simulation and neither is
//! recorded, the way rumble is not: a replay must not open a browser window,
//! and nothing about the result feeds a later tick.
//!

use anyhow::{Result, bail};

/// The desktop shell: the system's own handler for a URL, and the file
/// manager. Gated once here rather than on each item inside, which a phone
/// and a tab both lack.
#[cfg(desktop)]
mod shell {
    use std::path::Path;

    use anyhow::{Result, bail};

    #[cfg(target_os = "macos")]
    use super::workspace as system;

    /// Show a file in the file manager, selected where the platform can.
    ///
    /// # Errors
    /// If the path does not exist, or the OS has no file manager to ask.
    pub fn reveal(path: &Path) -> Result<()> {
        if !path.exists() {
            bail!("{} does not exist", path.display());
        }
        system::reveal(path)
    }

    pub(super) fn hand_over(url: &str) -> Result<()> {
        system::open(url)
    }

    #[cfg(not(target_os = "macos"))]
    mod system {
        use std::path::Path;

        use anyhow::Result;

        pub(super) fn open(url: &str) -> Result<()> {
            opener::open(url).map_err(|e| anyhow::anyhow!("opening {url:?}: {e}"))
        }

        pub(super) fn reveal(path: &Path) -> Result<()> {
            opener::reveal(path).map_err(|e| anyhow::anyhow!("revealing {}: {e}", path.display()))
        }
    }
}

/// A Mac's `NSWorkspace`.
#[cfg(target_os = "macos")]
mod workspace {
    use std::path::Path;

    use anyhow::{Context as _, Result, bail};
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSArray, NSString, NSURL};

    pub(super) fn open(url: &str) -> Result<()> {
        let address = NSURL::URLWithString(&NSString::from_str(url))
            .with_context(|| format!("opening {url:?}: not a URL the system reads"))?;
        if !NSWorkspace::sharedWorkspace().openURL(&address) {
            bail!("opening {url:?}: the system found nothing to open it with");
        }
        Ok(())
    }

    pub(super) fn reveal(path: &Path) -> Result<()> {
        let whole = path
            .canonicalize()
            .with_context(|| format!("revealing {}", path.display()))?;
        let file = NSURL::fileURLWithPath(&NSString::from_str(&whole.to_string_lossy()));
        NSWorkspace::sharedWorkspace()
            .activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[file]));
        Ok(())
    }
}

#[cfg(desktop)]
use shell::hand_over;
/// Revealing a file needs a file manager, which only a desktop has, so this
/// exists on a desktop alone.
#[cfg(desktop)]
pub use shell::reveal;

/// Schemes a game may hand the OS. A URL becomes whatever the system has
/// registered for its scheme, so the set is closed rather than open: `file:`
/// opens a local path and every custom scheme is some other program's entry
/// point.
const OPENABLE: [&str; 3] = ["http://", "https://", "mailto:"];

/// Open a URL in whatever the player browses with: on a desktop, a phone or
/// a browser tab.
///
/// # Errors
/// If the scheme is not one a game may open, or this shell has no way to
/// open it.
pub fn open_url(url: &str) -> Result<()> {
    if !OPENABLE.iter().any(|scheme| url.starts_with(scheme)) {
        bail!("open_url takes an http, https or mailto URL, not {url:?}");
    }
    hand_over(url)
}

/// An iPhone's browser through `webbrowser`: `UIApplication.openURL:`.
#[cfg(target_os = "ios")]
fn hand_over(url: &str) -> Result<()> {
    webbrowser::open(url).map_err(|e| anyhow::anyhow!("opening {url:?}: {e}"))
}

/// Android's browser, never the game itself on a link of its own.
#[cfg(target_os = "android")]
fn hand_over(url: &str) -> Result<()> {
    crate::browser_android::open(url).map_err(|e| anyhow::anyhow!("opening {url:?}: {e}"))
}

/// A new tab, which is what a browser has instead of an opener. A popup
/// blocker may refuse one that no click led to, and says so by handing back
/// nothing.
#[cfg(target_family = "wasm")]
fn hand_over(url: &str) -> Result<()> {
    let window = web_sys::window().ok_or_else(|| anyhow::anyhow!("no window to open from"))?;
    match window.open_with_url_and_target(url, "_blank") {
        Ok(Some(_)) => Ok(()),
        Ok(None) => bail!("the browser refused to open {url:?}; a popup blocker wants a click"),
        Err(_) => bail!("the browser could not open {url:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::open_url;

    #[test]
    fn only_the_schemes_a_game_may_open_are_opened() {
        for refused in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "steam://run/440",
            "not a url at all",
        ] {
            let err = open_url(refused).unwrap_err().to_string();
            assert!(err.contains("http"), "{refused}: {err}");
        }
    }
}
