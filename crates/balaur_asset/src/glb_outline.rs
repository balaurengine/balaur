//! What a model file holds, read for a viewer without building it.

use anyhow::Result;

/// What a glTF file holds, counted from its JSON alone: each mesh's name
/// and triangles, the materials, the joints of its skins, and each
/// animation's name and length in seconds.
pub struct ModelOutline {
    pub meshes: Vec<(String, usize)>,
    pub materials: Vec<String>,
    pub joints: usize,
    pub clips: Vec<(String, f32)>,
}

/// The outline of a `.glb` or `.gltf` file's bytes.
///
/// # Errors
/// When the bytes are not glTF.
pub fn outline(bytes: &[u8]) -> Result<ModelOutline> {
    let gltf = gltf::Gltf::from_slice_without_validation(bytes)?;
    let triangles = |primitive: &gltf::Primitive<'_>| {
        primitive
            .indices()
            .map(|indices| indices.count())
            .or_else(|| {
                primitive
                    .get(&gltf::Semantic::Positions)
                    .map(|positions| positions.count())
            })
            .unwrap_or(0)
            / 3
    };
    let meshes = gltf
        .meshes()
        .map(|mesh| {
            let name = mesh
                .name()
                .map_or_else(|| format!("mesh {}", mesh.index()), str::to_owned);
            (
                name,
                mesh.primitives()
                    .map(|primitive| triangles(&primitive))
                    .sum(),
            )
        })
        .collect();
    let materials = gltf
        .materials()
        .map(|material| {
            material.name().map_or_else(
                || format!("material {}", material.index().unwrap_or(0)),
                str::to_owned,
            )
        })
        .collect();
    let joints = gltf.skins().map(|skin| skin.joints().count()).sum();
    let clips = gltf
        .animations()
        .map(|animation| {
            let length = animation
                .samplers()
                .filter_map(|sampler| sampler.input().max())
                .filter_map(|max| {
                    max.as_array()
                        .and_then(|values| values.first())
                        .and_then(serde_json::Value::as_f64)
                })
                .fold(0.0_f64, f64::max);
            let name = animation
                .name()
                .map_or_else(|| format!("clip {}", animation.index()), str::to_owned);
            #[allow(
                clippy::cast_possible_truncation,
                reason = "a clip's length in seconds"
            )]
            (name, length as f32)
        })
        .collect();
    Ok(ModelOutline {
        meshes,
        materials,
        joints,
        clips,
    })
}
