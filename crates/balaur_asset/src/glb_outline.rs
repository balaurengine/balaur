//! What a model file holds, read for a viewer without building it.

use anyhow::Result;

/// What a glTF file holds, counted from its JSON, and a `.glb`'s buffer where
/// the JSON leaves a clip's length out: each mesh's name and triangles, the
/// materials, the joints of its skins, and each animation's name and length
/// in seconds.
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
                .channels()
                .filter_map(|channel| input_end(&gltf, &channel))
                .fold(0.0_f32, f32::max);
            let name = animation
                .name()
                .map_or_else(|| format!("clip {}", animation.index()), str::to_owned);
            (name, length)
        })
        .collect();
    Ok(ModelOutline {
        meshes,
        materials,
        joints,
        clips,
    })
}

/// The last time a channel keys: its input's `max`, or, where the file leaves
/// that out, the last key in a `.glb`'s own buffer.
fn input_end(gltf: &gltf::Gltf, channel: &gltf::animation::Channel<'_>) -> Option<f32> {
    let bounded = channel.sampler().input().max().and_then(|max| {
        max.as_array()
            .and_then(|values| values.first())
            .and_then(serde_json::Value::as_f64)
    });
    if let Some(max) = bounded {
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a clip's length in seconds"
        )]
        return Some(max as f32);
    }
    let reader = channel.reader(|buffer| match buffer.source() {
        gltf::buffer::Source::Bin => gltf.blob.as_deref(),
        gltf::buffer::Source::Uri(_) => None,
    });
    reader.read_inputs().and_then(Iterator::last)
}
