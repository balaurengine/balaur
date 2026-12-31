//! A `camera2d` drawn into a `view` widget: the camera's `view` names the
//! widget, and each frame the 2D scene is rendered from the camera into an
//! offscreen texture the size of the widget's box, which the widget layer
//! draws where the layout put the widget, under whatever is laid over it.
//! Rendered after the frame's step and before it is presented, so the
//! picture is this frame's. A camera naming a `subtree` draws that alone:
//! the scene's other nodes are hidden for its picture, as a drop shadow's.

use std::collections::HashMap;

use balaur_core::App;
use balaur_core::hecs::{Entity, World};
use balaur_core::scene::{self, GlobalTransform};
use glamx::{Mat3, Vec2, Vec3};
use kiss3d::event::WindowEvent;
use kiss3d::scene::SceneNode2d;
use kiss3d::window::{Canvas, OffscreenSurface, Window};

use crate::camera::Camera2d;
use crate::sync_2d::Placed;

/// A view's camera: where it looks and how many physical pixels a unit
/// takes, over a surface of a known size rather than the window's.
struct ViewCamera {
    view: Mat3,
    proj: Mat3,
}

impl ViewCamera {
    fn new(center: Vec2, zoom: f32, size: (u32, u32)) -> Self {
        Self {
            view: Mat3::from_cols(
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
                Vec3::new(-center.x, -center.y, 1.0),
            ),
            proj: Mat3::from_cols(
                Vec3::new(2.0 * zoom / size.0 as f32, 0.0, 0.0),
                Vec3::new(0.0, 2.0 * zoom / size.1 as f32, 0.0),
                Vec3::new(0.0, 0.0, 1.0),
            ),
        }
    }
}

impl kiss3d::camera::Camera2d for ViewCamera {
    fn handle_event(&mut self, _canvas: &Canvas, _event: &WindowEvent) {}
    fn update(&mut self, _canvas: &Canvas) {}
    fn view_transform_pair(&self) -> (Mat3, Mat3) {
        (self.view, self.proj)
    }
    fn unproject(&self, window_coord: Vec2, size: Vec2) -> Vec2 {
        let ndc = Vec2::new(
            2.0 * window_coord.x / size.x - 1.0,
            1.0 - 2.0 * window_coord.y / size.y,
        );
        let world = ndc / Vec2::new(self.proj.col(0)[0], self.proj.col(1)[1]);
        world - Vec2::new(self.view.col(2)[0], self.view.col(2)[1])
    }
}

/// One view's surface and the texture the widget layer draws it by.
struct Surface {
    surface: OffscreenSurface,
    texture: egui::TextureId,
    widget: Entity,
    size: (u32, u32),
}

/// Every camera drawing into a view, by its node, and the textures let go
/// last frame. A texture is freed a frame after it is let go: the widget
/// layer built this frame's shapes with the one it was told before, and
/// egui paints them after the views render.
#[derive(Default)]
pub(crate) struct Views {
    held: HashMap<Entity, Surface>,
    retired: Vec<egui::TextureId>,
    /// The scene's nodes each camera naming a `subtree` draws, from this
    /// frame's 2D order.
    members: HashMap<Entity, Vec<SceneNode2d>>,
}

/// A camera that draws into a view: its node, the widget, where it looks
/// and its zoom in logical pixels a unit and whether that counts the
/// display's scale.
struct Wanted {
    camera: Entity,
    widget: Entity,
    center: Vec2,
    zoom: f32,
    hidpi: bool,
}

fn wanted(app: &App) -> Vec<Wanted> {
    let world = app.engine.world();
    let mut out = Vec::new();
    for (camera, cam, global) in &mut world.query::<(Entity, &Camera2d, &GlobalTransform)>() {
        if cam.view.is_empty() || !cam.current {
            continue;
        }
        let Some(widget) = scene::find_node(&world, camera, &cam.view) else {
            continue;
        };
        out.push(Wanted {
            camera,
            widget,
            center: Vec2::new(global.position.x, global.position.y),
            zoom: cam.pixels_per_unit.max(crate::camera::MIN_ZOOM_2D),
            hidpi: cam.hidpi,
        });
    }
    out
}

impl Views {
    /// Which of the order's nodes each view's camera naming a `subtree`
    /// draws: every one at or under that node.
    pub(crate) fn members(
        &mut self,
        world: &World,
        order: &[Placed],
        node_of: impl Fn(&Placed) -> Option<SceneNode2d>,
    ) {
        self.members.clear();
        for (camera, cam) in &mut world.query::<(Entity, &Camera2d)>() {
            if cam.view.is_empty() || cam.subtree.is_empty() || !cam.current {
                continue;
            }
            let Some(root) = scene::find_node(world, camera, &cam.subtree) else {
                continue;
            };
            let drawn = order
                .iter()
                .filter(|placed| match **placed {
                    Placed::Node(entity) | Placed::Shadow(entity) => {
                        scene::is_within(world, entity, root)
                    }
                    Placed::Layer(_) | Placed::Composite => false,
                })
                .filter_map(&node_of)
                .collect();
            self.members.insert(camera, drawn);
        }
    }

    /// Render each view's camera into its widget's box, as the layout last
    /// put it, each shadow drawn as that camera sees it first; a view whose
    /// widget is not drawn, or whose camera is gone, lets its surface go.
    pub(crate) async fn render(
        &mut self,
        app: &App,
        window: &mut Window,
        scene_2d: &mut SceneNode2d,
        shadows: &mut crate::shadow_pass::Shadows,
    ) {
        for texture in self.retired.drain(..) {
            window.unregister_egui_texture(texture);
        }
        let wanted = wanted(app);
        let gone: Vec<Entity> = self
            .held
            .keys()
            .filter(|camera| !wanted.iter().any(|w| w.camera == **camera))
            .copied()
            .collect();
        for camera in gone {
            if let Some(old) = self.held.remove(&camera) {
                self.retired.push(old.texture);
                balaur_ui::set_view_texture(&app.engine, old.widget, None);
            }
        }
        // Design pixels to the window's own.
        let scale = window.egui_pixels_per_point();
        for want in wanted {
            let size = balaur_ui::widget_rect(want.widget).map(|rect| {
                (
                    (rect.width() * scale).round().max(0.0) as u32,
                    (rect.height() * scale).round().max(0.0) as u32,
                )
            });
            let Some(size) = size.filter(|(w, h)| *w > 0 && *h > 0) else {
                if let Some(old) = self.held.remove(&want.camera) {
                    self.retired.push(old.texture);
                    balaur_ui::set_view_texture(&app.engine, old.widget, None);
                }
                continue;
            };
            let held = match self.held.entry(want.camera) {
                std::collections::hash_map::Entry::Occupied(held) => held.into_mut(),
                std::collections::hash_map::Entry::Vacant(free) => {
                    let mut surface = OffscreenSurface::new(size.0, size.1).await;
                    surface.set_background_color(kiss3d::color::Color::new(0.0, 0.0, 0.0, 0.0));
                    // The widget layer samples the output itself; nothing reads
                    // a view's frame back.
                    surface.window_mut().set_readback_on_ask(true);
                    let texture =
                        window.register_egui_texture(&surface.output_view(), wgpu_filter());
                    free.insert(Surface {
                        surface,
                        texture,
                        widget: want.widget,
                        size,
                    })
                }
            };
            if held.size != size {
                held.surface.resize(size.0, size.1);
                self.retired.push(held.texture);
                held.texture =
                    window.register_egui_texture(&held.surface.output_view(), wgpu_filter());
                held.size = size;
            }
            held.widget = want.widget;
            let zoom = if want.hidpi {
                want.zoom * scale
            } else {
                want.zoom
            };
            // The window's finish, so a view shows the colours the window
            // would: no tonemap unless the scene's `environment` asks for one.
            *held.surface.window_mut().hdr_settings_mut() = *window.hdr_settings();
            let mut camera = ViewCamera::new(want.center, zoom, size);
            let target = crate::shadow_pass::Target::View(want.camera);
            shadows
                .draw_for(target, (camera.view, camera.proj), size, scene_2d)
                .await;
            let hidden = self
                .members
                .get(&want.camera)
                .map(|members| crate::shadow_pass::hide_all_but(scene_2d, members));
            held.surface.render_2d(scene_2d, &mut camera).await;
            for mut node in hidden.into_iter().flatten() {
                node.set_visible(true);
            }
            balaur_ui::set_view_texture(&app.engine, want.widget, Some(held.texture));
        }
    }
}

/// The world point `camera` shows at `at`, in the window's design pixels,
/// as its view draws it in the box the layout gave it, moved, scaled or
/// turned as it and what holds it are drawn: `None` while it is not current
/// or names no view that is drawn.
#[must_use]
pub fn view_point(eng: &balaur_core::Engine, camera: Entity, at: [f32; 2]) -> Option<[f32; 2]> {
    let world = eng.world();
    let cam = world.get::<&Camera2d>(camera).ok()?;
    if cam.view.is_empty() || !cam.current {
        return None;
    }
    let widget = scene::find_node(&world, camera, &cam.view)?;
    let rect = balaur_ui::widget_rect(widget)?;
    let at = balaur_ui::view_point_in(widget, at)?;
    let center = world.get::<&GlobalTransform>(camera).ok()?.position;
    let zoom = design_zoom(&cam, balaur_core::facts::device(eng).ui_scale);
    let mid = rect.center();
    Some([
        center.x + (at[0] - mid.x) / zoom,
        center.y - (at[1] - mid.y) / zoom,
    ])
}

/// Where `camera` draws the world point `point` into its view, in the
/// window's design pixels, moved as the view and what holds it are drawn,
/// and the view: `None` while it is not current or names no view that is
/// drawn. The inverse of [`view_point`].
fn drawn_point(
    eng: &balaur_core::Engine,
    camera: Entity,
    point: Vec2,
) -> Option<([f32; 2], Entity)> {
    let world = eng.world();
    let cam = world.get::<&Camera2d>(camera).ok()?;
    if cam.view.is_empty() || !cam.current {
        return None;
    }
    let widget = scene::find_node(&world, camera, &cam.view)?;
    let mid = balaur_ui::widget_rect(widget)?.center();
    let center = world.get::<&GlobalTransform>(camera).ok()?.position;
    let zoom = design_zoom(&cam, balaur_core::facts::device(eng).ui_scale);
    let at = [
        mid.x + (point.x - center.x) * zoom,
        mid.y - (point.y - center.y) * zoom,
    ];
    Some((balaur_ui::view_point_drawn(widget, at), widget))
}

/// Hand the widget layer each `widget_pin`ned root's point this frame: where
/// its camera draws its node. Before the pass, so the root is drawn there
/// the frame the node moves.
pub(crate) fn place_pins(eng: &balaur_core::Engine) {
    let held: Vec<(Entity, Entity, Entity)> = {
        let world = eng.world();
        world
            .query::<(Entity, &balaur_ui::WidgetPin)>()
            .iter()
            .filter_map(|(root, pin)| {
                let node = scene::find_node(&world, root, &pin.node)?;
                let camera = scene::find_node(&world, root, &pin.camera)?;
                Some((root, node, camera))
            })
            .collect()
    };
    let pins: Vec<_> = held
        .into_iter()
        .filter_map(|(root, node, camera)| {
            let position = eng.world().get::<&GlobalTransform>(node).ok()?.position;
            let (at, view) = drawn_point(eng, camera, Vec2::new(position.x, position.y))?;
            Some((root, at, view))
        })
        .collect();
    balaur_ui::set_pins(eng, pins);
}

/// The camera's pixels a world unit takes this frame ([`crate::ScreenZoom2d`]):
/// a camera drawing into a `view` that is drawn, in the view's design pixels,
/// else the window's 2D camera, `window_zoom` logical pixels. A camera naming
/// a `subtree` holds that subtree's sizes, the rest are one zoom's: where the
/// window and a view both draw the scene, a held size is the view's. A move
/// lays out again every line whose width is held.
pub(crate) fn follow_screen_zoom(app: &App, window: &Window, window_zoom: f32) {
    let scale = window.egui_pixels_per_point();
    let zoom = {
        let world = app.engine.world();
        let mut drawn = world.query::<(Entity, &Camera2d)>();
        let mut cameras: Vec<_> = drawn
            .iter()
            .filter(|(camera, cam)| {
                cam.current
                    && !cam.view.is_empty()
                    && scene::find_node(&world, *camera, &cam.view)
                        .and_then(balaur_ui::widget_rect)
                        .is_some_and(|rect| rect.area() > 0.0)
            })
            .collect();
        // Of several drawing the same nodes, the camera with the lowest id,
        // so the choice is the same every frame.
        cameras.sort_by_key(|(camera, _)| std::cmp::Reverse(camera.id()));
        let mut zoom = crate::ScreenZoom2d {
            scene: window_zoom,
            ..Default::default()
        };
        for (camera, cam) in cameras {
            let here = design_zoom(cam, scale);
            if cam.subtree.is_empty() {
                zoom.scene = here;
            } else if let Some(root) = scene::find_node(&world, camera, &cam.subtree) {
                zoom.subtrees.insert(root, here);
            }
        }
        zoom
    };
    let Some(held) = app.engine.try_resource::<crate::ScreenZoom2d>() else {
        return;
    };
    if *held.borrow() != zoom {
        *held.borrow_mut() = zoom;
        crate::shape::lay_out_lines_on_screen(&app.engine);
    }
}

/// A view camera's design pixels a unit: its logical ones, or its window
/// pixels over `ui_scale` where it does not count the display's scale.
fn design_zoom(cam: &Camera2d, ui_scale: f32) -> f32 {
    let zoom = cam.pixels_per_unit.max(crate::camera::MIN_ZOOM_2D);
    if cam.hidpi {
        zoom
    } else {
        zoom / ui_scale.max(f32::EPSILON)
    }
}

fn wgpu_filter() -> kiss3d::wgpu::FilterMode {
    kiss3d::wgpu::FilterMode::Linear
}
