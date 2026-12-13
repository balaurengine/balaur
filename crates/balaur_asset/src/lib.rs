//! Balaur assets: glTF models read into `balaur_geometry`'s meshes, images
//! decoded to pixels, and the `texture` asset.

pub mod glb;
mod glb_checks;
mod glb_material;
pub mod glb_outline;
pub mod pictures;
pub mod pixels;
pub mod texture_asset;
mod vocabulary;
