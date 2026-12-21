//! GPU skinning for 2D polygons, as a kiss3d material.
//!
//! Each vertex carries up to four joint indices and weights; the vertex
//! shader blends the joint matrices the frame uploaded and the ordinary
//! model, view and projection follow. A vertex whose weights sum to zero is
//! left where it was authored, so an unskinned polygon draws through the
//! same pipeline with an empty palette. The node's scale, a multimesh
//! instance's deformation and the node's pose apply in that order, as
//! kiss3d's own 2D material applies them, so a flipped, scaled or instanced
//! node draws its polygon the way it draws every other shape.
//!
//! Written here against kiss3d's `Material2d` rather than taken from its
//! `SkinnedMesh2d`, which computes its own palette from a bone chain it
//! owns and has no scale in its model transform; Balaur computes the palette
//! from the scene tree and hands the matrices over.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glamx::{Mat3, Pose2, Vec2};
use kiss3d::camera::Camera2d;
use kiss3d::context::Context;
use kiss3d::resource::{GpuData, GpuMesh2d, Material2d, RenderContext2d, TextureManager};
use kiss3d::scene::{InstancesBuffer2d, Object2d, ObjectData2d, SceneNode2d};
use kiss3d::wgpu;

use crate::PolygonMesh;
use crate::pipeline::Pipelines2d;
use crate::shaders;

/// The skinning shader, linked from WESL to WGSL.
///
/// The engine's own shaders are checked by `shaders`' tests, so a failure
/// here is a bug in this build, not in anything a project wrote.
fn linked_shader() -> String {
    shaders::skinned_2d().expect("the engine's own shader must link")
}

use crate::shaders::MAX_JOINTS;

/// The joint palette a skinned polygon reads each frame. Shared between the
/// backend slot, which writes it, and the material, which uploads it.
#[derive(Clone)]
pub(crate) struct SkinHandle(Rc<RefCell<Vec<Mat3>>>);

impl SkinHandle {
    pub(crate) fn set(&self, palette: Vec<Mat3>) {
        *self.0.borrow_mut() = palette;
    }
}

/// A polygon's deformed vertex positions for the coming frame, or `None`
/// when nothing has moved them since the last upload.
///
/// The joint palette rides the object uniform, which is rewritten every
/// frame anyway; vertex positions are a whole buffer, so they are uploaded
/// only on the frames a `polygon/deform` track actually changed them. A
/// polygon with no deform track never sets this and never pays for it.
#[derive(Clone)]
pub(crate) struct DeformHandle(Rc<RefCell<Deformed>>);

/// A polygon's vertex positions and whether they are still to be uploaded.
///
/// The buffer is kept between frames rather than handed over each time: a
/// deform track rewrites it on every frame, and it is as long as the mesh.
#[derive(Default)]
pub(crate) struct Deformed {
    positions: Vec<[f32; 2]>,
    pending: bool,
}

impl DeformHandle {
    /// This frame's positions, one call of `at` per vertex.
    pub(crate) fn fill(&self, count: usize, mut at: impl FnMut(usize) -> [f32; 2]) {
        let mut held = self.0.borrow_mut();
        held.positions.clear();
        held.positions.extend((0..count).map(&mut at));
        held.pending = true;
    }
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct FrameUniforms {
    view: [[f32; 4]; 3],
    proj: [[f32; 4]; 3],
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct ObjectUniforms {
    model: [[f32; 4]; 3],
    color: [f32; 4],
    /// The node's scale, applied before an instance deforms the polygon.
    scale: [f32; 4],
    /// The overlay and how it blends, as [`crate::laid_over::uniform`] packs them.
    overlay: [[f32; 4]; 2],
    joints: [[f32; 4]; MAX_JOINTS * 3],
}

fn padded(m: &Mat3) -> [[f32; 4]; 3] {
    let c = m.to_cols_array_2d();
    [
        [c[0][0], c[0][1], c[0][2], 0.0],
        [c[1][0], c[1][1], c[1][2], 0.0],
        [c[2][0], c[2][1], c[2][2], 0.0],
    ]
}

/// A polygon's kiss3d node, drawn through the skinning material. The
/// handle comes back only for a mesh with a skin; a rigid polygon has
/// nothing to write per frame.
pub(crate) fn build(
    scene: &mut SceneNode2d,
    polygon: &PolygonMesh,
) -> (SceneNode2d, Option<SkinHandle>, DeformHandle) {
    let ctxt = Context::get();
    let count = polygon.positions.len();
    let positions: Vec<[f32; 2]> = polygon.positions.iter().map(Vec2::to_array).collect();
    let uvs: Vec<[f32; 2]> = polygon
        .uvs
        .iter()
        .map(Vec2::to_array)
        .chain(std::iter::repeat([0.0, 0.0]))
        .take(count)
        .collect();
    let (joints, weights): (Vec<[u32; 4]>, Vec<[f32; 4]>) = match &polygon.skin {
        Some(skin) => (skin.joints.clone(), skin.weights.clone()),
        None => (vec![[0; 4]; count], vec![[0.0; 4]; count]),
    };
    let indices: Vec<u32> = polygon
        .indices
        .iter()
        .flat_map(|t| t.iter().copied())
        .collect();
    let buffer = |label: &str, bytes: &[u8], usage: wgpu::BufferUsages| {
        ctxt.create_buffer_init(Some(label), bytes, usage)
    };
    let object_uniform = ctxt.create_buffer(&wgpu::BufferDescriptor {
        label: Some("polygon_object_uniform"),
        size: std::mem::size_of::<ObjectUniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let palette = Rc::new(RefCell::new(Vec::new()));
    let deform = Rc::new(RefCell::new(Deformed::default()));
    let material = SkinnedMaterial::new(
        Buffers {
            positions: buffer(
                "polygon_positions",
                bytemuck::cast_slice(&positions),
                // Writable, because a `polygon/deform` track rewrites it in
                // place rather than rebuilding the whole node each frame.
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            ),
            uvs: buffer(
                "polygon_uvs",
                bytemuck::cast_slice(&uvs),
                wgpu::BufferUsages::VERTEX,
            ),
            joints: buffer(
                "polygon_joints",
                bytemuck::cast_slice(&joints),
                wgpu::BufferUsages::VERTEX,
            ),
            weights: buffer(
                "polygon_weights",
                bytemuck::cast_slice(&weights),
                wgpu::BufferUsages::VERTEX,
            ),
            indices: buffer(
                "polygon_indices",
                bytemuck::cast_slice(&indices),
                wgpu::BufferUsages::INDEX,
            ),
            index_count: indices.len() as u32,
            object_uniform,
        },
        Rc::clone(&palette),
        Rc::clone(&deform),
    );
    let material: Rc<RefCell<Box<dyn Material2d + 'static>>> =
        Rc::new(RefCell::new(Box::new(material)));
    // The skinning material draws its own buffers; a shader material a node
    // names in its place draws the object's mesh, so that is the polygon too.
    let shape = Rc::new(RefCell::new(GpuMesh2d::new(
        polygon.positions.clone(),
        polygon.indices.clone(),
        Some(
            polygon
                .uvs
                .iter()
                .copied()
                .chain(std::iter::repeat(Vec2::ZERO))
                .take(count)
                .collect(),
        ),
        false,
    )));
    let texture = TextureManager::get_global_manager(|tm| tm.get_default());
    let object = Object2d::new(shape, 1.0, 1.0, 1.0, texture, material);
    let node = SceneNode2d::new(Vec2::ONE, Pose2::IDENTITY, Some(object));
    scene.add_child(node.clone());
    let handle = polygon.skin.is_some().then_some(SkinHandle(palette));
    (node, handle, DeformHandle(deform))
}

struct Buffers {
    positions: wgpu::Buffer,
    uvs: wgpu::Buffer,
    joints: wgpu::Buffer,
    weights: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    object_uniform: wgpu::Buffer,
}

struct SkinnedGpuData {
    object_bind_group: Option<wgpu::BindGroup>,
    texture_bind_group: Option<wgpu::BindGroup>,
    texture_ptr: usize,
}

impl GpuData for SkinnedGpuData {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// What every polygon draws through, one for them all: a phone takes a tenth
/// of a second to compile a pipeline, and a rig has a polygon for each part.
struct Shared {
    pipeline: Pipelines2d,
    frame_layout: wgpu::BindGroupLayout,
    object_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
}

impl Shared {
    /// Made with the first polygon and kept as long as the GPU context: the next
    /// scene with a polygon compiles nothing.
    fn get() -> Rc<Self> {
        Context::shared(Self::new)
    }

    fn new() -> Self {
        let ctxt = Context::get();
        let (frame_layout, object_layout, texture_layout) = bind_group_layouts(&ctxt);
        let pipeline_layout = ctxt.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("polygon_pipeline_layout"),
            bind_group_layouts: &[
                Some(&frame_layout),
                Some(&object_layout),
                Some(&texture_layout),
            ],
            immediate_size: 0,
        });
        let shader = ctxt.create_shader_module(Some("polygon_shader"), &linked_shader());
        Self {
            pipeline: build_pipeline(pipeline_layout, shader),
            frame_layout,
            object_layout,
            texture_layout,
        }
    }
}

struct SkinnedMaterial {
    shared: Rc<Shared>,
    frame_bind_group: wgpu::BindGroup,
    frame_uniform: wgpu::Buffer,
    buffers: Buffers,
    palette: Rc<RefCell<Vec<Mat3>>>,
    deform: Rc<RefCell<Deformed>>,
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn vertex_layout(
    stride: usize,
    location: u32,
    format: wgpu::VertexFormat,
) -> wgpu::VertexBufferLayout<'static> {
    // Leaked once per pipeline build: wgpu wants the attribute slice to
    // outlive the descriptor, and a few static layouts is what it costs.
    let attributes: &'static [wgpu::VertexAttribute] =
        Box::leak(Box::new([wgpu::VertexAttribute {
            offset: 0,
            shader_location: location,
            format,
        }]));
    wgpu::VertexBufferLayout {
        array_stride: stride as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes,
    }
}

/// One of kiss3d's per-instance buffers: an offset, a tint, or the two
/// columns of a deformation, as `object2d.wgsl` reads them.
fn instance_layout(
    stride: usize,
    attributes: &'static [wgpu::VertexAttribute],
) -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: stride as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes,
    }
}

const INSTANCE_OFFSET: [wgpu::VertexAttribute; 1] = [wgpu::VertexAttribute {
    offset: 0,
    shader_location: 4,
    format: wgpu::VertexFormat::Float32x2,
}];
const INSTANCE_COLOR: [wgpu::VertexAttribute; 1] = [wgpu::VertexAttribute {
    offset: 0,
    shader_location: 5,
    format: wgpu::VertexFormat::Float32x4,
}];
/// Each copy's texture rectangle, `[min_x, min_y, max_x, max_y]`, as kiss3d's
/// own 2D shader reads it.
const INSTANCE_UV: [wgpu::VertexAttribute; 1] = [wgpu::VertexAttribute {
    offset: 0,
    shader_location: 8,
    format: wgpu::VertexFormat::Float32x4,
}];
const INSTANCE_DEFORM: [wgpu::VertexAttribute; 2] = [
    wgpu::VertexAttribute {
        offset: 0,
        shader_location: 6,
        format: wgpu::VertexFormat::Float32x2,
    },
    wgpu::VertexAttribute {
        offset: 8,
        shader_location: 7,
        format: wgpu::VertexFormat::Float32x2,
    },
];

/// The three bind group layouts: per frame, per object, the texture.
fn bind_group_layouts(
    ctxt: &Context,
) -> (
    wgpu::BindGroupLayout,
    wgpu::BindGroupLayout,
    wgpu::BindGroupLayout,
) {
    let frame = ctxt.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("polygon_frame_layout"),
        entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX)],
    });
    let object = ctxt.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("polygon_object_layout"),
        entries: &[uniform_entry(
            0,
            wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
        )],
    });
    let texture = crate::bind_layout::sampled_layout(ctxt, "polygon_texture_layout");
    (frame, object, texture)
}

/// The pipelines, one per blend and rebuilt per sample count.
fn build_pipeline(
    pipeline_layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
) -> Pipelines2d {
    Pipelines2d::new(move |blend, cull, sample_count| {
        let layouts = [
            Some(vertex_layout(8, 0, wgpu::VertexFormat::Float32x2)),
            Some(vertex_layout(8, 1, wgpu::VertexFormat::Float32x2)),
            Some(vertex_layout(16, 2, wgpu::VertexFormat::Uint32x4)),
            Some(vertex_layout(16, 3, wgpu::VertexFormat::Float32x4)),
            Some(instance_layout(8, &INSTANCE_OFFSET)),
            Some(instance_layout(16, &INSTANCE_COLOR)),
            Some(instance_layout(16, &INSTANCE_DEFORM)),
            Some(instance_layout(16, &INSTANCE_UV)),
        ];
        crate::pipeline::material_pipeline(
            "polygon_pipeline",
            &pipeline_layout,
            &shader,
            &layouts,
            &crate::pipeline::Raster {
                cull,
                depth: crate::pipeline::Depth::Ignored,
                blend,
            },
            sample_count,
        )
    })
}

impl SkinnedMaterial {
    fn new(
        buffers: Buffers,
        palette: Rc<RefCell<Vec<Mat3>>>,
        deform: Rc<RefCell<Deformed>>,
    ) -> Self {
        let ctxt = Context::get();
        let shared = Shared::get();
        let frame_uniform = ctxt.create_buffer(&wgpu::BufferDescriptor {
            label: Some("polygon_frame_uniform"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_bind_group = ctxt.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("polygon_frame_bind_group"),
            layout: &shared.frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_uniform.as_entire_binding(),
            }],
        });
        Self {
            shared,
            frame_bind_group,
            frame_uniform,
            buffers,
            palette,
            deform,
        }
    }

    /// Upload the deformed positions a `polygon/deform` track left for this
    /// frame, and take them: a frame that deformed nothing writes nothing.
    fn write_deform(&self) {
        let mut held = self.deform.borrow_mut();
        if !held.pending {
            return;
        }
        held.pending = false;
        Context::get().write_buffer(
            &self.buffers.positions,
            0,
            bytemuck::cast_slice(&held.positions),
        );
    }

    /// The per-object uniform: the node's pose and scale as one matrix, its
    /// tint, its overlay, and the palette, padded to the shader's array with identities.
    fn write_object(&self, transform: Pose2, scale: Vec2, data: &ObjectData2d) {
        let model = transform.to_mat3();
        let color = data.color();
        let mut joints = [[0.0f32; 4]; MAX_JOINTS * 3];
        let identity = padded(&Mat3::IDENTITY);
        for slot in 0..MAX_JOINTS {
            joints[slot * 3..slot * 3 + 3].copy_from_slice(&identity);
        }
        for (slot, joint) in self.palette.borrow().iter().take(MAX_JOINTS).enumerate() {
            joints[slot * 3..slot * 3 + 3].copy_from_slice(&padded(joint));
        }
        let uniforms = ObjectUniforms {
            model: padded(&model),
            color: [color.r, color.g, color.b, color.a],
            scale: [scale.x, scale.y, 0.0, 0.0],
            overlay: crate::laid_over::uniform(data),
            joints,
        };
        Context::get().write_buffer(
            &self.buffers.object_uniform,
            0,
            bytemuck::bytes_of(&uniforms),
        );
    }
}

impl Material2d for SkinnedMaterial {
    fn create_gpu_data(&self) -> Box<dyn GpuData> {
        Box::new(SkinnedGpuData {
            object_bind_group: None,
            texture_bind_group: None,
            texture_ptr: 0,
        })
    }

    fn prepare(
        &mut self,
        transform: Pose2,
        scale: Vec2,
        camera: &mut dyn Camera2d,
        data: &ObjectData2d,
        _mesh: &mut GpuMesh2d,
        instances: &mut InstancesBuffer2d,
        gpu_data: &mut dyn GpuData,
        _context: &RenderContext2d,
    ) {
        let ctxt = Context::get();
        // A multimesh's instances ride here, as they do on every other 2D
        // object; a polygon with none carries kiss3d's one identity instance.
        instances.positions.load_to_gpu();
        instances.colors.load_to_gpu();
        instances.deformations.load_to_gpu();
        instances.uvs.load_to_gpu();
        let (view, proj) = camera.view_transform_pair();
        let frame = FrameUniforms {
            view: padded(&view),
            proj: padded(&proj),
        };
        ctxt.write_buffer(&self.frame_uniform, 0, bytemuck::bytes_of(&frame));
        self.write_object(transform, scale, data);
        self.write_deform();
        let gpu_data = gpu_data
            .as_any_mut()
            .downcast_mut::<SkinnedGpuData>()
            .expect("the polygon material only ever meets its own gpu data");
        if gpu_data.object_bind_group.is_none() {
            gpu_data.object_bind_group = Some(ctxt.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("polygon_object_bind_group"),
                layout: &self.shared.object_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.buffers.object_uniform.as_entire_binding(),
                }],
            }));
        }
        let texture = data.texture();
        let texture_ptr = Arc::as_ptr(texture) as usize;
        if gpu_data.texture_bind_group.is_none() || gpu_data.texture_ptr != texture_ptr {
            gpu_data.texture_bind_group =
                Some(ctxt.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("polygon_texture_bind_group"),
                    layout: &self.shared.texture_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&texture.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&texture.sampler),
                        },
                    ],
                }));
            gpu_data.texture_ptr = texture_ptr;
        }
    }

    fn render(
        &mut self,
        _transform: Pose2,
        _scale: Vec2,
        _camera: &mut dyn Camera2d,
        data: &ObjectData2d,
        _mesh: &mut GpuMesh2d,
        instances: &mut InstancesBuffer2d,
        gpu_data: &mut dyn GpuData,
        render_pass: &mut wgpu::RenderPass<'_>,
        context: &RenderContext2d,
    ) {
        if !data.surface_rendering_active() {
            return;
        }
        let gpu_data = gpu_data
            .as_any_mut()
            .downcast_mut::<SkinnedGpuData>()
            .expect("the polygon material only ever meets its own gpu data");
        let (Some(object), Some(texture)) = (
            gpu_data.object_bind_group.as_ref(),
            gpu_data.texture_bind_group.as_ref(),
        ) else {
            return;
        };
        let (Some(offsets), Some(colors), Some(deforms), Some(uvs)) = (
            instances.positions.buffer(),
            instances.colors.buffer(),
            instances.deformations.buffer(),
            instances.uvs.buffer(),
        ) else {
            return;
        };
        let count = u32::try_from(instances.len()).unwrap_or(u32::MAX);
        let pipeline = self.shared.pipeline.get(
            data.blend(),
            data.backface_culling_enabled(),
            context.sample_count,
        );
        render_pass.set_pipeline(&pipeline);
        render_pass.set_bind_group(0, &self.frame_bind_group, &[]);
        render_pass.set_bind_group(1, object, &[]);
        render_pass.set_bind_group(2, texture, &[]);
        render_pass.set_vertex_buffer(0, self.buffers.positions.slice(..));
        render_pass.set_vertex_buffer(1, self.buffers.uvs.slice(..));
        render_pass.set_vertex_buffer(2, self.buffers.joints.slice(..));
        render_pass.set_vertex_buffer(3, self.buffers.weights.slice(..));
        render_pass.set_vertex_buffer(4, offsets.slice(..));
        render_pass.set_vertex_buffer(5, colors.slice(..));
        render_pass.set_vertex_buffer(6, deforms.slice(..));
        render_pass.set_vertex_buffer(7, uvs.slice(..));
        render_pass.set_index_buffer(self.buffers.indices.slice(..), wgpu::IndexFormat::Uint32);
        render_pass.draw_indexed(0..self.buffers.index_count, 0, 0..count);
    }
}

/// The scene node a polygon draws through, with the handles a rig and a
/// deform track write into it. `None` for a polygon with no triangles.
pub(crate) fn build_polygon_node(
    app: &balaur_core::App,
    scene: &mut SceneNode2d,
    renderable: &crate::Renderable2d,
) -> Option<(SceneNode2d, Option<SkinHandle>, Option<DeformHandle>)> {
    let polygon = renderable.polygon.as_ref()?;
    if polygon.positions.is_empty() || polygon.indices.is_empty() {
        return None;
    }
    let (mut node, skin, deform) = build(scene, polygon);
    crate::texture::attach_texture_2d(&app.engine, &mut node, &polygon.texture);
    Some((node, skin, Some(deform)))
}

/// This frame's vertex positions for a polygon carrying a `Deform`, or
/// nothing to upload when it carries none.
///
/// Answers whether the buffer now holds deformed vertices, so the frame a
/// deform track stops writing puts the authored positions back exactly once
/// rather than uploading them again for the rest of the session.
pub(crate) fn write_deform(
    world: &balaur_core::hecs::World,
    entity: balaur_core::hecs::Entity,
    polygon: &crate::PolygonMesh,
    handle: &DeformHandle,
    was_deformed: bool,
) -> bool {
    // A solver owns the vertices where a deform track only offsets them, so a
    // soft body outranks one; only when the two agree on the vertex count,
    // since this buffer is the polygon's.
    if let Ok(solved) = world.get::<&balaur_geometry::mesh::SolvedPolygon>(entity)
        && solved.positions.len() == polygon.positions.len()
    {
        handle.fill(solved.positions.len(), |i| solved.positions[i]);
        return true;
    }
    let deform = world.get::<&balaur_geometry::mesh::Deform>(entity).ok();
    let deforming = deform.as_ref().is_some_and(|d| !d.is_rest());
    if !deforming {
        if was_deformed {
            handle.fill(polygon.positions.len(), |i| polygon.positions[i].to_array());
        }
        return false;
    }
    let deform = deform.expect("a deforming node has the component");
    handle.fill(polygon.positions.len(), |i| {
        let p = polygon.positions[i];
        let [dx, dy] = deform.at(i);
        [p.x + dx, p.y + dy]
    });
    true
}
