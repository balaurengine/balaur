//! The recording of a build with no microphone: nothing opens, so nothing is
//! ever written.

use std::sync::Arc;

use super::options::Options;
use super::{Opened, Take};

#[derive(Debug, Default)]
pub(super) struct Part {
    pub(super) bytes: Vec<u8>,
    pub(super) seconds: f64,
}

pub(super) enum Written {
    #[allow(dead_code, reason = "said by a build with a microphone")]
    Chunk(Part),
    Done(Part),
}

pub(super) struct Worker {
    done: bool,
}

impl Worker {
    pub(super) fn new(_: Arc<Take>, _: Options) -> Self {
        Self { done: false }
    }

    #[allow(
        clippy::unused_self,
        reason = "the shape a build with a microphone has"
    )]
    pub(super) fn sound(&mut self, _: Vec<f32>) {}

    pub(super) fn end(&mut self, opened: Opened) {
        self.forget(opened);
    }

    pub(super) fn forget(&mut self, opened: Opened) {
        drop(opened);
        self.done = true;
    }

    pub(super) fn next(&mut self) -> Option<Written> {
        std::mem::take(&mut self.done).then(|| Written::Done(Part::default()))
    }
}
