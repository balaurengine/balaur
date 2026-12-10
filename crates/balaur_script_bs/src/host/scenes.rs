//! The scenes binding each script, which the trap lint proves a script's
//! own children against.

use std::collections::BTreeMap;
use std::sync::Arc;

use balaur_bs::BoundScene;

use super::BsHost;

/// Each script's binding scenes; `None` where one could not be read whole.
pub(super) type BoundScenes = BTreeMap<String, Option<Arc<[BoundScene]>>>;

impl BsHost {
    #[cfg(feature = "compile")]
    /// The scenes binding the script at `key`, read once for every file.
    pub(super) fn bound_scenes(&self, key: &str) -> Option<Arc<[BoundScene]>> {
        let mut cached = self.inner.bound_scenes.borrow_mut();
        let scenes = cached.get_or_insert_with(|| read(&self.inner.root));
        scenes.get(key)?.clone()
    }

    #[cfg(feature = "compile")]
    pub(super) fn forget_bound_scenes(&self) {
        self.inner.bound_scenes.borrow_mut().take();
    }
}

fn read(root: &std::path::Path) -> BoundScenes {
    balaur_core::attachments::bound_subtrees(root)
        .into_iter()
        .map(|(script, bound)| {
            let bound = bound.map(|bound| {
                bound
                    .into_iter()
                    .map(|one| BoundScene {
                        scene: one.scene,
                        paths: one.paths,
                        uniques: one.uniques,
                    })
                    .collect()
            });
            (script, bound)
        })
        .collect()
}
