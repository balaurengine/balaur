//! The `material` asset: a shader, the `@if` features that pick its variant,
//! and the values its uniforms take.
//!
//! A material is data; the shader it names is source. Which values a shader
//! takes is the shader's own business, so the fields are read off its
//! `Params` struct once it is linked rather than declared a second time here
//! — a material that sets a value the shader does not read says so, and a
//! shader that grows a field needs no edit anywhere else.

use anyhow::{Result, anyhow, bail};
use balaur_core::Engine;

use crate::vocabulary::keys as k;
use balaur_core::hecs::Entity;
use balaur_plugin::Registry;

#[cfg(feature = "compile")]
pub use crate::material_compile::fields;
pub use crate::material_compile::{
    Compiled, Field, FieldType, TRANSPARENT_ENTRY, compile, pack, transparent_variant,
};

pub(crate) use crate::material_check::{install_material_check, install_material_params};
pub use crate::material_surface::{
    AlphaMode, Builtin, Parallax, Surface, SurfaceSsr, TraceSurface, View, builtin_of,
};
use crate::material_surface::{parse_builtin, parse_surface};
use crate::vocabulary::words;

const FEATURES: &str = "features";

/// The asset type name, and what an `asset`-typed property asks for.
pub const MATERIAL_ASSET_TYPE: &str = "material";

/// A file a material names, as its own project would find it. A material
/// handed in by absolute path — the editor mirrors a game's files that way —
/// names its shader and textures relative to that game, not this engine's
/// root, so the path is joined under the root that owns the material.
#[must_use]
pub fn project_path(eng: &Engine, reference: &str, path: &str) -> Option<String> {
    let material = std::path::Path::new(reference);
    if !balaur_core::files::rooted(material) {
        return None;
    }
    let owner = balaur_core::document_paths::owner_of(eng, material)?;
    Some(owner.join(path).to_string_lossy().into_owned())
}

/// The shader a material names, read against the material's own project.
pub(crate) fn shader_text(eng: &Engine, reference: &str, shader: &str) -> Result<String> {
    if let Some(full) = project_path(eng, reference, shader)
        && let Ok(bytes) = balaur_core::files::backend(eng).read(std::path::Path::new(&full))
    {
        return Ok(String::from_utf8(bytes)?);
    }
    balaur_core::project::scene_text(eng, shader)
}

/// Which bind group a material's own uniform takes. Groups 0, 1 and 2 are
/// the frame, the object and its texture, as every Balaur material lays them
/// out.
pub const PARAMS_GROUP: u32 = 3;

/// One value a material sets, in the shape its `[params]` table wrote it.
#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    Float(f32),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Vec4([f32; 4]),
    /// An image bound to one of [`TEXTURE_SLOTS`], rather than a number in
    /// the uniform block. A param named for a slot and given a file path.
    Texture(String),
}

impl Param {
    /// How the value would be spelled in WGSL, for an error that has to name
    /// both sides of a mismatch.
    pub(crate) fn type_name(&self) -> &'static str {
        match self {
            Param::Float(_) => words::shader_types::F32,
            Param::Vec2(_) => "vec2<f32>",
            Param::Vec3(_) => "vec3<f32>",
            Param::Vec4(_) => "vec4<f32>",
            Param::Texture(_) => "texture_2d<f32>",
        }
    }

    pub(crate) fn floats(&self) -> &[f32] {
        match self {
            Param::Float(v) => std::slice::from_ref(v),
            Param::Vec2(v) => v,
            Param::Vec3(v) => v,
            Param::Vec4(v) => v,
            // Not a number in the block: a texture is bound, not uploaded.
            Param::Texture(_) => &[],
        }
    }
}

/// The texture slots the 3D contract declares, in binding order. A `[params]`
/// key named for one and given a file path binds that slot; every slot a
/// material leaves out gets a one-pixel fallback, so a shader never branches
/// on absence.
pub const TEXTURE_SLOTS: &[&str] = &[
    "albedo",
    "normal",
    "metallic_roughness",
    "occlusion",
    "emissive",
    "height",
];

/// The images a 2D material binds beside the node's own, in binding order:
/// `texture_1` to `texture_4` in `package::sprite`.
pub const SPRITE_TEXTURE_SLOTS: &[&str] = &["texture_1", "texture_2", "texture_3", "texture_4"];

/// Whether `name` is one of [`TEXTURE_SLOTS`] or [`SPRITE_TEXTURE_SLOTS`].
#[must_use]
pub fn is_texture_slot(name: &str) -> bool {
    TEXTURE_SLOTS.contains(&name) || SPRITE_TEXTURE_SLOTS.contains(&name)
}

/// Image extensions a `[params]` string is read as a texture path for. A
/// colour is `#rrggbb`, and a slot name with anything else is an error.
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "tga", "hdr", "exr"];

fn names_an_image(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    IMAGE_EXTENSIONS
        .iter()
        .any(|extension| lower.ends_with(&format!(".{extension}")))
}

/// A parsed `material` asset.
#[derive(Clone, Debug, Default)]
pub struct Material3d {
    /// Project-relative path to the WESL shader this material draws with;
    /// empty draws with kiss3d's own material, set from [`Self::builtin`].
    pub shader: String,
    /// `@if` flags, in the order written; chosen when the shader is linked.
    pub features: Vec<(String, bool)>,
    /// Values for the shader's `Params` fields, by name, and the images
    /// bound to the texture slots.
    pub params: Vec<(String, Param)>,
    /// How a node drawing this rasterizes, from the `[surface]` table.
    pub surface: Surface,
    /// What a material with no `shader` sets on kiss3d's own material;
    /// `None` for one with a shader.
    pub builtin: Option<Builtin>,
}

/// The feature a material names to be handed a colour per vertex.
pub const VERTEX_COLOR: &str = "vertex_color";

/// The feature a material names to be handed a multimesh instance's four
/// floats of custom data, Godot's `INSTANCE_CUSTOM`.
pub const INSTANCE_CUSTOM: &str = "instance_custom";

impl Material3d {
    /// The image each texture slot is bound to, in [`TEXTURE_SLOTS`] order;
    /// `None` for a slot this material left out.
    #[must_use]
    pub fn textures(&self) -> Vec<Option<&str>> {
        self.bound(TEXTURE_SLOTS)
    }

    /// The image each of [`SPRITE_TEXTURE_SLOTS`] is bound to, in order.
    #[must_use]
    pub fn sprite_textures(&self) -> Vec<Option<&str>> {
        self.bound(SPRITE_TEXTURE_SLOTS)
    }

    fn bound(&self, slots: &[&str]) -> Vec<Option<&str>> {
        slots
            .iter()
            .map(|slot| {
                self.params.iter().find_map(|(name, param)| match param {
                    Param::Texture(path) if name == slot => Some(path.as_str()),
                    _ => None,
                })
            })
            .collect()
    }

    /// Whether `features` asks for the last frame as `screen_texture`.
    #[must_use]
    pub fn reads_screen(&self) -> bool {
        self.features
            .iter()
            .any(|(name, on)| name == words::SCREEN && *on)
    }

    /// Whether `features` asks for a colour per vertex. Only a material that
    /// does gets the attribute, so nothing else pays for the buffer.
    #[must_use]
    pub fn reads_vertex_color(&self) -> bool {
        self.features
            .iter()
            .any(|(name, on)| name == VERTEX_COLOR && *on)
    }

    /// Whether `features` asks for each instance's custom data, which the
    /// pipeline then carries as one more per-instance attribute.
    #[must_use]
    pub fn reads_instance_custom(&self) -> bool {
        self.features
            .iter()
            .any(|(name, on)| name == INSTANCE_CUSTOM && *on)
    }
}

/// What a definition table holds, for the generated reference.
pub(crate) const MATERIAL_ASSET_DOC: &str = r##"A shader and its values, or kiss3d's own surface and its values. `shader` names a `.wesl` file, `[features]` sets its `@if` flags, `[params]` fills its `Params` struct by field name. A material with no `shader` draws a 3D node with kiss3d's own material, and its `[params]` are that material's; on a 2D node it draws the built-in material, lit per pixel by every `light2d` when its `normal` slot names a normal map. Its `[surface]` is read in both dimensions: how a node blends, which sides draw and whether the scene hides it.

```toml
[[assets]]
id = "water"
type = "material"
shader = "shaders/water.wesl"
features = { lit = true }
# a number is an f32, [x, y] a vec2, [x, y, z] a vec3, [x, y, z, w] or "#rrggbb"/"#rrggbbaa" a vec4
params = { speed = 0.4, tint = "#3aa0ff" }

# How a node drawing it rasterizes, rather than what colour it comes out.
[surface]
alpha = "blend"              # auto (the default: solid in 3D, in 2D as the texture was uploaded),
                             # opaque, mask (a cutout), blend, premultiplied (a blend whose colour
                             # carries its alpha; a shader draws it as blend), or the 2D blends
                             # add, multiply and screen, which a 3D surface draws as blend
alpha_cutoff = 0.5           # what a mask drops a fragment below
double_sided = true          # unset is the node's own: the front alone in 3D, both sides in 2D and on text
depth_test = true            # off draws it over everything drawn before it
transmission = 0.9           # above zero is glass: it refracts the scene behind it
ior = 1.5                    # how sharply it bends light
thickness = 0.2              # how far light travels inside it, in world units
attenuation_color = "#dff0ea"
attenuation_distance = 2.0
mirror = true                # show the scene reflected in this surface's own plane
mirror_intensity = 1.0
mirror_falloff = 0.0         # above zero fades the reflection as the surface turns away
mirror_normal = [0.0, 1.0, 0.0]   # which way the plane faces in the node's own space
mirror_resolution_scale = 1.0     # the mirror's picture against the viewport, 0.01 to 4
mirror_render_layers = ["1", "2"] # what the mirror draws, by render_layers; unset follows the camera
trace_surface = "glass"      # what the path tracer takes it for: opaque, glass, metal or light
ssr = true                   # take screen-space reflections, while the camera's post has `ssr`;
                             # a node with a shader material writes none yet
ssr_intensity = 1.0
ssr_infinite_thickness = false    # count every depth crossing as a hit, for thin geometry
ssr_distance_fade = true
ssr_fresnel = false               # stronger at a glancing angle
```

With no `shader`, `[params]` takes kiss3d's surface values and the texture slots:

```toml
[[assets]]
id = "lacquer"
type = "material"
# view = "normals"           # or "uvs": draw kiss3d's debug material instead of the surface

[params]
metallic = 0.0
roughness = 0.5
emission_color = "#000000"
specular_tint = "#ffffff"
reflectance = 0.5            # 0.5 is the 4% a common dielectric reflects head-on
clearcoat = 1.0              # a thin glossy layer on top, as car paint has
clearcoat_roughness = 0.05
anisotropy = 0.0             # -1 to 1 stretches the highlight across or along the tangent
anisotropy_rotation_degrees = 0.0
subsurface = 0.0             # read by the path tracer only
subsurface_radius = 0.0      # read by nothing yet
normal = "art/panel_n.png"   # albedo, normal, metallic_roughness, occlusion, emissive, height;
                             # on a 2D node, `normal` lights it per pixel by every light2d
normal_scale = 1.0           # 2D: how far the normal map bends the surface; zero lights it flat
specular_shininess = 16.0    # 2D: how tight a light's highlight is; higher is smaller and sharper
specular_strength = 0.0      # 2D: how bright the highlight is; zero draws none
height = "art/panel_h.png"
parallax_scale = 0.1         # how deep the height map reads, in UV units
parallax_layers = 16
parallax_method = "relief"   # occlusion, or relief refined by parallax_relief_steps
parallax_relief_steps = 8
```"##;

/// `#rrggbb` or `#rrggbbaa` as four channels in 0..=1.
pub(crate) fn hex_rgba(text: &str) -> Option<[f32; 4]> {
    let hex = text.strip_prefix('#')?;
    let channel = |i: usize| {
        u8::from_str_radix(hex.get(i..i + 2)?, 16)
            .ok()
            .map(|b| f32::from(b) / 255.0)
    };
    match hex.len() {
        6 => Some([channel(0)?, channel(2)?, channel(4)?, 1.0]),
        8 => Some([channel(0)?, channel(2)?, channel(4)?, channel(6)?]),
        _ => None,
    }
}

pub(crate) fn parse_param(name: &str, value: &toml::Value) -> Result<Param> {
    if let Some(text) = value.as_str() {
        if names_an_image(text) {
            if !is_texture_slot(name) {
                bail!(
                    "param `{name}`: an image binds a texture slot, and the slots are {} in \
                     3D and {} in 2D",
                    TEXTURE_SLOTS.join(", "),
                    SPRITE_TEXTURE_SLOTS.join(", ")
                );
            }
            return Ok(Param::Texture(text.to_string()));
        }
        return hex_rgba(text)
            .map(Param::Vec4)
            .ok_or_else(|| anyhow!("param `{name}`: `{text}` is not #rrggbb or #rrggbbaa"));
    }
    if let Some(number) = balaur_core::components::as_f64(value) {
        return Ok(Param::Float(number as f32));
    }
    let array = value
        .as_array()
        .ok_or_else(|| anyhow!("param `{name}`: expected a number, an array or a colour string"))?;
    let numbers: Option<Vec<f32>> = array
        .iter()
        .map(|v| balaur_core::components::as_f64(v).map(|n| n as f32))
        .collect();
    let numbers =
        numbers.ok_or_else(|| anyhow!("param `{name}`: every element must be a number"))?;
    match numbers[..] {
        [x, y] => Ok(Param::Vec2([x, y])),
        [x, y, z] => Ok(Param::Vec3([x, y, z])),
        [x, y, z, w] => Ok(Param::Vec4([x, y, z, w])),
        _ => bail!(
            "param `{name}`: an array is two, three or four numbers, not {}",
            numbers.len()
        ),
    }
}

/// Parse a `material` definition table. One with no `shader` is drawn by
/// kiss3d's own material, and its `[params]` are that material's.
pub fn parse(value: &toml::Value) -> Result<Material3d> {
    let shader = value
        .get(k::SHADER)
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .to_string();
    if shader.is_empty() {
        if value.get(FEATURES).is_some() {
            bail!("a material with no `shader` has no `@if` flags to set in `features`");
        }
        let mut params = Vec::new();
        let builtin = parse_builtin(value, &mut params)?;
        return Ok(Material3d {
            shader,
            features: Vec::new(),
            params,
            surface: parse_surface(value)?,
            builtin: Some(builtin),
        });
    }
    if value.get(k::VIEW).is_some() {
        bail!("`view` draws kiss3d's own debug material, so a material naming a `shader` has none");
    }
    let mut features = Vec::new();
    if let Some(table) = value.get(FEATURES).and_then(toml::Value::as_table) {
        for (name, on) in table {
            let on = on
                .as_bool()
                .ok_or_else(|| anyhow!("feature `{name}` is on or off, not `{on}`"))?;
            features.push((name.clone(), on));
        }
    }
    let mut params = Vec::new();
    if let Some(table) = value.get("params").and_then(toml::Value::as_table) {
        for (name, value) in table {
            let param = match parse_param(name, value)? {
                // A hex colour is an authored colour, decoded on its way to
                // the film as every other is; a list of numbers is numbers.
                Param::Vec4(rgba) if value.is_str() => Param::Vec4(crate::film::rgba(rgba)),
                param => param,
            };
            params.push((name.clone(), param));
        }
    }
    Ok(Material3d {
        shader,
        features,
        params,
        surface: parse_surface(value)?,
        builtin: None,
    })
}

/// The `[surface]` a material reference declares, or the default for a node
/// whose material does not load. A node that names none blends, as kiss3d's
/// own material does: a colour or tint below full alpha is see-through.
///
/// Read every frame rather than cached on the node: the asset itself is
/// cached, and a material a reload changed must reach the node it is on.
#[must_use]
pub fn surface_of(eng: &Engine, reference: &str) -> Surface {
    if reference.is_empty() {
        return Surface {
            alpha: AlphaMode::Blend,
            ..Surface::default()
        };
    }
    balaur_core::assets::load_typed::<Material3d>(eng, reference)
        .map_or_else(|_| Surface::default(), |material| material.surface)
}

/// The `[surface]` a 2D node draws with: its material's, or, naming none,
/// the default, whose blend follows how the texture was uploaded.
#[must_use]
pub fn flat_surface_of(eng: &Engine, reference: &str) -> Surface {
    if reference.is_empty() {
        return Surface::default();
    }
    balaur_core::assets::load_typed::<Material3d>(eng, reference)
        .map_or_else(|_| Surface::default(), |material| material.surface)
}

/// Point `entity` at the `material` asset it draws with; empty is the
/// built-in material.
///
/// A change bumps `version`, which rebuilds the backend's node: a material
/// owns its pipeline, so it cannot be swapped onto a node already built
/// against a different one.
pub(crate) fn set_material_2d(eng: &Engine, entity: Entity, reference: &str) -> Result<()> {
    let world = eng.world();
    let mut renderable = world
        .get::<&mut crate::Renderable2d>(entity)
        .map_err(|_| anyhow!("node has no 2D shape yet"))?;
    if renderable.material != reference {
        renderable.material = reference.to_string();
        renderable.version += 1;
    }
    Ok(())
}

/// Point `entity` at the `material` asset its 3D shape draws with.
///
/// The 3D counterpart of [`set_material_2d`]; a change rebuilds the node for
/// the same reason.
pub(crate) fn set_material_3d(eng: &Engine, entity: Entity, reference: &str) -> Result<()> {
    let world = eng.world();
    let mut renderable = world
        .get::<&mut crate::Renderable3d>(entity)
        .map_err(|_| anyhow!("node has no 3D shape yet"))?;
    if renderable.material != reference {
        renderable.material = reference.to_string();
        renderable.version += 1;
    }
    Ok(())
}

/// The component that names a material for a node and its subtree.
pub const MATERIAL_COMPONENT: &str = "material";

/// Marks a node the `material` component was put on. The reference itself is
/// `Appearance::material`, where the tree composes it.
pub(crate) struct NodeMaterial;

/// The `material` component: any node, shape or none, naming the material it
/// and every descendant draw with. A renderable's own `material` wins over it
/// for that renderable alone.
pub(crate) fn register_material_component(reg: &mut Registry<'_>) {
    use balaur_core::components::ComponentDef;
    use balaur_core::scene::{Appearance, MaterialId};
    reg.register_component(
        MATERIAL_COMPONENT,
        ComponentDef {
            doc: "`source` is the `material` asset this node and everything under it draw with. A renderable's own `material` property overrides it for that node alone.",
            tags: &[balaur_core::components::tag::RENDER],
            ..ComponentDef::by_hand(
                ComponentDef::parse_schema(
                MATERIAL_COMPONENT,
                &ComponentDef::schema(&[(
                    crate::vocabulary::keys::SOURCE,
                    &format!(
                        r#"{{ type = "asset", asset = "{MATERIAL_ASSET_TYPE}", default = "", description = "The material asset; empty takes the parent's" }}"#
                    ),
                )]),
            ),
                Box::new(|eng, entity, params| {
                let reference = params
                    .get(crate::vocabulary::keys::SOURCE)
                    .and_then(toml::Value::as_str)
                    .unwrap_or_default();
                eng.world()
                    .get::<&mut Appearance>(entity)
                    .map_err(|_| anyhow!("node is dead"))?
                    .material = MaterialId::intern(reference);
                balaur_core::scene::appearance_written(eng, entity);
                eng
                    .insert_one(entity, NodeMaterial)
                    .map_err(|_| anyhow!("node is dead"))
            }),
                Box::new(|eng, entity| {
                let _ = eng.remove_one::<NodeMaterial>(entity);
                if let Ok(mut appearance) = eng.world().get::<&mut Appearance>(entity) {
                    appearance.material = MaterialId::NONE;
                }
                balaur_core::scene::appearance_written(eng, entity);
                Ok(())
            }),
                // Present when put on, or when a script named a material for the
// node: either way the node carries one.
Box::new(|eng, entity| {
                let world = eng.world();
                let material = world.get::<&Appearance>(entity).ok()?.material;
                if material.is_none() && world.get::<&NodeMaterial>(entity).is_err() {
                    return None;
                }
                let mut map = toml::map::Map::new();
                map.insert(
                    crate::vocabulary::keys::SOURCE.into(),
                    toml::Value::String(material.reference().to_string()),
                );
                Some(toml::Value::Table(map))
            }),
            )
        },
    );
}

/// The `material` asset type: files live in `materials/`.
pub(crate) fn register_material_asset(reg: &mut Registry<'_>) {
    reg.register_asset_type(
        MATERIAL_ASSET_TYPE,
        "materials",
        MATERIAL_ASSET_DOC,
        |value| Ok(std::rc::Rc::new(parse(value)?) as std::rc::Rc<dyn std::any::Any>),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shaders;

    fn table(text: &str) -> toml::Value {
        toml::from_str(text).unwrap()
    }

    fn params_of(shader: &str) -> Vec<Field> {
        let linked = shaders::link(&[("package::m", shader)], "package::m", &[]).unwrap();
        fields(&linked.syntax).unwrap()
    }

    #[test]
    fn a_material_names_its_shader() {
        let m = parse(&table("shader = \"shaders/water.wesl\"")).unwrap();
        assert_eq!(m.shader, "shaders/water.wesl");
        assert!(m.params.is_empty());
    }

    #[test]
    fn a_material_without_a_shader_takes_the_built_in_values() {
        let m = parse(&table(
            "view = \"uvs\"\n[params]\nmetallic = 1.0\nclearcoat = 0.8\nemission_color = \"#ff0000\"\nparallax_method = \"relief\"\nnormal = \"art/n.png\"",
        ))
        .unwrap();
        let builtin = m.builtin.clone().expect("a shader-less material");
        assert!((builtin.metallic - 1.0).abs() < 1e-6);
        assert!((builtin.clearcoat - 0.8).abs() < 1e-6);
        let [r, g, _, _] = builtin.emission_color;
        assert!((r - 1.0).abs() < 1e-6 && g.abs() < 1e-6);
        assert_eq!(builtin.parallax_method, Parallax::Relief);
        assert_eq!(builtin.view, Some(View::Uvs));
        assert_eq!(m.textures()[1], Some("art/n.png"));
    }

    #[test]
    fn a_shader_less_material_refuses_a_param_it_does_not_take() {
        let err = parse(&table("params = { speed = 1.0 }")).unwrap_err();
        assert!(format!("{err}").contains("speed"), "{err}");
        assert!(parse(&table("features = { lit = true }")).is_err());
    }

    #[test]
    fn a_surface_reads_its_mirror_trace_and_reflection_keys() {
        let m = parse(&table(
            "[surface]\nalpha = \"premultiplied\"\ntrace_surface = \"glass\"\nssr = false\nmirror_resolution_scale = 0.5\nmirror_render_layers = [\"2\"]",
        ))
        .unwrap();
        assert_eq!(m.surface.alpha, AlphaMode::Premultiplied);
        assert_eq!(m.surface.trace_surface, TraceSurface::Glass);
        assert!(!m.surface.ssr.on);
        assert!((m.surface.mirror_resolution_scale - 0.5).abs() < 1e-6);
        assert_eq!(m.surface.mirror_render_layers, Some(2));
    }

    #[test]
    fn params_take_numbers_arrays_and_colours() {
        let m = parse(&table(
            r##"
            shader = "s.wesl"
            [params]
            speed = 0.5
            offset = [1.0, 2.0]
            tint = "#ff8000"
            "##,
        ))
        .unwrap();
        let by_name = |n: &str| m.params.iter().find(|(k, _)| k == n).unwrap().1.clone();
        assert_eq!(by_name("speed"), Param::Float(0.5));
        assert_eq!(by_name("offset"), Param::Vec2([1.0, 2.0]));
        assert_eq!(
            by_name("tint"),
            Param::Vec4(crate::film::rgba([1.0, 128.0 / 255.0, 0.0, 1.0])),
            "a hex colour reaches the shader as light, as every authored colour does"
        );
    }

    #[test]
    fn a_colour_that_is_not_hex_names_the_param() {
        let err = parse(&table("shader = \"s.wesl\"\nparams = { tint = \"blue\" }")).unwrap_err();
        assert!(format!("{err}").contains("tint"), "{err}");
    }

    #[test]
    fn features_are_read_in_the_order_written() {
        let m = parse(&table(
            "shader = \"s.wesl\"\nfeatures = { lit = true, fog = false }",
        ))
        .unwrap();
        assert_eq!(
            m.features,
            vec![("fog".to_string(), false), ("lit".to_string(), true)]
        );
    }

    const WITH_PARAMS: &str = r"
struct Params { speed: f32, tint: vec4<f32> }
@group(3) @binding(0) var<uniform> params: Params;
@fragment fn fs_main() -> @location(0) vec4<f32> {
    return params.tint * params.speed;
}
";

    #[test]
    fn fields_come_off_the_shaders_own_struct() {
        assert_eq!(
            params_of(WITH_PARAMS),
            vec![
                Field {
                    name: "speed".into(),
                    ty: FieldType::F32,
                    offset: 0
                },
                Field {
                    name: "tint".into(),
                    ty: FieldType::Vec4,
                    offset: 16
                },
            ]
        );
    }

    #[test]
    fn a_shader_with_no_params_has_no_fields() {
        let shader = "@fragment fn fs_main() -> @location(0) vec4<f32> {
            return vec4<f32>(1.0);
        }";
        assert!(params_of(shader).is_empty());
    }

    #[test]
    fn a_vec3_pads_the_field_after_it_to_sixteen() {
        let shader = r"
struct Params { a: vec3<f32>, b: f32, c: vec2<f32> }
@group(3) @binding(0) var<uniform> params: Params;
@fragment fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(params.a, params.b) + vec4<f32>(params.c, 0.0, 0.0);
}
";
        let offsets: Vec<usize> = params_of(shader).iter().map(|f| f.offset).collect();
        assert_eq!(offsets, vec![0, 12, 16]);
    }

    #[test]
    fn packing_writes_each_value_at_its_own_offset() {
        let fields = params_of(WITH_PARAMS);
        let params = vec![
            ("speed".to_string(), Param::Float(2.0)),
            ("tint".to_string(), Param::Vec4([0.25, 0.5, 0.75, 1.0])),
        ];
        let bytes = pack(&fields, &params).unwrap();
        assert_eq!(bytes.len(), 32);
        // Bits, not values: what is asserted is a byte-exact round-trip.
        let at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
        assert_eq!(at(0), 2.0f32.to_bits());
        assert_eq!(
            (at(16), at(20), at(24), at(28)),
            (
                0.25f32.to_bits(),
                0.5f32.to_bits(),
                0.75f32.to_bits(),
                1.0f32.to_bits()
            )
        );
    }

    #[test]
    fn a_field_no_param_names_keeps_its_zero() {
        let fields = params_of(WITH_PARAMS);
        let bytes = pack(&fields, &[("speed".to_string(), Param::Float(3.0))]).unwrap();
        assert_eq!(
            u32::from_le_bytes(bytes[16..20].try_into().unwrap()),
            0.0f32.to_bits()
        );
    }

    #[test]
    fn a_param_of_the_wrong_type_names_both_sides() {
        let fields = params_of(WITH_PARAMS);
        let err = pack(&fields, &[("tint".to_string(), Param::Float(1.0))]).unwrap_err();
        let text = format!("{err}");
        assert!(
            text.contains("tint") && text.contains("vec4<f32>"),
            "{text}"
        );
    }

    const WITH_VARIANT: &str = r"
struct Params { speed: f32, tint: vec4<f32> }
@group(3) @binding(0) var<uniform> params: Params;
@if(lit) fn boost() -> f32 { return 2.0; }
@if(!lit) fn boost() -> f32 { return 1.0; }
@fragment fn fs_main() -> @location(0) vec4<f32> {
    return params.tint * params.speed * boost();
}
";

    #[test]
    fn compiling_links_the_shader_and_packs_the_values() {
        let material = parse(&table(
            "shader = \"s.wesl\"\nparams = { speed = 2.0, tint = [0.25, 0.5, 0.75, 1.0] }",
        ))
        .unwrap();
        let compiled = compile(&material, WITH_PARAMS, &[], false).unwrap();
        assert!(compiled.wgsl.contains("fn fs_main"), "{}", compiled.wgsl);
        assert_eq!(compiled.params.len(), 32);
        let at = |o: usize| f32::from_le_bytes(compiled.params[o..o + 4].try_into().unwrap());
        assert_eq!((at(0), at(16), at(28)), (2.0, 0.25, 1.0));
    }

    #[test]
    fn the_screen_feature_binds_the_last_frame_and_nothing_else_does() {
        const READS: &str = r"
import package::sprite::{VertexInput, VertexOutput, vertex, screen_uv, sample_screen};
@vertex fn vs_main(in: VertexInput) -> VertexOutput { return vertex(in); }
@fragment fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return sample_screen(screen_uv(in.clip_position));
}
";
        let on = parse(&table("shader = \"s.wesl\"\nfeatures = { screen = true }")).unwrap();
        assert!(on.reads_screen());
        let wgsl = compile(&on, READS, &[], false).unwrap().wgsl;
        assert!(wgsl.contains("screen_texture"), "{wgsl}");
        let off = parse(&table("shader = \"s.wesl\"")).unwrap();
        assert!(!off.reads_screen());
        assert!(
            compile(&off, READS, &[], false).is_err(),
            "without the feature there is nothing to sample"
        );
    }

    #[test]
    fn a_feature_picks_which_variant_is_linked() {
        let on = parse(&table("shader = \"s.wesl\"\nfeatures = { lit = true }")).unwrap();
        let off = parse(&table("shader = \"s.wesl\"\nfeatures = { lit = false }")).unwrap();
        assert!(
            compile(&on, WITH_VARIANT, &[], false)
                .unwrap()
                .wgsl
                .contains("return 2f")
        );
        assert!(
            compile(&off, WITH_VARIANT, &[], false)
                .unwrap()
                .wgsl
                .contains("return 1f")
        );
    }

    #[test]
    fn a_shader_that_does_not_link_names_the_file_the_material_pointed_at() {
        let material = parse(&table("shader = \"shaders/broken.wesl\"")).unwrap();
        let err = compile(&material, "fn broken(", &[], false).err().unwrap();
        assert!(
            format!("{err:#}").contains("shaders/broken.wesl"),
            "{err:#}"
        );
    }

    /// What a project writes: the contract module carries everything but the
    /// two entry points and the material's own values.
    const PROJECT_SHADER: &str = r"
import package::sprite::{VertexInput, VertexOutput, vertex, sample_albedo, tint, time};

struct Params { speed: f32, glow: vec4<f32> }
@group(3) @binding(0) var<uniform> params: Params;

@vertex fn vs_main(in: VertexInput) -> VertexOutput {
    return vertex(in);
}

@fragment fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let pulse = 0.5 + 0.5 * sin(time() * params.speed);
    return sample_albedo(in.uv) * tint(in) + params.glow * pulse;
}
";

    #[test]
    fn a_link_error_points_at_the_file_and_line_the_author_wrote() {
        let material = parse(&table("shader = \"shaders/water.wesl\"")).unwrap();
        // The `;` is missing on line 5, so that is where WESL should point.
        let broken = r"
import package::sprite::{VertexInput, VertexOutput, vertex};

@vertex fn vs_main(in: VertexInput) -> VertexOutput {
    return vertex(in)
}
";
        let err = format!(
            "{:#}",
            compile(&material, broken, &[], false).err().unwrap()
        );
        assert!(err.contains("shaders/water.wesl:6"), "{err}");
        assert!(!err.contains("package::material"), "{err}");
    }

    #[test]
    fn a_project_shader_links_against_the_sprite_contract() {
        let material = parse(&table(
            "shader = \"shaders/water.wesl\"\nparams = { speed = 3.0, glow = \"#204080\" }",
        ))
        .unwrap();
        let compiled = compile(&material, PROJECT_SHADER, &[], false).unwrap();
        assert!(compiled.wgsl.contains("fn vs_main"), "{}", compiled.wgsl);
        assert!(compiled.wgsl.contains("fn fs_main"), "{}", compiled.wgsl);
        // The contract's helpers were pulled in, not left as imports.
        assert!(!compiled.wgsl.contains("import "), "{}", compiled.wgsl);
        assert!(compiled.wgsl.contains("textureSample"), "{}", compiled.wgsl);
        assert_eq!(
            compiled.fields,
            vec![
                Field {
                    name: "speed".into(),
                    ty: FieldType::F32,
                    offset: 0
                },
                Field {
                    name: "glow".into(),
                    ty: FieldType::Vec4,
                    offset: 16
                },
            ]
        );
        assert_eq!(compiled.params.len(), 32);
    }

    /// The 3D counterpart: lights and fog come from the contract too.
    const PROJECT_SHADER_3D: &str = r"
import package::mesh::{VertexInput, VertexOutput, vertex, shade, diffuse, sample_albedo, tint, apply_fog, time};

struct Params { pulse: f32 }
@group(3) @binding(0) var<uniform> params: Params;

@vertex fn vs_main(in: VertexInput) -> VertexOutput {
    return vertex(in);
}

@fragment fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let base = shade(in);
    return base * (1.0 + params.pulse * sin(time()));
}
";

    #[test]
    fn a_project_shader_links_against_the_mesh_contract() {
        let material = parse(&table(
            "shader = \"shaders/rock.wesl\"\nparams = { pulse = 0.2 }",
        ))
        .unwrap();
        let compiled = compile(&material, PROJECT_SHADER_3D, &[], false).unwrap();
        assert!(compiled.wgsl.contains("fn vs_main"), "{}", compiled.wgsl);
        assert!(!compiled.wgsl.contains("import "), "{}", compiled.wgsl);
        // The lighting loop came in with `shade`.
        assert!(compiled.wgsl.contains("ambient_count"), "{}", compiled.wgsl);
        assert_eq!(compiled.params.len(), 16);
    }

    #[test]
    fn a_zero_attenuation_distance_takes_nothing_out_of_built_in_glass() {
        let clear = Surface::default();
        assert!(clear.absorbing_distance().is_infinite());
        let tinted = Surface {
            attenuation_distance: 2.0,
            ..Surface::default()
        };
        assert!((tinted.absorbing_distance() - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn a_3d_material_gains_an_entry_point_for_the_transparency_pass() {
        let material = parse(&table(
            "shader = \"shaders/rock.wesl\"\nparams = { pulse = 0.2 }",
        ))
        .unwrap();
        let wgsl = transparent_variant(&material, PROJECT_SHADER_3D, &[], false)
            .expect("a fs_main over VertexOutput wraps");
        assert!(wgsl.contains("fn fs_main"), "{wgsl}");
        assert!(wgsl.contains("fn fs_oit"), "{wgsl}");
        assert_eq!(wgsl.matches("@fragment").count(), 2, "{wgsl}");
        // The body is called, not copied, by both entry points.
        assert!(wgsl.contains("fn balaur_fragment"), "{wgsl}");
    }

    #[test]
    fn a_fragment_that_returns_a_struct_keeps_to_the_colour_pass() {
        let source = r"
import package::mesh::{VertexInput, VertexOutput, vertex, shade};

struct Out { @location(0) color: vec4<f32> }

@vertex fn vs_main(in: VertexInput) -> VertexOutput {
    return vertex(in);
}

@fragment fn fs_main(in: VertexOutput) -> Out {
    var out: Out;
    out.color = shade(in);
    return out;
}
";
        let material = parse(&table("shader = \"shaders/rock.wesl\"")).unwrap();
        assert!(
            compile(&material, source, &[], false).is_ok(),
            "the shader itself links"
        );
        assert!(transparent_variant(&material, source, &[], false).is_none());
    }

    // The physically based module links against the mesh contract, with the
    // texture slots and the BRDF it adds. A shader that imports it and calls
    // `shade` is a whole material.
    #[test]
    fn the_pbr_module_links_over_the_mesh_contract() {
        let shader = r"
import package::mesh::{VertexInput, VertexOutput, vertex};
import package::pbr::{shade, default_surface, shade_pbr};

@vertex fn vs_main(in: VertexInput) -> VertexOutput { return vertex(in); }

@fragment fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    var s = default_surface(in);
    s.metallic = 1.0;
    s.roughness = 0.25;
    return shade_pbr(in, s);
}
";
        let material = Material3d {
            shader: "shaders/metal.wesl".into(),
            ..Default::default()
        };
        compile(&material, shader, &[], false).expect("package::pbr links");
    }

    // A `[params]` string that names an image binds a texture slot; one that
    // names a slot with anything else is refused rather than read as a colour.
    #[test]
    fn an_image_param_binds_the_slot_it_is_named_for() {
        let value: toml::Value = toml::from_str(
            r##"
shader = "shaders/x.wesl"
[params]
albedo = "art/hero.png"
normal = "art/hero_n.png"
tint = "#ff8800"
"##,
        )
        .unwrap();
        let material = parse(&value).unwrap();
        assert_eq!(
            material.textures()[0],
            Some("art/hero.png"),
            "albedo is slot zero"
        );
        assert_eq!(material.textures()[1], Some("art/hero_n.png"));
        assert_eq!(material.textures()[2], None, "an unset slot stays unset");

        let bad: toml::Value =
            toml::from_str("shader = \"x.wesl\"\n[params]\nspeed = \"art/hero.png\"").unwrap();
        let err = parse(&bad).unwrap_err().to_string();
        assert!(err.contains("texture slot"), "{err}");
    }

    #[test]
    fn a_plugin_module_is_importable_by_a_project_shader() {
        let plugin = (
            "package::water".to_string(),
            "fn ripple(x: f32) -> f32 { return sin(x * 6.28318); }".to_string(),
        );
        let shader = r"
import package::water::ripple;
import package::sprite::{VertexInput, VertexOutput, vertex, sample_albedo};

@vertex fn vs_main(in: VertexInput) -> VertexOutput {
    return vertex(in);
}

@fragment fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return sample_albedo(in.uv) * ripple(in.uv.x);
}
";
        let material = parse(&table("shader = \"shaders/w.wesl\"")).unwrap();
        let compiled = compile(&material, shader, std::slice::from_ref(&plugin), false).unwrap();
        assert!(compiled.wgsl.contains("6.28318"), "{}", compiled.wgsl);
    }

    #[test]
    fn importing_a_module_nobody_registered_says_which() {
        let material = parse(&table("shader = \"shaders/w.wesl\"")).unwrap();
        let shader = "import package::water::ripple;
@fragment fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(ripple(1.0));
}";
        let err = compile(&material, shader, &[], false).err().unwrap();
        assert!(format!("{err:#}").contains("water"), "{err:#}");
    }

    #[test]
    fn a_param_the_shader_does_not_read_is_dropped_not_fatal() {
        let fields = params_of(WITH_PARAMS);
        let bytes = pack(&fields, &[("nonesuch".to_string(), Param::Float(1.0))]).unwrap();
        assert_eq!(bytes.len(), 32);
    }
}
