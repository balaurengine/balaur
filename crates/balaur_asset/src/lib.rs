//! Balaur assets: glTF models read into `balaur_geometry`'s meshes, images
//! decoded to pixels, and the `texture` asset.

pub mod glb;
pub mod glb_outline;
mod glb_checks;
mod glb_material;
pub mod pixels;
pub mod texture_asset;
mod vocabulary;
