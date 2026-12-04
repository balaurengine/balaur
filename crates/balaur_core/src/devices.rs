//! The devices a game can be previewed as on a desktop: what each one's
//! screen covers (a notch, a status bar, a home bar, a Mac window's buttons),
//! so a layout keeping clear of them can be seen and tested without the
//! device. `balaur run --device` previews the whole window as one, and a
//! `viewport`'s `device` previews what sits in it.

use crate::engine::Engine;
use crate::project::Titlebar;

/// What a device draws over the edges of its screen, for the preview to draw
/// the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chrome {
    /// An iPhone's island at the top, or at the side held sideways, and its
    /// home bar.
    Island,
    /// An Android phone's camera hole and its gesture bar.
    PunchHole,
    /// An iPad's home bar alone.
    HomeBar,
    /// A Mac window's three buttons, over a see-through title bar.
    WindowButtons,
}

/// One device a game can be previewed as. Every length is in design pixels
/// (points), as the device's own UI measures them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Device {
    /// The word that names it: `balaur run --device <name>`, a `viewport`'s
    /// `device`.
    pub name: &'static str,
    /// Its screen as it is usually held, width then height: upright for a
    /// phone or a tablet, wide for a Mac.
    pub size: [f32; 2],
    /// Left, top, right and bottom insets held upright.
    pub portrait: [f32; 4],
    /// The same held sideways, the camera at the left.
    pub landscape: [f32; 4],
    pub chrome: Chrome,
}

pub const IPHONE: &str = "iphone";
pub const ANDROID: &str = "android";
pub const IPAD: &str = "ipad";
pub const MAC: &str = "mac";

const DEVICES: &[Device] = &[
    // An iPhone with the island, 6.1 inches: 59 over the island, 34 under
    // the home bar; sideways the island's side and its mirror keep 59, the
    // home bar 21.
    Device {
        name: IPHONE,
        size: [393.0, 852.0],
        portrait: [0.0, 59.0, 0.0, 34.0],
        landscape: [59.0, 0.0, 59.0, 21.0],
        chrome: Chrome::Island,
    },
    // A Pixel-sized Android phone drawn edge to edge: the status bar over
    // the camera hole, the gesture bar under the content.
    Device {
        name: ANDROID,
        size: [412.0, 915.0],
        portrait: [0.0, 36.0, 0.0, 24.0],
        landscape: [36.0, 0.0, 0.0, 24.0],
        chrome: Chrome::PunchHole,
    },
    // An 11-inch iPad: the status bar and the home bar, either way it is held.
    Device {
        name: IPAD,
        size: [834.0, 1194.0],
        portrait: [0.0, 24.0, 0.0, 20.0],
        landscape: [0.0, 24.0, 0.0, 20.0],
        chrome: Chrome::HomeBar,
    },
    // A Mac window: nothing covered but what the title bar's buttons do,
    // which `titlebar` says.
    Device {
        name: MAC,
        size: [1280.0, 800.0],
        portrait: [0.0; 4],
        landscape: [0.0; 4],
        chrome: Chrome::WindowButtons,
    },
];

impl Device {
    /// The device a word names, or `None` for `none` and any other word.
    #[must_use]
    pub fn named(name: &str) -> Option<&'static Self> {
        DEVICES.iter().find(|device| device.name == name)
    }

    /// Every device's name, in the order a picker offers them.
    pub fn names() -> impl Iterator<Item = &'static str> {
        DEVICES.iter().map(|device| device.name)
    }

    /// What the edges of a screen `size` wide and tall cover, held the way
    /// that size says.
    #[must_use]
    pub fn insets(&self, size: [f32; 2]) -> [f32; 4] {
        if size[0] > size[1] {
            self.landscape
        } else {
            self.portrait
        }
    }

    /// The see-through title bar a `[window] titlebar` of `style` gives this
    /// device, as [`crate::facts::DeviceFacts::titlebar`] spells it: its
    /// height, then how far the window's buttons reach in from the left and
    /// from the right. Zero on all but a Mac, and where the system draws its
    /// own bar above the content.
    #[must_use]
    pub fn titlebar(&self, style: Titlebar) -> [f32; 3] {
        match (self.chrome, style) {
            // As AppKit places them: centred in a 32-point band with the
            // first 7 in, or in the toolbar's 52 with it 20 in; the reach is
            // the last button's far edge and that margin again.
            (Chrome::WindowButtons, Titlebar::Overlay) => [32.0, 68.0, 0.0],
            (Chrome::WindowButtons, Titlebar::Unified) => [52.0, 92.0, 0.0],
            _ => [0.0; 3],
        }
    }
}

/// The device the whole window is previewed as, for `balaur run --device`.
struct Previewed(&'static Device);

/// Preview the window as `device` from here on: its size, what its screen
/// covers, and its shape drawn over the game.
pub fn preview(eng: &Engine, device: &'static Device) {
    eng.insert_resource(Previewed(device));
}

/// The device the window is previewed as, if any.
#[must_use]
pub fn previewed(eng: &Engine) -> Option<&'static Device> {
    eng.try_resource::<Previewed>()
        .map(|previewed| previewed.borrow().0)
}
