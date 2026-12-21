//! Windowed backend built on kiss3d (wgpu). kiss3d 0.46 drives an async
//! render loop, so this backend owns the main loop: per frame it pumps OS
//! events into [`balaur_input::InputSnapshot`], ticks the [`App`], then mirrors
//! renderables into the kiss3d scene graph.

pub(crate) mod geometry;
mod instances;
mod keyboard;
mod pacing;
mod present;
mod screenshot;
mod sync_3d;

pub(crate) use present::taken_scale;
pub use present::{NO_PRESENT_VAR, NoPresent};

use balaur_core::time::Instant;
use std::collections::{HashMap, HashSet};

use balaur_core::App;
use balaur_core::hecs::Entity;
use balaur_geometry::skeleton;
use kiss3d::prelude::*;

use crate::boot_cost;
use crate::kiss3d_camera::{apply_camera, apply_camera_2d, publish_camera, publish_camera_2d};
use crate::{ClearColorConfig, Renderable2d, Renderable3d, Shape2d, WindowConfig, WindowedBackend};

struct Slot {
    node: SceneNode3d,
    version: u64,
    /// The node's inherited material when this was built; a change rebuilds
    /// a renderable that names none of its own.
    inherited: balaur_core::scene::MaterialId,
    /// A skinned mesh's rest geometry and bindings: where the palette comes
    /// from, and the vertices the CPU path deforms when there is no handle.
    skin: Option<MeshSkinSlot>,
    /// The GPU palette, when this mesh skins in the vertex shader.
    palette: Option<crate::skinned_3d::SkinHandle3d>,
    /// The material's `[surface]` as last pushed onto the node. Held rather
    /// than pushed every frame because a mirror owns a render target, and
    /// asserting one every frame would rebuild it every frame.
    surface: Option<crate::material::Surface>,
    /// The flags and the debug drawing as last pushed onto the node.
    overlay: Option<(crate::overlay::Overlay3d, crate::debug_draw::DebugDraw)>,
    /// A material with no shader, as last pushed onto kiss3d's own.
    builtin: Option<crate::material::Builtin>,
    /// A model's simpler copies, when its import settings ask for them.
    lods: Option<crate::lods::Lods>,
    /// The topology a solver's mesh was last uploaded at (see
    /// `crate::skinned_3d`).
    solved: Option<u32>,
    /// The child drawing the overlay when a Balaur pipeline draws the surface.
    companion: Option<SceneNode3d>,
    /// A `particles3d` node's live particles.
    particles: Option<crate::particles_3d::Live3d>,
}

/// What a skinned 3D mesh keeps between frames: the vertices as authored,
/// which bones move them, and where the rig is.
pub(crate) struct MeshSkinSlot {
    positions: Vec<Vec3>,
    normals: Option<Vec<Vec3>>,
    joints: Vec<[u32; 4]>,
    weights: Vec<[f32; 4]>,
    bones: Vec<String>,
    inverse_bind: Option<Vec<glamx::Mat4>>,
    skeleton: String,
}

pub(crate) struct Slot2d {
    pub(crate) node: SceneNode2d,
    pub(crate) version: u64,
    /// The node's inherited material when this was built; a change rebuilds
    /// a renderable that names none of its own.
    pub(crate) inherited: balaur_core::scene::MaterialId,
    /// The flip pair last written into the node's UVs: sheetless sprites only
    /// touch UVs when it changes, so un-flipping writes the identity rect once.
    pub(crate) flip: (bool, bool),
    /// A skinned polygon's joint palette, rewritten every frame from the rig.
    pub(crate) skin: Option<crate::skinned_2d::SkinHandle>,
    /// A polygon's vertex buffer, for the frames a `polygon/deform` track
    /// has moved its vertices off the mesh's authored positions.
    pub(crate) deform: Option<crate::skinned_2d::DeformHandle>,
    /// Whether the last frame wrote a deform, so returning to rest uploads
    /// the authored positions once instead of every frame after.
    pub(crate) deformed: bool,
    /// A polyline's pieces with where along the chain each sits, so a
    /// gradient can colour them every frame under the node's tint.
    pub(crate) pieces: Vec<(SceneNode2d, f32)>,
    /// The shear last written as the node's instance deformation, so a node
    /// that never leans never has its instance buffer touched.
    pub(crate) shear: f32,
    /// The material's surface and the debug drawing as last pushed onto the
    /// node and its pieces.
    pub(crate) overlay: Option<(crate::material::Surface, crate::debug_draw::DebugDraw)>,
    /// What a nine-slice sprite's mesh was built for, so a frame or a size
    /// that moved builds it again.
    pub(crate) nine: Option<crate::sprite::NineKey>,
    /// The child drawing the overlay when a Balaur pipeline draws the surface.
    pub(crate) companion: Option<SceneNode2d>,
    /// Whether the node was built laying a colour over what it draws, which
    /// takes Balaur's overlay material where kiss3d's own would draw it.
    pub(crate) laid: bool,
}

/// Everything one frame of the render loop reads and writes, so the windowed
/// and offscreen runners share a body instead of keeping two copies in step.
struct Frontend {
    camera: crate::kiss3d_camera::Eye,
    camera_2d: crate::kiss3d_camera::Flat,
    scene: SceneNode3d,
    scene_2d: SceneNode2d,
    /// The 2D cameras drawing into `view` widgets, and their surfaces.
    views: crate::view::Views,
    /// Each `drop_shadow2d`'s picture, as each camera draws it.
    shadows: crate::shadow_pass::Shadows,
    slots: HashMap<Entity, Slot>,
    slots_2d: HashMap<Entity, Slot2d>,
    batches_2d: crate::sync_2d::Batches,
    batches_3d: crate::batch_3d::Batches3d,
    tilemap_slots: HashMap<Entity, crate::tilemap::TilemapSlot>,
    emitter_slots: HashMap<Entity, crate::particles::EmitterSlot>,
    materials: crate::shader_material::MaterialCache,
    materials_3d: crate::shader_material_3d::MaterialCache3d,
    light_map: crate::light_map::LightMap,
    order_2d: Vec<crate::sync_2d::Placed>,
    /// Last frame's immediate 2D shapes, detached before this frame's are drawn.
    transients: Vec<SceneNode2d>,
    /// Where shapes and text drawn at a `z_index` sit in the 2D order.
    layers_2d: crate::draw_2d::Layers2d,
    text: crate::world_text::Frame,
    frame: u64,
    /// Whether frames reach an OS window, which an offscreen run's do not.
    on_screen: bool,
    /// The on-screen keyboard summoned last frame, so it is shown, changed
    /// and hidden on the edge rather than re-requested every frame.
    keyboard_shown: Option<balaur_ui::Keyboard>,
    /// What the display says, measured frame by frame.
    device: crate::device::Probe,
    /// One node per authored `light3d`, and the default sun they retire.
    lights: crate::light3d::LightSlots,
    probes: crate::reflection::ProbeSlots,
    /// The environment last pushed to the window, so an unchanged one costs
    /// no sky decode and no shadow-map resize.
    environment: Option<crate::light3d::LitEnvironment>,
    /// The asset generation the nodes below were built at. A saved texture,
    /// model or tileset moves it, and every node built from a file is built
    /// again — the material caches watch the same counter for their shaders.
    asset_generation: u64,
    /// The `camera.post` materials, each side of the tonemap.
    post: crate::post_material::PostChain,
    /// Where the mirror read up to, and the 3D renderables it draws again
    /// every frame however still the tree is.
    since: crate::mirror::Since,
    live_3d: HashSet<Entity>,
    present: present::Present,
}

impl Frontend {
    fn new(settings: &balaur_core::project::WindowSettings) -> Self {
        let mut scene = SceneNode3d::empty();
        let mut lights = crate::light3d::LightSlots::default();
        let mut sun = scene.add_light(Light::directional(Vec3::new(-1.0, -1.0, -0.5)));
        sun.set_position(Vec3::new(5.0, 10.0, 5.0));
        // Kept rather than forgotten: the first authored `light3d` hides it,
        // and a scene that removes its lights gets it back.
        lights.adopt_sun(sun);
        let camera = crate::kiss3d_camera::Eye::default();
        let camera_2d = crate::kiss3d_camera::Flat::default();
        Self {
            camera,
            camera_2d,
            scene,
            scene_2d: SceneNode2d::empty(),
            views: crate::view::Views::default(),
            shadows: crate::shadow_pass::Shadows::default(),
            slots: HashMap::new(),
            slots_2d: HashMap::new(),
            batches_2d: crate::sync_2d::Batches::default(),
            batches_3d: crate::batch_3d::Batches3d::default(),
            tilemap_slots: HashMap::new(),
            emitter_slots: HashMap::new(),
            materials: crate::shader_material::MaterialCache::default(),
            materials_3d: crate::shader_material_3d::MaterialCache3d::default(),
            post: crate::post_material::PostChain::default(),
            since: crate::mirror::Since::default(),
            live_3d: HashSet::new(),
            light_map: crate::light_map::LightMap::new(),
            lights,
            probes: crate::reflection::ProbeSlots::default(),
            environment: None,
            order_2d: Vec::new(),
            transients: Vec::new(),
            layers_2d: crate::draw_2d::Layers2d::default(),
            text: crate::world_text::Frame::default(),
            frame: 0,
            on_screen: true,
            keyboard_shown: None,
            device: crate::device::Probe::default(),
            asset_generation: 0,
            present: present::Present::opened_with(settings),
        }
    }

    /// Whether an asset was reloaded since the last frame drew.
    fn assets_reloaded(&mut self, app: &App) -> bool {
        let now = balaur_core::assets::generation(&app.engine);
        let moved = now != self.asset_generation;
        self.asset_generation = now;
        moved
    }

    /// The 2D world: the sprites and polygons, the tilemaps, particles and
    /// text, the light map, and the one draw order over all of them.
    fn sync_flat(
        &mut self,
        app: &App,
        window: &Window,
        reloaded: bool,
        dirty: &crate::mirror::Dirty,
    ) {
        crate::sync_2d::sync_2d(
            app,
            &mut self.scene_2d,
            &mut self.slots_2d,
            &mut self.batches_2d,
            &mut self.materials,
            (reloaded, dirty),
        );
        crate::tilemap::sync_tilemaps(
            app,
            &mut self.scene_2d,
            &mut self.tilemap_slots,
            &mut self.materials,
            reloaded,
        );
        // The step the frame actually ran, which under --fixed-tick is not
        // the measured one.
        let dt = app.engine.delta();
        crate::particles::sync_particles(
            app,
            &mut self.scene_2d,
            &mut self.emitter_slots,
            &mut crate::particles::ParticleFrame {
                materials: &mut self.materials,
                dt,
                reloaded,
            },
        );
        self.text.sync(
            app,
            (&mut self.scene_2d, &mut self.scene),
            (&mut self.materials, &mut self.materials_3d),
            window.height() as f32,
        );
        self.layers_2d.want(app);
        let composite = self.light_map.collect(app);
        crate::lit_2d::feed_lights(app);
        self.shadows.collect(app);
        let placeable = crate::sync_2d::Placeable {
            maps: &self.tilemap_slots,
            text: &self.text,
            emitters: &self.emitter_slots,
            layers: &self.layers_2d,
            composite,
            shadows: &self.shadows,
            dirty: &dirty.nodes,
        };
        crate::sync_2d::order_layer_2d(
            app,
            &mut self.scene_2d,
            &mut self.slots_2d,
            &mut self.batches_2d,
            &placeable,
            &mut self.order_2d,
        );
        let members = self
            .shadows
            .members(&app.engine.world(), &self.order_2d, |placed| {
                crate::sync_2d::node_of(placed, &self.slots_2d, &self.batches_2d, &placeable)
            });
        self.views
            .members(&app.engine.world(), &self.order_2d, |placed| {
                crate::sync_2d::node_of(placed, &self.slots_2d, &self.batches_2d, &placeable)
            });
        self.shadows.copy(members);
    }

    /// One frame: apply what scripts asked for, tick, mirror the world into
    /// the scene graph, draw the overlays. Answers whether to keep going.
    fn step(&mut self, app: &mut App, window: &mut Window, dt: f32) -> bool {
        crate::shader_clock::set(&app.engine);
        crate::app_icon::apply_app_icon(app, window, self.on_screen, self.frame);
        apply_window_config(app, window);
        self.present.apply(app, window);
        present::apply_no_present(app, window);
        apply_clear_color(app, window);
        crate::post_material::apply_post(app, window);
        // After `apply_post`, which is what reads the camera's list.
        self.post
            .sync(app, window.canvas().surface_format(), self.asset_generation);
        crate::post_material::feed_gi(&mut self.post, app);
        let input_seen = crate::kiss3d_input::pump_input(app, window);
        // After the input: the picking ray goes through this frame's pointer,
        // from the camera last drawn, the one the pointer was aimed through.
        publish_camera(app, &self.camera, window);
        publish_camera_2d(app, &self.camera_2d, window);
        // After the input, which is what says a fact moved.
        let device = self.device.read(window);
        crate::device::apply_ui_zoom(app, window, device.text_scale);
        self.device.publish(app, window, dt, &device);
        // Before the tick, which publishes the frame: the period the window
        // last measured holds the previous tick's stages, and nothing later.
        report_render_cost(app, window);
        app.advance(dt);
        // After the tick, which moved the cameras: a frame is drawn from
        // where its own tick put them, the first frame from the scene's.
        apply_camera(app, &mut self.camera, window);
        apply_camera_2d(app, &mut self.camera_2d, window);
        // After the tick, which may have preloaded a scene: its pictures start
        // on a worker now, and those decoded go up before anything draws.
        crate::texture::settle_preloads(&app.engine);
        boot_cost::report_shader_builds(app, self.frame);
        // Read once for the whole frame: three syncs ask, and each would
        // otherwise see the reload and hide it from the next.
        let reloaded = self.assets_reloaded(app);
        // The `scene mirror` row in `--timings`: how long the backend spent
        // copying the scene. Presentation, so it reads a clock the tick never
        // sees.
        #[allow(clippy::disallowed_methods)]
        let sync_started = Instant::now();
        // Before the 2D syncs: the order pass expects the scene to hold only
        // what it placed last frame.
        crate::draw_2d::clear(&mut self.transients);
        self.text.clear_transients();
        // Before the dirty set is read: a line held on the screen is laid out
        // again at a new zoom, and drawn so this frame.
        crate::view::follow_screen_zoom(app, window, self.camera_2d.logical_zoom(window));
        let dirty = self.since.read(&app.engine);
        sync_3d::sync(
            app,
            &mut self.scene,
            &mut self.slots,
            &mut self.batches_3d,
            &mut self.materials_3d,
            (reloaded, &dirty, &mut self.live_3d),
        );
        self.lights.sync(app, &mut self.scene);
        crate::light3d::sync_environment(app, window, &mut self.environment);
        self.probes.sync(app, window);
        self.sync_flat(app, window, reloaded, &dirty);
        // Immediate shapes and text with no `z_index` go over the composite, unlit.
        crate::draw_2d::flush(
            app,
            window,
            &self.scene_2d,
            &self.layers_2d,
            &mut self.transients,
        );
        self.text
            .flush(app, &mut self.scene_2d, &mut self.scene, &self.layers_2d);
        crate::debug_lines::flush_debug_lines(app, window);
        crate::debug_lines::flush_debug_lines_2d(app, window);
        balaur_core::timings::record(&app.engine, "scene mirror", sync_started.elapsed());
        // A lazy UI skips the pass; the last one's shapes are drawn again.
        // Input egui holds and has not answered is input too, or a click fed
        // after the last pass waits for whatever arrives next.
        let input_seen = input_seen || window.has_unread_ui_input();
        crate::view::place_pins(&app.engine);
        if balaur_ui::wants_pass(&app.engine, window.egui_context(), input_seen) {
            window.draw_ui(|ctx| {
                balaur_ui::run_pass(&app.engine, ctx);
                // After the widget pass and on the layer below it: the pass
                // owns the context, and a control belongs under a menu.
                balaur_ui::draw_touch_controls(&app.engine, ctx);
            });
        }
        if let Some(gesture) = balaur_ui::take_window_gesture(&app.engine) {
            crate::titlebar::answer(window, gesture);
        }
        crate::access::answer_reader(&app.engine, window);
        // The on-screen keyboard follows a field being typed into, never a
        // focused button, and a tap in that field asks again: Android's back
        // key hides it and tells the field nothing.
        let wants_keyboard = balaur_ui::typing(&app.engine);
        let tapped = app
            .engine
            .try_resource::<balaur_input::InputSnapshot>()
            .is_some_and(|input| {
                let input = input.borrow();
                !input.touches_just_started().is_empty() || input.any_mouse_just_pressed()
            });
        if wants_keyboard != self.keyboard_shown || (wants_keyboard.is_some() && tapped) {
            self.keyboard_shown = wants_keyboard;
            keyboard::follow(window, wants_keyboard);
        }
        keyboard::feed(window);
        self.frame += 1;
        !app.engine.quit_requested()
    }

    /// Each shadow as the window's 2D camera draws it, when it draws.
    async fn shadows_for_window(&mut self, window: &Window, draws_2d: bool) {
        if !draws_2d {
            return;
        }
        let pair = kiss3d::camera::Camera2d::view_transform_pair(&self.camera_2d);
        let target = crate::shadow_pass::Target::Window;
        self.shadows
            .draw_for(
                target,
                pair,
                (window.width(), window.height()),
                &mut self.scene_2d,
            )
            .await;
    }

    /// A screenshot that is due, of the frame just drawn: after the render,
    /// so frame N's picture is step N's, and the first one is never read
    /// from a target nothing has drawn into yet (it read black).
    fn shoot(&mut self, app: &App, window: &mut Window) {
        screenshot::take_if_due(app, window, self.frame, (&mut self.scene, &mut self.camera));
    }
}

/// File what the window reported for the frame it last drew: the true frame
/// period, the CPU time inside `render`, and the GPU's, which is the half of
/// a frame no stage covers.
fn report_render_cost(app: &App, window: &Window) {
    let Some(timings) = window.render_timings() else {
        return;
    };
    balaur_core::timings::note_wall(&app.engine, timings.frame_wall);
    balaur_core::timings::record(&app.engine, "render cpu", timings.total);
    // The parts of it that wait on the GPU and the display, and the UI's own:
    // a phone whose render call takes 45 ms spent them painting or waiting,
    // and only these say which.
    balaur_core::timings::record(&app.engine, "render/acquire", timings.cpu_acquire);
    balaur_core::timings::record(&app.engine, "render/ui", timings.cpu_ui);
    balaur_core::timings::record(&app.engine, "render/submit", timings.cpu_submit);
    balaur_core::timings::record(&app.engine, "render/present", timings.cpu_present);
    if let Some(gpu) = timings.gpu_total() {
        balaur_core::timings::record(&app.engine, "render gpu", gpu);
    }
    // Each pass under its own name: a frame that says the GPU spent 8 ms does
    // not say whether that was the shadows, the transparency or the tonemap.
    for (name, cost) in timings.gpu_steps.iter().flatten() {
        balaur_core::timings::record(&app.engine, name, *cost);
    }
    report_ui_fill(app, window);
}

/// While a run's gauges are sampled, file what the UI last drawn fills: the
/// share of the window's pixels, 250 being two and a half layers deep, with
/// its triangles and draw calls. What a GPU that fills slowly pays for.
fn report_ui_fill(app: &App, window: &Window) {
    use balaur_core::timings::{Unit, gauge, samples_gauges};
    if !samples_gauges() {
        return;
    }
    let Some(drawn) = window.ui_coverage() else {
        return;
    };
    let eng = &app.engine;
    gauge(
        eng,
        "ui fill %",
        f64::from(drawn.layers) * 100.0,
        Unit::Count,
    );
    gauge(eng, "ui triangles", f64::from(drawn.triangles), Unit::Count);
    gauge(eng, "ui draws", f64::from(drawn.draws), Unit::Count);
}

/// Run the app inside a kiss3d window until the window closes or the game
/// requests quit.
#[cfg(not(target_os = "ios"))]
#[allow(
    clippy::disallowed_methods,
    reason = "the loop driver measures a frame; what it feeds systems is fixed_dt"
)]
pub fn run_windowed(app: App, title: &str) -> anyhow::Result<()> {
    pollster::block_on(run_windowed_async(app, title, None))
}

/// iOS cannot block on the loop: a window opens only while winit's
/// `UIApplicationMain` is on the stack, and that call keeps the main thread
/// for good. So kiss3d's loop polls the future, as `#[kiss3d::main]` does,
/// and this never returns. What a caller does after the loop, reporting the
/// error and flushing the log, happens at the end of the future instead. A
/// quit leaves the last frame up: iOS has no programmatic exit.
#[cfg(target_os = "ios")]
pub fn run_windowed(app: App, title: &str) -> anyhow::Result<()> {
    let title = title.to_owned();
    crate::launch_ground::cover_launch();
    kiss3d::window::run_ios(async move {
        // Boxed: the loop's future is too large to keep on the stack.
        if let Err(err) = Box::pin(run_windowed_async(app, &title, None)).await {
            tracing::error!("the game stopped: {err:#}");
        }
        balaur_core::logbuf::flush_file();
    });
    Ok(())
}

/// The windowed loop as a future. Native `run_windowed` blocks on it; a
/// browser cannot block, so its entry point spawns it onto the page's event
/// loop instead, and `canvas_id` names the `<canvas>` it draws on — kiss3d's
/// default, `"canvas"`, when `None`.
#[allow(
    clippy::disallowed_methods,
    reason = "the loop driver measures a frame; what it feeds systems is fixed_dt"
)]
pub async fn run_windowed_async(
    app: App,
    title: &str,
    canvas_id: Option<&str>,
) -> anyhow::Result<()> {
    // Claim the debug-line buffers: `flush_debug_lines`/`_2d` below drain
    // them as they draw, so the plugin's headless fallback stands down.
    app.engine.insert_resource(WindowedBackend);
    present::hear_no_present(&app);
    balaur_ui::honour_lazy(&app.engine);
    // `[window]` as this platform resolves it, or its defaults when a project
    // says nothing. Read before the window exists, so it cannot come from a
    // resource the first frame inserts.
    let window_settings = balaur_core::project::WindowSettings::of(&app.engine);
    let canvas_id = canvas_id.unwrap_or("canvas");
    let mut window = pacing::open_window(&app, title, canvas_id, &window_settings).await;
    let f = Frontend::new(&window_settings);
    // `[window] max_fps`: vsync already paces a display running at the tick
    // rate, and this is what caps the loop where it does not.
    let budget = app.frame_budget();
    let low_processor = window_settings.low_processor;
    if low_processor && let Some(waker) = window.waker() {
        balaur_core::wake::set_hook(Some(Box::new(move || waker.wake())));
    }
    #[cfg(target_family = "wasm")]
    if low_processor {
        crate::hidden_tab::wake_on_input(canvas_id);
    }
    let mut running = Running {
        app,
        f,
        budget,
        last: Instant::now(),
        open: true,
        #[cfg(target_family = "wasm")]
        announced: false,
    };
    while running.open {
        if low_processor {
            pacing::sleep_until_owed(&mut running, &mut window).await;
        } else {
            balaur_core::rest::ask(&running.app.engine, balaur_core::rest::ALWAYS);
            #[cfg(not(any(target_family = "wasm", target_os = "ios")))]
            running.pump(&mut window, Some(std::time::Duration::ZERO));
        }
        // A hidden tab gets no animation frame, so `render` would never
        // return, and no timer stands in for one: the loop waits for the tab
        // to be shown again and goes on from there with a fresh `dt`.
        #[cfg(target_family = "wasm")]
        if crate::hidden_tab::is_hidden() {
            crate::hidden_tab::until_visible().await;
            running.last = Instant::now();
            continue;
        }
        // A frame drawn inside the pump may have closed the window.
        if running.open {
            running.open = running.frame(&mut window).await;
            #[cfg(not(any(target_family = "wasm", target_os = "ios")))]
            if running.open {
                pacing::wait_out_of_sight(&mut running, &mut window);
            }
        }
    }
    Ok(())
}

/// What the windowed loop carries from one frame to the next.
struct Running {
    app: App,
    f: Frontend,
    /// `[window] max_fps` as a frame's length.
    budget: Option<std::time::Duration>,
    /// When the last frame started.
    last: Instant,
    /// Whether the window is open and the app has not quit.
    open: bool,
    /// Whether the page has been told the first frame is drawn.
    #[cfg(target_family = "wasm")]
    announced: bool,
}

impl Running {
    /// One frame: step, draw, pace. Answers whether to keep going.
    #[allow(
        clippy::disallowed_methods,
        reason = "the loop driver measures a frame; what it feeds systems is fixed_dt"
    )]
    async fn frame(&mut self, window: &mut Window) -> bool {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        let (app, f) = (&mut self.app, &mut self.f);
        // Step before the draw: the pass a step opens is what the draw right
        // after it presents, and the other way round every frame is one late.
        if !f.step(app, window, dt) {
            return false;
        }
        // In the background nobody sees a view, and nothing presented holds
        // the loop back until the GPU has drawn the ones before.
        let in_sight = !window.is_suspended();
        if in_sight {
            f.views
                .render(app, window, &mut f.scene_2d, &mut f.shadows)
                .await;
        }
        // The 2D pass is a full-screen load and store of the film whether or
        // not anything draws into it, and the renderer skips it for a scene
        // that is not there or that only views draw.
        let draws_2d = !f.scene_2d.data().children().is_empty() && !views_only(&app.engine);
        f.shadows_for_window(window, draws_2d && in_sight).await;
        screenshot::keep_if_due(app, window, f.frame);
        let open = window
            .render_chains(
                Some(&mut f.scene),
                draws_2d.then_some(&mut f.scene_2d),
                Some(&mut f.camera),
                Some(&mut f.camera_2d),
                None,
                &mut chain_of(&mut f.post.film),
                &mut chain_of(&mut f.post.screen),
            )
            .await;
        if !open {
            return false;
        }
        balaur_core::frame_stats::note(&app.engine, now.elapsed());
        #[cfg(target_family = "wasm")]
        if !self.announced {
            self.announced = true;
            crate::hidden_tab::announce_ready();
        }
        boot_cost::note_drawn(f.frame);
        crate::launch_ground::lift(window);
        f.shoot(app, window);
        if app.engine.quit_requested() {
            return false;
        }
        if let Some(fps) = app
            .engine
            .try_resource::<WindowConfig>()
            .and_then(|config| config.borrow_mut().max_fps.take())
        {
            self.budget = balaur_core::project::frame_budget_of(fps);
        }
        pacing::cap_frame_rate(self.budget, self.last);
        true
    }

    /// Pump the window system, waiting up to `timeout`. A drag on the
    /// window's edge holds the pump until the button comes up, and the frames
    /// meanwhile are drawn from inside it. Answers whether anything arrived.
    #[cfg(not(target_family = "wasm"))]
    fn pump(&mut self, window: &mut Window, timeout: Option<std::time::Duration>) -> bool {
        window.wait_events_drawing(timeout, &mut |window| {
            if self.open {
                // Boxed: a frame's future is too large for a stack this deep.
                self.open = pollster::block_on(Box::pin(self.frame(window)));
            }
        })
    }
}

/// Run the app against a hidden window: real GPU rendering, no OS window.
///
/// The third mode, and the reason it is separate from headless: headless runs
/// no renderer at all, which is what keeps tests fast and lets the engine run
/// where there is no adapter. This one renders exactly as the windowed path
/// does — same loop body — so a screenshot taken here is what a player would
/// have seen. What it does not have is an OS window, input, or vsync.
///
/// Frames advance at a fixed `dt` rather than wall clock. There is nothing to
/// pace against without a display, and an automation client asking for frame
/// 90 should get the same frame every time it asks.
///
/// # Errors
/// If no GPU adapter is available. Offscreen still needs a device — it is a
/// window that is missing, not the GPU.
pub fn run_offscreen(mut app: App, title: &str, width: u32, height: u32) -> anyhow::Result<()> {
    app.engine.insert_resource(WindowedBackend);
    present::hear_no_present(&app);
    // A surface-less target has no title bar to put this in, so it goes to the
    // log instead — which is where whoever is reading a CI run will look.
    tracing::info!("rendering '{title}' offscreen at {width}x{height}");
    pollster::block_on(async move {
        // Not `new_hidden_*`: a hidden window still needs a display server.
        // Surface-less rendering runs on a CI box with no display at all.
        let phase = boot_cost::window_opening();
        // A headless window draws at the sample count its setup asks, so a
        // shot is antialiased as `[window] msaa` says.
        let window_settings = balaur_core::project::WindowSettings::of(&app.engine);
        let setup = CanvasSetup {
            samples: present::samples_of(&window_settings),
            ..CanvasSetup::default()
        };
        let mut window = Window::new_headless_with_setup(width, height, setup).await;
        boot_cost::note_window_opened(&phase);
        window.set_ui_retained(true);
        window.set_readback_on_ask(true);
        let mut f = Frontend::new(&window_settings);
        f.on_screen = false;
        let mut in_flight = crate::pacing::InFlight::default();
        // Nothing can close a target that was never shown, so the loop runs
        // until the app asks to stop -- which `--frames` arranges by
        // inserting a quit-after-N system.
        loop {
            // What `frame_stats` counts: presentation, never fed to a tick.
            #[allow(clippy::disallowed_methods)]
            let started = Instant::now();
            let step = balaur_core::fixed_dt();
            if !f.step(&mut app, &mut window, step) {
                break;
            }
            in_flight.wait();
            f.views
                .render(&app, &mut window, &mut f.scene_2d, &mut f.shadows)
                .await;
            // After the step, as the windowed loop draws: a capture of frame
            // N is then step N's shell rather than step N-1's.
            let draws_2d = !f.scene_2d.data().children().is_empty() && !views_only(&app.engine);
            f.shadows_for_window(&window, draws_2d).await;
            screenshot::keep_if_due(&app, &mut window, f.frame);
            let open = window
                .render_chains(
                    Some(&mut f.scene),
                    draws_2d.then_some(&mut f.scene_2d),
                    Some(&mut f.camera),
                    Some(&mut f.camera_2d),
                    None,
                    &mut chain_of(&mut f.post.film),
                    &mut chain_of(&mut f.post.screen),
                )
                .await;
            if !open {
                break;
            }
            balaur_core::frame_stats::note(&app.engine, started.elapsed());
            boot_cost::note_drawn(f.frame);
            f.shoot(&app, &mut window);
            in_flight.submitted();
            if app.engine.quit_requested() {
                break;
            }
        }
    });
    Ok(())
}

/// Whether every 2D camera draws into a view widget, so the window draws no 2D
/// of its own. Read off the scene as it is drawn: one opened since the frame's
/// systems ran is drawn by this frame already.
fn views_only(eng: &balaur_core::Engine) -> bool {
    let world = eng.world();
    let mut cameras = world.query::<&crate::Camera2d>();
    let mut cameras = cameras.iter().peekable();
    cameras.peek().is_some() && cameras.all(|cam| !cam.view.is_empty())
}

fn apply_clear_color(app: &App, window: &mut Window) {
    let Some(clear) = app.engine.try_resource::<ClearColorConfig>() else {
        return;
    };
    let mut clear = clear.borrow_mut();
    if clear.changed {
        window.set_background_color(crate::film::opaque(clear.color));
        clear.changed = false;
    }
}

/// The built passes as the fork's chain wants them: a slice of trait objects.
fn chain_of(
    built: &mut [crate::post_material::Pass],
) -> Vec<&mut dyn kiss3d::post_processing::PostProcessingEffect> {
    built
        .iter_mut()
        .map(|pass| pass as &mut dyn kiss3d::post_processing::PostProcessingEffect)
        .collect()
}

/// Apply fullscreen and cursor state scripts asked for since the last frame.
fn apply_window_config(app: &App, window: &mut Window) {
    let Some(config) = app.engine.try_resource::<WindowConfig>() else {
        return;
    };
    let mut config = config.borrow_mut();
    // Every frame: an automatic bar follows the system's dark mode as it moves.
    crate::bars::apply(window, config.status_bar, config.status_bar_hidden);
    crate::window_place::apply(&app.engine, &mut config, window);
    if !config.changed {
        return;
    }
    config.changed = false;
    if let Some(title) = config.title.take() {
        window.set_title(&title);
    }
    // A window mode is a window-manager idea: on a phone the app already owns
    // the screen, and kiss3d exposes no toggle there.
    #[cfg(not(mobile))]
    if config.mode != config.applied_mode {
        use balaur_core::project::WindowMode;
        config.applied_mode = config.mode;
        // Left only when in it: a browser rejects leaving a fullscreen the
        // page never entered.
        if !matches!(config.mode, WindowMode::Fullscreen | WindowMode::Exclusive)
            && window.is_fullscreen()
        {
            window.set_fullscreen(false);
        }
        match config.mode {
            WindowMode::Windowed => window.set_maximized(false),
            WindowMode::Maximized => window.set_maximized(true),
            WindowMode::Fullscreen => window.set_fullscreen(true),
            WindowMode::Exclusive => window.set_exclusive_fullscreen(true),
        }
    }
    window.set_cursor_grab(config.cursor_grabbed);
    window.hide_cursor(config.cursor_hidden);
    crate::device::keep_awake(config.keep_awake);
}

/// Whether a node casts, which lights reach it, and which cameras draw it.
fn lit_and_layered(node: &mut SceneNode3d, renderable: &Renderable3d) {
    node.set_casts_shadows(renderable.shadows)
        .set_light_layers(renderable.layers)
        .set_render_layers(renderable.render_layers);
}

/// What a node draws with beyond its geometry: the material's `[surface]`,
/// the renderable's overlay and a shader-less material's values, each pushed
/// only when it moved.
fn dress(
    app: &App,
    slot: &mut Slot,
    renderable: &Renderable3d,
    debug: &crate::debug_draw::DebugDraw,
    reference: &str,
) {
    let mut surface = crate::material::surface_of(&app.engine, reference);
    // A solver's surface can be an open sheet, and a cloth has no inside
    // to cull away; without a material of its own it draws both sides.
    if reference.is_empty() && slot.solved.is_some() {
        surface.double_sided = Some(true);
    }
    if slot.surface != Some(surface) {
        apply_surface(&mut slot.node, &surface);
        slot.surface = Some(surface);
    }
    let builtin = crate::material::builtin_of(&app.engine, reference);
    if slot.overlay != Some((renderable.overlay, *debug)) {
        crate::overlay::apply_3d(&mut slot.node, renderable.overlay, debug);
        // A skinned mesh is posed in Balaur's vertex stage, and a companion
        // sharing its rest geometry would draw the lines where it stood.
        let pipeline = !reference.is_empty() && builtin.is_none() && slot.palette.is_none();
        crate::overlay::companion_3d(
            &mut slot.node,
            &mut slot.companion,
            renderable.overlay,
            debug,
            pipeline,
        );
        slot.overlay = Some((renderable.overlay, *debug));
    }
    if slot.builtin != builtin {
        crate::builtin_material::apply(
            app,
            &mut slot.node,
            builtin.as_ref(),
            slot.builtin.as_ref(),
        );
        slot.builtin = builtin;
    }
}

/// Hand a node to the group that now draws it. A slot from before it joined
/// one would draw it twice.
fn take_over(
    slots: &mut HashMap<Entity, Slot>,
    entity: Entity,
    group: usize,
    batches: &mut crate::batch_3d::Batches3d,
    world: &balaur_core::hecs::World,
) {
    if let Some(mut old) = slots.remove(&entity) {
        old.node.remove();
    }
    crate::batch_3d::write_instance(world, entity, group, batches);
}

/// Take away the nodes of everything that no longer draws.
fn drop_unseen(slots: &mut HashMap<Entity, Slot>, seen: &HashSet<Entity>) {
    // order: each slot takes away its own nodes.
    slots.retain(|entity, slot| {
        if seen.contains(entity) {
            true
        } else {
            slot.node.remove();
            false
        }
    });
}

/// Push a material's `[surface]` onto the node it draws: how its alpha is
/// read, whether both sides draw, and what it refracts.
///
/// These are the node's business rather than the shader's because they decide
/// which pass it joins, and the scene walk that collects the refracting
/// surfaces runs before any material is asked anything.
pub(crate) fn apply_surface(node: &mut SceneNode3d, surface: &crate::material::Surface) {
    use crate::material::{AlphaMode, TraceSurface};
    node.set_alpha_mode(match surface.alpha {
        AlphaMode::Auto | AlphaMode::Opaque => kiss3d::scene::AlphaMode::Opaque,
        AlphaMode::Mask => kiss3d::scene::AlphaMode::Mask(surface.alpha_cutoff),
        AlphaMode::Blend | AlphaMode::Add | AlphaMode::Multiply | AlphaMode::Screen => {
            kiss3d::scene::AlphaMode::Blend
        }
        AlphaMode::Premultiplied => kiss3d::scene::AlphaMode::Premultiplied,
    });
    node.enable_backface_culling(!surface.double_sided_or(false));
    node.set_depth_test(surface.depth_test);
    // A mirror owns a render target the window resizes and draws into, so
    // one is made when the surface says so and dropped when it stops.
    let [x, y, z] = surface.mirror_normal;
    node.set_reflector(surface.mirror.then(|| {
        kiss3d::renderer::Reflector::new()
            .with_local_normal(glamx::Vec3::new(x, y, z))
            .with_intensity(surface.mirror_intensity)
            .with_normal_falloff(surface.mirror_falloff)
    }));
    node.set_reflector_resolution_scale(surface.mirror_resolution_scale);
    node.set_reflector_render_layers(surface.mirror_render_layers);
    node.set_transmission(surface.transmission);
    node.set_ior(surface.ior);
    node.set_thickness(surface.thickness);
    let [r, g, b, _] = surface.attenuation_color;
    node.set_attenuation(crate::film::opaque([r, g, b]), surface.absorbing_distance());
    node.set_bsdf(match surface.trace_surface {
        TraceSurface::Opaque => kiss3d::scene::Bsdf::Opaque,
        TraceSurface::Glass => kiss3d::scene::Bsdf::Glass,
        TraceSurface::Metal => kiss3d::scene::Bsdf::Metal,
        TraceSurface::Light => kiss3d::scene::Bsdf::Emissive,
    });
    let ssr = surface.ssr;
    node.set_ssr(ssr.on.then_some(kiss3d::renderer::SsrMaterial {
        intensity: ssr.intensity,
        infinite_thick: ssr.infinite_thickness,
        distance_attenuation: ssr.distance_fade,
        fresnel: ssr.fresnel,
    }));
}

/// Whatever rewrites this node's vertices this frame: a rig's joint palette,
/// and a solver that owns them outright. Both no-op on a node with neither.
fn deform_node(world: &balaur_core::hecs::World, entity: Entity, slot: &mut Slot) {
    if let Some(skin) = &slot.skin {
        pose_mesh(world, entity, skin, slot.palette.as_ref(), &mut slot.node);
    }
    slot.solved = crate::skinned_3d::draw_solved(world, entity, slot.solved, &mut slot.node);
}

/// Pose a skinned mesh for this frame from the rig's joint matrices: handed
/// to the skinning material when there is one, and otherwise pushed through
/// the rest vertices on the CPU and written back into the node's buffers.
///
/// A rig or bone path that resolves to nothing is logged at debug and the
/// mesh draws at rest, the same as a clip track that targets no node.
fn pose_mesh(
    world: &balaur_core::hecs::World,
    entity: Entity,
    skin: &MeshSkinSlot,
    handle: Option<&crate::skinned_3d::SkinHandle3d>,
    node: &mut SceneNode3d,
) {
    let rig = if skin.skeleton.is_empty() {
        Some(entity)
    } else {
        balaur_core::scene::find_node(world, entity, &skin.skeleton)
    };
    let Some(rig) = rig else {
        tracing::debug!(skeleton = skin.skeleton, "mesh rig path names no node");
        return;
    };
    let bones: Vec<Option<Entity>> = skin
        .bones
        .iter()
        .map(|path| {
            let bone = balaur_core::scene::find_node(world, rig, path);
            if bone.is_none() {
                tracing::debug!(bone = path, "mesh skin names a bone that is not there");
            }
            bone
        })
        .collect();
    let palette =
        skeleton::joint_matrices_3d(world, entity, rig, &bones, skin.inverse_bind.as_deref());
    // The vertex shader blends the same matrices, so the CPU work below is
    // exactly what the GPU path saves.
    if let Some(handle) = handle {
        handle.set(palette);
        return;
    }
    let mut positions =
        skeleton::skin_positions_3d(&skin.positions, &skin.joints, &skin.weights, &palette);
    node.modify_vertices(&mut |coords: &mut Vec<Vec3>| {
        std::mem::swap(coords, &mut positions);
    });
    match &skin.normals {
        Some(rest) => {
            let mut normals =
                skeleton::skin_normals_3d(rest, &skin.joints, &skin.weights, &palette);
            node.modify_normals(&mut |ns: &mut Vec<Vec3>| {
                std::mem::swap(ns, &mut normals);
            });
        }
        None => node.recompute_normals(),
    }
}

/// The kiss3d node a 2D shape needs. `None` when a polyline names no usable
/// points, which is the one shape that can fail to have any.
pub(crate) fn build_2d_node(
    scene: &mut SceneNode2d,
    renderable: &Renderable2d,
) -> Option<SceneNode2d> {
    Some(match renderable.shape {
        // Real geometry from the mesher, at its authored size, so a star and
        // a circle arrive by the same path.
        Shape2d::Flat(flat) => {
            let mesh = flat.build();
            let coords: Vec<Vec2> = mesh
                .positions
                .iter()
                .map(|p| Vec2::new(p[0], p[1]))
                .collect();
            let uvs = mesh
                .uvs
                .as_ref()
                .map(|us| us.iter().map(|u| Vec2::from_array(*u)).collect());
            let gpu = kiss3d::resource::GpuMesh2d::new(coords, mesh.indices, uvs, false);
            scene.add_mesh(std::rc::Rc::new(std::cell::RefCell::new(gpu)), Vec2::ONE)
        }
        // A sprite is a unit quad the caller scales, because its size comes
        // from the image and changes without rebuilding the node.
        Shape2d::Sprite { .. } => scene.add_rectangle(1.0, 1.0),
        // Built by `build_polyline_node` and `build_polygon_node`, which also
        // hand back the pieces and the palette.
        Shape2d::Polyline { .. } | Shape2d::Polygon => return None,
    })
}

/// A polyline stroked into one outline with its joins and caps, cut into
/// bands along it when a gradient needs somewhere to change colour. The
/// points come from the same mesh asset physics reads, flattened to xy.
pub(crate) fn build_polyline_node(
    app: &App,
    scene: &mut SceneNode2d,
    renderable: &Renderable2d,
    stroke: &balaur_geometry::stroke::Stroke,
) -> Option<(SceneNode2d, Vec<(SceneNode2d, f32)>)> {
    let points = match renderable
        .line
        .as_ref()
        .filter(|style| !style.points.is_empty())
    {
        Some(style) => style.points.iter().map(|&[x, y]| Vec2::new(x, y)).collect(),
        None => polyline_points(app, renderable.polyline.as_deref(), false),
    };
    if points.len() < 2 {
        return None;
    }
    let style = renderable.line.as_ref();
    let texture = renderable.texture.as_str();
    let gradient = style.filter(|s| s.gradient.is_some());
    let bands = gradient.map_or(1, |s| s.gradient_steps);
    let mut group = scene.add_group();
    let mut pieces = Vec::new();
    for piece in balaur_geometry::stroke::stroke(&points, stroke, bands) {
        let mesh =
            kiss3d::resource::GpuMesh2d::new(piece.coords, piece.faces, Some(piece.uvs), false);
        let mut node = group.add_mesh(std::rc::Rc::new(std::cell::RefCell::new(mesh)), Vec2::ONE);
        if !texture.is_empty() {
            crate::texture::attach_texture_2d(&app.engine, &mut node, texture);
        }
        pieces.push((node, piece.along));
    }
    Some((group, pieces))
}

/// A polygon's kiss3d node and, when its mesh carries a skin, the palette
/// handle the frame writes joint matrices into. `None` with nothing to draw.
/// The joint matrices a skinned polygon deforms by this frame, resolved
/// from the rig it names. A path that resolves to nothing is logged at
/// debug and the polygon draws rigid, the same as a clip track that targets
/// no node.
pub(crate) fn polygon_palette(
    world: &balaur_core::hecs::World,
    entity: Entity,
    polygon: &crate::PolygonMesh,
) -> Vec<glamx::Mat3> {
    let Some(skin) = polygon.skin.as_ref() else {
        return Vec::new();
    };
    let rig = if polygon.skeleton.is_empty() {
        Some(entity)
    } else {
        balaur_core::scene::find_node(world, entity, &polygon.skeleton)
    };
    let Some(rig) = rig else {
        tracing::debug!(
            skeleton = polygon.skeleton,
            "polygon rig path names no node"
        );
        return vec![glamx::Mat3::IDENTITY; skin.bones.len()];
    };
    let bones: Vec<Option<Entity>> = skin
        .bones
        .iter()
        .map(|path| {
            let bone = balaur_core::scene::find_node(world, rig, path);
            if bone.is_none() {
                tracing::debug!(bone = path, "polygon skin names a bone that is not there");
            }
            bone
        })
        .collect();
    skeleton::joint_matrices_2d(world, entity, rig, &bones)
}

/// A `path2d` asset sampled into points, or `None` when the reference names
/// no path -- which is a mesh reference and not a mistake.
fn sampled_path(app: &App, reference: &str) -> Option<Vec<Vec2>> {
    let path =
        balaur_core::assets::load_typed::<balaur_geometry::path::Path2d>(&app.engine, reference)
            .ok()?;
    match path.sample(balaur_geometry::path::TOLERANCE) {
        Ok(points) => Some(points.into_iter().map(|p| Vec2::new(p.x, p.y)).collect()),
        Err(err) => {
            tracing::error!("path '{reference}': {err:#}");
            Some(Vec::new())
        }
    }
}

/// A `mesh` asset's vertices, flattened to xy. `None` when it will not load,
/// which is logged rather than fatal.
fn mesh_points(app: &App, reference: &str) -> Option<Vec<Vec2>> {
    let loaded =
        balaur_core::assets::load_typed::<balaur_geometry::mesh::MeshData>(&app.engine, reference)
            .and_then(|definition| balaur_geometry::mesh::load_from(&app.engine, &definition));
    match loaded {
        Ok(data) => Some(
            data.positions
                .iter()
                .map(|p| Vec2::new(p[0], p[1]))
                .collect(),
        ),
        Err(err) => {
            tracing::error!("polyline '{reference}': {err:#}");
            None
        }
    }
}

/// A polyline's points from the `path2d` or `mesh` asset it names, flattened
/// to xy. Empty when neither loads, which the caller treats as nothing to draw.
fn polyline_points(app: &App, reference: Option<&str>, closed: bool) -> Vec<Vec2> {
    let Some(reference) = reference.filter(|r| !r.is_empty()) else {
        return Vec::new();
    };
    // A `path2d` first: a stroked curve names one, and a traced outline names
    // a mesh. Both end as the same chain of points.
    let Some(mut points) = sampled_path(app, reference).or_else(|| mesh_points(app, reference))
    else {
        return Vec::new();
    };
    // A closed chain repeats its first point rather than carrying a flag: the
    // renderer draws segments, and the join is just one more of them.
    if closed && points.len() > 2 {
        points.push(points[0]);
    }
    points
}
