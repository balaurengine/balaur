//! Pictures a script made from bytes (`image::decode`), held decoded by name,
//! `picture:<n>`, for a widget, a sprite and `render::draw_texture_2d` to
//! draw as they draw a file, until `image::free` lets one go.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use balaur_core::Engine;
use image::RgbaImage;

/// What every picture's name starts with: no file a project ships is named
/// so, since Windows takes no colon in a file's name.
pub const PREFIX: &str = "picture:";

/// Whether `source` names a picture made from bytes rather than a file.
#[must_use]
pub fn is_picture(source: &str) -> bool {
    source.starts_with(PREFIX)
}

/// Where a worker hands over the pictures it made, by name.
pub type Arriving = Arc<Mutex<Vec<(String, Arc<RgbaImage>)>>>;

/// The pictures held, by name.
#[derive(Default)]
pub struct Pictures {
    made: u64,
    /// Moves on every free, so a drawer holding a texture of a freed one
    /// knows to let it go.
    pub freed: u64,
    held: HashMap<String, Arc<RgbaImage>>,
    /// What a worker made, handed over before the name it answers is heard.
    arriving: Arriving,
}

impl Pictures {
    /// A name no picture has had.
    pub fn next_name(&mut self) -> String {
        self.made += 1;
        format!("{PREFIX}{}", self.made)
    }

    pub fn hold(&mut self, name: String, pixels: Arc<RgbaImage>) {
        self.held.insert(name, pixels);
    }

    /// The pixels of the picture `name`, `None` once it is freed.
    pub fn get(&mut self, name: &str) -> Option<Arc<RgbaImage>> {
        self.settle();
        self.held.get(name).cloned()
    }

    /// Whether `name` is still held.
    pub fn holds(&mut self, name: &str) -> bool {
        self.settle();
        self.held.contains_key(name)
    }

    /// Let `name` go; false for a name no picture has.
    pub fn free(&mut self, name: &str) -> bool {
        self.settle();
        let was = self.held.remove(name).is_some();
        self.freed += u64::from(was);
        was
    }

    /// Where a worker puts what it made.
    #[must_use]
    pub fn arriving(&self) -> Arriving {
        Arc::clone(&self.arriving)
    }

    fn settle(&mut self) {
        let arrived = std::mem::take(
            &mut *self
                .arriving
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        self.held.extend(arrived);
    }
}

/// The engine's pictures, made on first use.
pub fn store(eng: &Engine) -> Rc<RefCell<Pictures>> {
    if let Some(pictures) = eng.try_resource::<Pictures>() {
        return pictures;
    }
    eng.insert_resource(Pictures::default());
    eng.resource::<Pictures>()
}
