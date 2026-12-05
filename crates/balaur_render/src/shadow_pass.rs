//! The kiss3d half of `drop_shadow2d`.
//!
//! Before each camera draws the 2D scene (the window's, and each one drawing
//! into a `view`), every shadow's subtree is drawn alone through that camera
//! into a target of the camera's size: the scene's other nodes are hidden for
//! the pass and shown again after it. The picture's alpha is blurred across
//! and then down, and a full-screen node the 2D order puts just before the
//! subtree's first node lays the result in the shadow's colour. A shadow
//! inside another is drawn first, so the outer one copies it as CSS's chained
//! filters do.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use balaur_core::App;
use balaur_core::hecs::{Entity, World};
use balaur_core::scene::{GlobalAppearance, Parent};
use bytemuck::{Pod, Zeroable};
use glamx::{Mat3, Pose2, Vec2, Vec3};
use kiss3d::camera::Camera2d;
use kiss3d::context::Context;
use kiss3d::event::WindowEvent;
use kiss3d::resource::{
    GpuData, GpuMesh2d, Material2d, PipelineCache, RenderContext2d, TextureManager,
    multisample_state,
};
use kiss3d::scene::{InstancesBuffer2d, Object2d, ObjectData2d, SceneNode2d};
use kiss3d::wgpu;
use kiss3d::window::{Canvas, OffscreenSurface};

use crate::drop_shadow::DropShadow2d;
use crate::shaders;
use crate::sync_2d::Placed;

/// A blur this wide or wider samples every few texels rather than each one,
/// so a pass costs the same whatever the blur.
const MOST_TAPS: f32 = 32.0;

const BLUR: &str = "drop_shadow_blur";

/// What a camera draws the 2D scene into.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Target {
    Window,
    /// A `camera2d` drawing into a `view` widget, by its node.
    View(Entity),
}

/// A camera's two matrices, held still for a shadow's pass.
struct Still {
    view: Mat3,
    proj: Mat3,
}

impl Camera2d for Still {
    fn handle_event(&mut self, _canvas: &Canvas, _event: &WindowEvent) {}
    fn update(&mut self, _canvas: &Canvas) {}
    fn view_transform_pair(&self) -> (Mat3, Mat3) {
        (self.view, self.proj)
    }
    fn unproject(&self, window_coord: Vec2, _size: Vec2) -> Vec2 {
        window_coord
    }
}

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
struct Pass {
    step: [f32; 2],
    shift: [f32; 2],
    sigma: f32,
    taps: f32,
    stride: f32,
    spare: f32,
    color: [f32; 4],
}

/// The pipelines every shadow shares, built with the first one.
struct Gpu {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    blur: wgpu::RenderPipeline,
    composite: PipelineCache,
}

const PRIMITIVE: wgpu::PrimitiveState = wgpu::PrimitiveState {
    topology: wgpu::PrimitiveTopology::TriangleList,
    strip_index_format: None,
    front_face: wgpu::FrontFace::Ccw,
    cull_mode: None,
    polygon_mode: wgpu::PolygonMode::Fill,
    unclipped_depth: false,
    conservative: false,
};

/// A full-screen draw into the film's format: the blur into a target of this
/// module's, `samples` 1, or the composite inside a camera's 2D pass, whose
/// MSAA is not ours to choose.
fn pipeline(
    (layout, shader): (&wgpu::PipelineLayout, &wgpu::ShaderModule),
    fragment: &str,
    blend: Option<wgpu::BlendState>,
    samples: u32,
) -> wgpu::RenderPipeline {
    Context::get().create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fragment),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_fullscreen"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment),
            targets: &[Some(wgpu::ColorTargetState {
                format: Context::render_format(),
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: PRIMITIVE,
        depth_stencil: None,
        multisample: multisample_state(samples),
        multiview_mask: None,
        cache: None,
    })
}

impl Gpu {
    fn new() -> Self {
        let ctxt = Context::get();
        let mut entries = crate::bind_layout::sampled_entries(0).to_vec();
        entries.push(crate::bind_layout::uniform_entry(2));
        let layout = ctxt.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("drop_shadow_layout"),
            entries: &entries,
        });
        let pipeline_layout = ctxt.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("drop_shadow_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let wgsl = shaders::drop_shadow_2d().expect("the engine's own shader must link");
        let shader = ctxt.create_shader_module(Some("drop_shadow_shader"), &wgsl);
        let blur = pipeline((&pipeline_layout, &shader), "fs_blur", None, 1);
        let composite = PipelineCache::new(move |samples| {
            pipeline(
                (&pipeline_layout, &shader),
                "fs_composite",
                Some(wgpu::BlendState::ALPHA_BLENDING),
                samples,
            )
        });
        Self {
            layout,
            sampler: ctxt.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("drop_shadow_sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            blur,
            composite,
        }
    }

    fn group(&self, source: &wgpu::TextureView, params: &wgpu::Buffer) -> wgpu::BindGroup {
        Context::get().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("drop_shadow_group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: params.as_entire_binding(),
                },
            ],
        })
    }
}

fn params_buffer() -> wgpu::Buffer {
    Context::get().create_buffer(&wgpu::BufferDescriptor {
        label: Some("drop_shadow_params"),
        size: std::mem::size_of::<Pass>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn blur_texture(width: u32, height: u32) -> wgpu::TextureView {
    Context::get()
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(BLUR),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Context::render_format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// One shadow as one camera draws it: the subtree's picture, its blur across
/// and its blur down, and the groups each pass reads through.
struct Picture {
    surface: OffscreenSurface,
    size: (u32, u32),
    across: wgpu::TextureView,
    down: wgpu::TextureView,
    params: [wgpu::Buffer; 3],
    groups: [wgpu::BindGroup; 3],
    /// The size the groups were bound at: a resized surface has a new output.
    bound: (u32, u32),
    /// Whether it holds this frame's shadow: one with nothing to copy lays none.
    drawn: bool,
}

impl Picture {
    async fn new(gpu: &Gpu, size: (u32, u32)) -> Self {
        let mut surface = OffscreenSurface::new(size.0, size.1).await;
        surface.set_background_color(kiss3d::color::Color::new(0.0, 0.0, 0.0, 0.0));
        // The blur samples the output itself; nothing reads it back.
        surface.window_mut().set_readback_on_ask(true);
        let params = [params_buffer(), params_buffer(), params_buffer()];
        let across = blur_texture(size.0, size.1);
        let down = blur_texture(size.0, size.1);
        let groups = Self::bind(gpu, &mut surface, (&across, &down), &params);
        Self {
            surface,
            size,
            across,
            down,
            params,
            groups,
            bound: size,
            drawn: false,
        }
    }

    /// The picture read across, the blur across read down, the blur down laid.
    fn bind(
        gpu: &Gpu,
        surface: &mut OffscreenSurface,
        (across, down): (&wgpu::TextureView, &wgpu::TextureView),
        params: &[wgpu::Buffer; 3],
    ) -> [wgpu::BindGroup; 3] {
        [
            gpu.group(&surface.output_view(), &params[0]),
            gpu.group(across, &params[1]),
            gpu.group(down, &params[2]),
        ]
    }

    fn resize(&mut self, size: (u32, u32)) {
        if self.size == size {
            return;
        }
        self.surface.resize(size.0, size.1);
        self.across = blur_texture(size.0, size.1);
        self.down = blur_texture(size.0, size.1);
        self.size = size;
    }

    /// Blur what the surface holds across and then down, `look` saying how.
    fn blur(&mut self, gpu: &Gpu, look: &Look, (view, proj): (Mat3, Mat3)) {
        // Bound after the render, which is when a resized surface's output
        // is the new texture.
        if self.bound != self.size {
            self.groups = Self::bind(
                gpu,
                &mut self.surface,
                (&self.across, &self.down),
                &self.params,
            );
            self.bound = self.size;
        }
        let (width, height) = (self.size.0 as f32, self.size.1 as f32);
        let clip = proj * view;
        // Screen pixels a world unit spans, and where the offset lands in
        // texture coordinates, y down.
        let unit = Vec2::new(clip.col(0).x * width, clip.col(0).y * height) * 0.5;
        let sigma = look.blur * unit.length() * 0.5;
        let fall = clip * Vec3::new(look.offset[0], look.offset[1], 0.0);
        let reach = (sigma * 3.0).ceil();
        let (taps, stride) = if reach <= MOST_TAPS {
            (reach, 1.0)
        } else {
            (MOST_TAPS, reach / MOST_TAPS)
        };
        let pass = |step: [f32; 2], shift: [f32; 2]| Pass {
            step,
            shift,
            sigma,
            taps,
            stride,
            spare: 0.0,
            color: look.color,
        };
        let ctxt = Context::get();
        let writes = [
            pass([1.0 / width, 0.0], [fall.x * 0.5, -fall.y * 0.5]),
            pass([0.0, 1.0 / height], [0.0, 0.0]),
            pass([0.0, 0.0], [0.0, 0.0]),
        ];
        for (buffer, write) in self.params.iter().zip(&writes) {
            ctxt.write_buffer(buffer, 0, bytemuck::bytes_of(write));
        }
        let mut encoder = ctxt.create_command_encoder(Some(BLUR));
        for (into, group) in [
            (&self.across, &self.groups[0]),
            (&self.down, &self.groups[1]),
        ] {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(BLUR),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: into,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&gpu.blur);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        ctxt.submit([encoder.finish()]);
        self.drawn = true;
    }
}

/// What a shadow lays this frame, its colour in the film's linear light.
#[derive(Clone, Copy)]
struct Look {
    color: [f32; 4],
    blur: f32,
    offset: [f32; 2],
}

/// One shadow's pictures, one per camera, shared with the node that lays them.
type Pictures = HashMap<Target, Box<Picture>>;

/// A shadow the scene holds: the node laying it, and what it lays.
struct Held {
    node: SceneNode2d,
    pictures: Rc<RefCell<Pictures>>,
    look: Option<Look>,
    /// How many nodes are above it: an inner shadow is drawn before an outer.
    depth: usize,
}

/// Every `drop_shadow2d` the 2D scene draws, and the camera drawing now.
#[derive(Default)]
pub(crate) struct Shadows {
    gpu: Option<Rc<Gpu>>,
    current: Rc<Cell<Option<Target>>>,
    held: BTreeMap<Entity, Held>,
    /// The scene's nodes each shadow copies, from this frame's 2D order.
    members: HashMap<Entity, Vec<SceneNode2d>>,
    /// The cameras drawn since the last frame began; a picture for any other
    /// is let go.
    drawn: HashSet<Target>,
}

impl Shadows {
    /// Take this frame's shadows from the tree: a node for each new one, and
    /// none for those gone.
    pub(crate) fn collect(&mut self, app: &App) {
        let world = app.engine.world();
        let found: Vec<(Entity, Option<Look>)> = world
            .query::<(Entity, &DropShadow2d)>()
            .iter()
            .map(|(entity, shadow)| {
                let shown = world
                    .get::<&GlobalAppearance>(entity)
                    .is_ok_and(|a| a.visible);
                let look = (shown && shadow.lays()).then(|| Look {
                    color: crate::film::rgba(shadow.color),
                    blur: shadow.blur.max(0.0),
                    offset: shadow.offset,
                });
                (entity, look)
            })
            .collect();
        let kept: BTreeSet<Entity> = found.iter().map(|(entity, _)| *entity).collect();
        self.held.retain(|entity, held| {
            let keep = kept.contains(entity);
            if !keep {
                held.node.detach();
            }
            keep
        });
        let drawn = std::mem::take(&mut self.drawn);
        for (entity, look) in found {
            let depth = depth_of(&world, entity);
            if let Some(held) = self.held.get_mut(&entity) {
                held.look = look;
                held.depth = depth;
                held.pictures
                    .borrow_mut()
                    .retain(|target, _| drawn.contains(target));
                continue;
            }
            let gpu = Rc::clone(self.gpu.get_or_insert_with(|| Rc::new(Gpu::new())));
            let pictures = Rc::new(RefCell::new(Pictures::default()));
            let node = build_node(ShadowMaterial {
                gpu,
                pictures: Rc::clone(&pictures),
                current: Rc::clone(&self.current),
            });
            self.held.insert(
                entity,
                Held {
                    node,
                    pictures,
                    look,
                    depth,
                },
            );
        }
    }

    /// The shadows the 2D order places, in entity order.
    pub(crate) fn entities(&self) -> Vec<Entity> {
        self.held.keys().copied().collect()
    }

    pub(crate) fn node(&self, entity: Entity) -> Option<SceneNode2d> {
        // copy: a handle onto the one scene node, which the order places.
        self.held.get(&entity).map(|held| held.node.clone())
    }

    /// Which of the order's nodes each shadow copies: every node at or under
    /// it, and every shadow under it.
    pub(crate) fn members(
        &self,
        world: &World,
        order: &[Placed],
        node_of: impl Fn(&Placed) -> Option<SceneNode2d>,
    ) -> HashMap<Entity, Vec<SceneNode2d>> {
        let mut members: HashMap<Entity, Vec<SceneNode2d>> = HashMap::new();
        if self.held.is_empty() {
            return members;
        }
        for placed in order {
            let (entity, own) = match *placed {
                Placed::Node(entity) => (entity, None),
                Placed::Shadow(entity) => (entity, Some(entity)),
                Placed::Layer(_) | Placed::Composite => continue,
            };
            let Some(node) = node_of(placed) else {
                continue;
            };
            let mut current = Some(entity);
            while let Some(at) = current {
                if Some(at) != own && self.held.contains_key(&at) {
                    members.entry(at).or_default().push(node.clone());
                }
                current = world.get::<&Parent>(at).ok().map(|p| p.0);
            }
        }
        members
    }

    /// What each shadow copies this frame, from [`Self::members`].
    pub(crate) fn copy(&mut self, members: HashMap<Entity, Vec<SceneNode2d>>) {
        self.members = members;
    }

    /// Draw every shadow as the camera `target` sees it, into its own picture,
    /// and lay those pictures in what that camera draws next.
    pub(crate) async fn draw_for(
        &mut self,
        target: Target,
        (view, proj): (Mat3, Mat3),
        size: (u32, u32),
        scene: &mut SceneNode2d,
    ) {
        self.current.set(Some(target));
        self.drawn.insert(target);
        if self.held.is_empty() || size.0 == 0 || size.1 == 0 {
            return;
        }
        let mut inner_first: Vec<Entity> = self.held.keys().copied().collect();
        inner_first.sort_by_key(|entity| std::cmp::Reverse(self.held[entity].depth));
        for entity in inner_first {
            let held = &self.held[&entity];
            let members = self.members.get(&entity).filter(|m| !m.is_empty());
            let (Some(look), Some(members), Some(gpu)) = (held.look, members, self.gpu.as_ref())
            else {
                if let Some(picture) = held.pictures.borrow_mut().get_mut(&target) {
                    picture.drawn = false;
                }
                continue;
            };
            // Taken out for the pass, so no borrow is held across its awaits.
            let taken = held.pictures.borrow_mut().remove(&target);
            let mut picture = match taken {
                Some(picture) => picture,
                None => Box::new(Box::pin(Picture::new(gpu, size)).await),
            };
            picture.resize(size);
            let hidden = hide_all_but(scene, members);
            // Boxed, as the picture is: a surface is a whole window, and both
            // would sit in every camera's draw future.
            Box::pin(picture.surface.render_2d(scene, &mut Still { view, proj })).await;
            for mut node in hidden {
                node.set_visible(true);
            }
            picture.blur(gpu, &look, (view, proj));
            held.pictures.borrow_mut().insert(target, picture);
        }
    }
}

/// How many nodes stand above `entity`.
fn depth_of(world: &World, entity: Entity) -> usize {
    let mut depth = 0;
    let mut current = entity;
    while let Ok(parent) = world.get::<&Parent>(current) {
        depth += 1;
        current = parent.0;
    }
    depth
}

/// Hide each of the scene's top nodes that is not one of `members`, and answer
/// the ones hidden, which were shown.
pub(crate) fn hide_all_but(scene: &SceneNode2d, members: &[SceneNode2d]) -> Vec<SceneNode2d> {
    let keep: BTreeSet<u64> = members.iter().map(SceneNode2d::ptr_id).collect();
    let children: Vec<SceneNode2d> = scene.data().children().to_vec();
    let mut hidden = Vec::new();
    for mut child in children {
        if !keep.contains(&child.ptr_id()) && child.is_visible() {
            child.set_visible(false);
            hidden.push(child);
        }
    }
    hidden
}

/// The node laying a shadow: a full-screen draw whose material samples the
/// picture for the camera drawing now. Its mesh and texture are placeholders
/// the material never reads.
fn build_node(material: ShadowMaterial) -> SceneNode2d {
    let material: Rc<RefCell<Box<dyn Material2d + 'static>>> =
        Rc::new(RefCell::new(Box::new(material)));
    let placeholder = Rc::new(RefCell::new(GpuMesh2d::new(
        vec![Vec2::ZERO, Vec2::ZERO, Vec2::ZERO],
        vec![[0, 0, 0]],
        None,
        false,
    )));
    let texture = TextureManager::get_global_manager(|tm| tm.get_default());
    let object = Object2d::new(placeholder, 1.0, 1.0, 1.0, texture, material);
    SceneNode2d::new(Vec2::ONE, Pose2::IDENTITY, Some(object))
}

struct NoGpuData;

impl GpuData for NoGpuData {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

struct ShadowMaterial {
    gpu: Rc<Gpu>,
    pictures: Rc<RefCell<Pictures>>,
    current: Rc<Cell<Option<Target>>>,
}

impl Material2d for ShadowMaterial {
    fn create_gpu_data(&self) -> Box<dyn GpuData> {
        Box::new(NoGpuData)
    }

    fn prepare(
        &mut self,
        _transform: Pose2,
        _scale: Vec2,
        _camera: &mut dyn Camera2d,
        _data: &ObjectData2d,
        _mesh: &mut GpuMesh2d,
        _instances: &mut InstancesBuffer2d,
        _gpu_data: &mut dyn GpuData,
        _context: &RenderContext2d,
    ) {
    }

    fn render(
        &mut self,
        _transform: Pose2,
        _scale: Vec2,
        _camera: &mut dyn Camera2d,
        _data: &ObjectData2d,
        _mesh: &mut GpuMesh2d,
        _instances: &mut InstancesBuffer2d,
        _gpu_data: &mut dyn GpuData,
        render_pass: &mut wgpu::RenderPass<'_>,
        context: &RenderContext2d,
    ) {
        let Some(target) = self.current.get() else {
            return;
        };
        let pictures = self.pictures.borrow();
        let Some(picture) = pictures.get(&target).filter(|p| p.drawn) else {
            return;
        };
        let pipeline = self.gpu.composite.get(context.sample_count);
        render_pass.set_pipeline(&pipeline);
        render_pass.set_bind_group(0, &picture.groups[2], &[]);
        render_pass.draw(0..3, 0..1);
    }
}
