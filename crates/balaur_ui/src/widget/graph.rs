//! The `graph` kind: its children as boxes on a canvas that pans and zooms,
//! each with ports on its sides, and `links` between them that a drag from
//! one port to another makes. `egui-snarl` draws the canvas, moves the boxes
//! and drags the wires; the graph itself lives in the scene, in
//! `widget_graph` and each child's `widget_child`, so undo and replay see it.

use balaur_core::components::derived::{Component, Record};
use balaur_core::hecs::Entity;
use balaur_script::Value;
use egui::emath::TSTransform;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};
use egui_snarl::ui::{
    NodeLayout, PinWireInfo, SnarlPin, SnarlStyle, SnarlViewer, SnarlWidget, WireStyle,
};
use egui_snarl::{InPin, InPinId, NodeId, OutPin, OutPinId, Snarl};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::vocabulary::keys::graph as g;
use crate::vocabulary::words as w;
use crate::widget::beside::{Beside, egui, puts};
use crate::widget::layer::{Edit, Painting};
use crate::widget::paint::{Brush, Lent};

/// What a `graph` emits when a drag joins an output port to an input port,
/// and when a link is taken off a port, with `{ from, output, to, input }`.
pub(crate) const LINKED_EVENT: &str = "linked";
pub(crate) const UNLINKED_EVENT: &str = "unlinked";
/// What a `graph` emits once a drag that moved one of its children is let
/// go, with `{ node, at }`: the child's name and where it sits now.
pub(crate) const NODE_MOVED_EVENT: &str = "node_moved";
/// What a `graph` emits when one of its children is clicked, with its name,
/// and when a link is, with its place in `links`.
pub(crate) const NODE_PICKED_EVENT: &str = "node_picked";
pub(crate) const LINK_PICKED_EVENT: &str = "link_picked";

/// How far a click may land from a link and still pick it, in design pixels.
const LINK_REACH: f32 = 6.0;
const ARROW_LENGTH: f32 = 10.0;
const PORT_SIZE: f32 = 8.0;
const MARKER_RADIUS: f32 = 5.0;
const ZOOM_RANGE: (f32, f32) = (0.25, 4.0);
/// How far a link runs beside the line between its boxes' middles.
const LANE: f32 = 6.0;
/// Where a graph keeps the children its drag still holds, beside its view.
const MOVING: &str = "moving";

/// One link of a `graph`, from a child's output port to another's input port.
#[derive(Clone, Debug, PartialEq, Record)]
pub(crate) struct GraphLink {
    /// The child the link leaves, by its name
    pub(crate) from: SmolStr,
    /// The output port it leaves, counting from 0
    #[property(min = 0)]
    pub(crate) output: i64,
    /// The child the link enters, by its name
    pub(crate) to: SmolStr,
    /// The input port it enters, counting from 0
    #[property(min = 0)]
    pub(crate) input: i64,
    /// What the link says at its middle, as a state machine's condition and blend time
    pub(crate) text: SmolStr,
    /// The theme role it is drawn in: its `stroke` is the line, its `text_color` and `fill` the words and the plate under them
    pub(crate) role: SmolStr,
    /// How far along the link a marker sits, 0 where it leaves to 1 where it enters, the part behind the marker drawn bolder; below zero draws none
    #[property(default = -1.0, min = -1.0, max = 1.0)]
    pub(crate) progress: f32,
}

/// The rows a `graph` reads: its links and where its view is.
#[derive(Clone, PartialEq, Component)]
#[component(name = "widget_graph")]
pub(crate) struct WidgetGraph {
    /// The links a `graph` draws between its children, an arrow from one's output port to another's input port. A drag from a port to a port adds one and says `linked`; a right click on a port takes its links off and says `unlinked`
    pub(crate) links: Vec<GraphLink>,
    /// Where a `graph`'s view has moved its children, in design pixels: written as the reader drags the canvas
    pub(crate) pan: [f32; 2],
    /// How large a `graph` draws its children, 1 at their own size, from 0.25 to 4: written as the reader zooms with the wheel held with Ctrl or pinches
    #[property(default = 1.0, min = 0.25, max = 4.0)]
    pub(crate) zoom: f32,
    /// The link drawn picked, by its place in `links`; below zero picks none. A click on a link writes it and says `link_picked`
    #[property(default = -1, min = -1)]
    pub(crate) picked_link: i64,
}

impl Beside for WidgetGraph {
    fn reads(kind: &str) -> bool {
        kind == w::GRAPH
    }

    puts! { held, widget;
        links => egui(widget).links.clone_from(&held.links);
        pan => egui(widget).pan = held.pan;
        zoom => egui(widget).zoom = held.zoom;
        picked_link => egui(widget).picked_link = held.picked_link;
    }
}

/// A link as an edit carries it: which port of which child to which.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Wire {
    pub(crate) from: String,
    pub(crate) output: usize,
    pub(crate) to: String,
    pub(crate) input: usize,
}

impl Wire {
    pub(crate) fn said(&self) -> Value {
        let count = |n: usize| Value::Int(i64::try_from(n).unwrap_or(i64::MAX));
        Value::Map(vec![
            (g::FROM.into(), Value::Str(self.from.clone())),
            (g::OUTPUT.into(), count(self.output)),
            (g::TO.into(), Value::Str(self.to.clone())),
            (g::INPUT.into(), count(self.input)),
        ])
    }

    fn is(&self, link: &GraphLink) -> bool {
        link.from == self.from.as_str()
            && link.to == self.to.as_str()
            && usize::try_from(link.output).ok() == Some(self.output)
            && usize::try_from(link.input).ok() == Some(self.input)
    }
}

/// The links once a drag added `wire`, unless one already joins those ports.
pub(crate) fn linked(links: &mut Vec<GraphLink>, wire: &Wire) {
    if !links.iter().any(|link| wire.is(link)) {
        links.push(GraphLink {
            from: wire.from.as_str().into(),
            output: i64::try_from(wire.output).unwrap_or(0),
            to: wire.to.as_str().into(),
            input: i64::try_from(wire.input).unwrap_or(0),
            text: SmolStr::default(),
            role: SmolStr::default(),
            progress: -1.0,
        });
    }
}

pub(crate) fn unlinked(links: &mut Vec<GraphLink>, wire: &Wire) {
    links.retain(|link| !wire.is(link));
}

/// What a moved child says once its drag is let go.
pub(crate) fn moved_said(node: &str, at: [f32; 2]) -> Value {
    Value::Map(vec![
        (g::NODE.into(), Value::Str(node.to_owned())),
        (g::AT.into(), Value::Vec2(at)),
    ])
}

/// A port: a dot on the child's edge, and the line a drag from it pulls.
struct Port {
    fill: Color32,
}

impl SnarlPin for Port {
    fn draw(
        self,
        _snarl_style: &SnarlStyle,
        _style: &egui::Style,
        rect: Rect,
        painter: &Lent,
    ) -> PinWireInfo {
        let middle = rect.center();
        Brush::lent(painter).disc(middle, rect.width() / 2.0, self.fill);
        PinWireInfo {
            color: self.fill,
            style: WireStyle::Line,
        }
    }
}

/// What the canvas reports of one pass, for the edits made once it is drawn.
#[derive(Default)]
struct Heard {
    linked: Vec<(OutPinId, InPinId)>,
    unlinked: Vec<(OutPinId, InPinId)>,
    picked: Option<usize>,
    activated: Option<usize>,
    /// Each child's box on the canvas, by its place in the graph.
    boxes: FxHashMap<usize, Rect>,
    to_global: TSTransform,
}

struct Viewer<'p, 'a> {
    at: &'p mut Painting<'a>,
    /// Each child's place in the arena, by its place in the graph.
    children: Vec<usize>,
    /// Each child's size, measured before the canvas lays it out.
    sizes: Vec<Vec2>,
    /// Each link as the canvas's ports name it: a right click on a port
    /// takes off the ones it holds.
    wires: Vec<(OutPinId, InPinId)>,
    port_fill: Color32,
    /// The view the scene asks for, and whether it differs from the last one
    /// the canvas was handed, which is when it is handed this one.
    asked: TSTransform,
    hand: bool,
    heard: Heard,
}

impl Viewer<'_, '_> {
    fn port(&self) -> Port {
        Port {
            fill: self.port_fill,
        }
    }

    fn child(&self, node: NodeId) -> usize {
        self.children[node.0]
    }
}

impl SnarlViewer<usize> for Viewer<'_, '_> {
    fn title(&mut self, node: &usize) -> String {
        self.at.arena[*node].widget.text.to_string()
    }

    fn node_frame(
        &mut self,
        _default: egui::Frame,
        _node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        _snarl: &Snarl<usize>,
    ) -> egui::Frame {
        egui::Frame::NONE
    }

    fn header_frame(
        &mut self,
        _default: egui::Frame,
        _node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        _snarl: &Snarl<usize>,
    ) -> egui::Frame {
        egui::Frame::NONE
    }

    /// The child draws its own caption, in its body.
    fn show_header(
        &mut self,
        _node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        _ui: &mut egui::Ui,
        _snarl: &mut Snarl<usize>,
    ) {
    }

    /// One row of ports as tall as the child, so a lone port sits at its
    /// middle.
    fn node_layout(
        &mut self,
        _default: NodeLayout,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        _snarl: &Snarl<usize>,
    ) -> NodeLayout {
        let mut layout = NodeLayout::coil();
        layout.min_pin_row_height = self.sizes[node.0].y;
        layout
    }

    fn inputs(&mut self, node: &usize) -> usize {
        self.at.arena[*node].widget.egui.inputs
    }

    fn show_input(
        &mut self,
        _pin: &InPin,
        _ui: &mut egui::Ui,
        _snarl: &mut Snarl<usize>,
    ) -> impl SnarlPin + 'static {
        self.port()
    }

    fn outputs(&mut self, node: &usize) -> usize {
        self.at.arena[*node].widget.egui.outputs
    }

    fn show_output(
        &mut self,
        _pin: &OutPin,
        _ui: &mut egui::Ui,
        _snarl: &mut Snarl<usize>,
    ) -> impl SnarlPin + 'static {
        self.port()
    }

    fn has_body(&mut self, _node: &usize) -> bool {
        true
    }

    /// The child itself, laid out in the size it measured.
    fn show_body(
        &mut self,
        node: NodeId,
        _inputs: &[InPin],
        _outputs: &[OutPin],
        ui: &mut egui::Ui,
        _snarl: &mut Snarl<usize>,
    ) {
        let child = self.child(node);
        let (rect, _) = ui.allocate_exact_size(self.sizes[node.0], Sense::hover());
        let space = crate::widget::taffy::Room::fixed(rect);
        let solved = crate::widget::taffy::solve_subtree(
            self.at.eng,
            self.at.arena,
            child,
            ui,
            &self.at.theme,
            &space,
            self.at.deep(child),
        );
        let held = std::mem::replace(&mut self.at.rects, solved);
        crate::widget::kinds::place_child(ui, self.at, child, rect, rect.size());
        self.at.rects = held;
    }

    /// A click on a child picks it and a second opens it; the drag beneath
    /// stays the canvas's, which moves the child.
    fn final_node_rect(
        &mut self,
        node: NodeId,
        rect: Rect,
        ui: &mut egui::Ui,
        _snarl: &mut Snarl<usize>,
    ) {
        self.heard.boxes.insert(node.0, rect);
        let entity = self.at.arena[self.child(node)].entity;
        let id = crate::widget::layer::sensor_id(ui, "balaur-graph-node", entity);
        let response = ui.interact(rect, id, Sense::click());
        if response.double_clicked() {
            self.heard.activated = Some(node.0);
        } else if response.clicked() {
            self.heard.picked = Some(node.0);
        }
    }

    fn connect(&mut self, from: &OutPin, to: &InPin, _snarl: &mut Snarl<usize>) {
        // The canvas holds no wire: `links` are drawn box to box instead.
        if from.id.node != to.id.node {
            self.heard.linked.push((from.id, to.id));
        }
    }

    fn drop_outputs(&mut self, pin: &OutPin, _snarl: &mut Snarl<usize>) {
        let held = self.wires.iter().filter(|(from, _)| *from == pin.id);
        self.heard.unlinked.extend(held);
    }

    fn drop_inputs(&mut self, pin: &InPin, _snarl: &mut Snarl<usize>) {
        let held = self.wires.iter().filter(|(_, to)| *to == pin.id);
        self.heard.unlinked.extend(held);
    }

    /// The scene's view where it changed since the canvas was last handed
    /// one, and otherwise wherever the reader has taken it.
    fn current_transform(&mut self, to_global: &mut TSTransform, _snarl: &mut Snarl<usize>) {
        if self.hand {
            *to_global = self.asked;
        }
        self.heard.to_global = *to_global;
    }
}

/// The view the scene asked for on the last pass, by the graph's node: a new
/// `pan` or `zoom` is handed to the canvas, and else the reader's own view
/// stands, written back until the scene holds it. A box the layout moved
/// takes its view with it.
#[derive(Clone, Copy, PartialEq)]
struct Handed {
    pan: [f32; 2],
    zoom: f32,
    origin: Pos2,
}

/// Children moved by the drag still held, by name, and where the drag has
/// them: kept across passes, since the scene takes each write a tick later.
#[derive(Clone, Default)]
struct Moving(Vec<(Entity, SmolStr, Pos2)>);

/// A `graph` across the box the layout gave it.
pub(crate) fn graph(ui: &mut egui::Ui, at: &mut Painting<'_>, index: usize) {
    let placed = &at.arena[index];
    let (entity, widget) = (placed.entity, &placed.widget);
    let style = at.style(index);
    let outer = framed(ui, widget, &style, at.assigned);
    // A hidden child is no box: a pooled one the script has no use for now.
    let children: Vec<usize> = placed
        .children
        .iter()
        .copied()
        .filter(|child| at.arena[*child].widget.visible)
        .collect();
    let options = std::sync::Arc::clone(&widget.egui);
    let sizes = sizes_of(ui, at, &children);
    let id = crate::widget::layer::sensor_id(ui, "balaur-graph", entity);
    let moving = ui
        .data(|d| d.get_temp::<Moving>(id.with(MOVING)))
        .unwrap_or_default();
    let (mut snarl, place) = canvas_of(at, &children, &moving);
    let asked = Handed {
        pan: options.pan,
        zoom: options.zoom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1),
        origin: outer.min,
    };
    let hand = ui.data(|d| d.get_temp::<Handed>(id)) != Some(asked);
    let ink = style
        .stroke
        .unwrap_or_else(|| ui.visuals().widgets.noninteractive.fg_stroke.color);
    let mut viewer = Viewer {
        at,
        children: children.clone(),
        sizes,
        wires: wires_of(&options.links, &place),
        port_fill: ink,
        asked: TSTransform::new(outer.min.to_vec2() + Vec2::from(asked.pan), asked.zoom),
        hand,
        heard: Heard::default(),
    };
    let mut canvas = ui.new_child(egui::UiBuilder::new().max_rect(outer));
    SnarlWidget::new()
        .id(id)
        .style(canvas_style())
        .min_size(outer.size())
        .max_size(outer.size())
        .show(&mut snarl, &mut viewer, &mut canvas);
    ui.allocate_rect(outer, Sense::hover());
    let Viewer { at, heard, .. } = viewer;
    let to_global = heard.to_global;
    let now = Handed {
        pan: (to_global.translation - outer.min.to_vec2()).into(),
        zoom: to_global.scaling,
        origin: outer.min,
    };
    ui.data_mut(|d| d.insert_temp(id, asked));
    if now != asked && !hand {
        at.edits.push((entity, Edit::GraphView(now.pan, now.zoom)));
    }
    let layer = egui::LayerId::new(ui.layer_id().order, id);
    let viewport = to_global.inverse() * outer.intersect(ui.clip_rect());
    let brush = Brush::layer(ui.ctx(), layer).within(viewport);
    let ends = |link: &GraphLink| -> Option<(Pos2, Pos2)> {
        let from = heard.boxes.get(&place.get(link.from.as_str())?.0)?;
        let to = heard.boxes.get(&place.get(link.to.as_str())?.0)?;
        between(*from, *to)
    };
    let font = at.look(index).font.clone();
    let mut plates = Vec::new();
    for (n, link) in options.links.iter().enumerate() {
        let Some((start, end)) = ends(link) else {
            continue;
        };
        let picked = usize::try_from(options.picked_link).ok() == Some(n);
        if let Some(plate) = draw_link(&brush, at, link, (start, end), (ink, &font), picked) {
            plates.push((n, plate));
        }
    }
    heard_into(at, entity, &heard, &place_names(at, &children));
    click_on_link(
        ui,
        at,
        entity,
        (outer, to_global),
        &heard,
        (&options.links, &plates),
        &ends,
    );
    moved(ui, at, (entity, id), &children, &snarl, moving);
}

/// The box the layout gave the graph, its frame painted under the canvas.
fn framed(
    ui: &egui::Ui,
    widget: &crate::widget::node::Widget,
    style: &crate::widget::theme::Style,
    assigned: Vec2,
) -> Rect {
    let size = crate::widget::arrange::solved_of(widget, style, assigned);
    let room = ui.max_rect();
    let outer = Rect::from_min_size(
        room.min,
        vec2(
            if size.x > 0.0 { size.x } else { room.width() },
            if size.y > 0.0 { size.y } else { room.height() },
        ),
    );
    if style.paints() {
        Brush::of(ui).add(crate::widget::frame::frame_shape(
            outer,
            egui::CornerRadius::same((style.radius.unwrap_or(0.0)) as u8),
            style.fill.unwrap_or(Color32::TRANSPARENT),
            style,
        ));
    }
    outer
}

/// Each child's own size, which its box on the canvas takes.
fn sizes_of(ui: &egui::Ui, at: &Painting<'_>, children: &[usize]) -> Vec<Vec2> {
    children
        .iter()
        .map(|child| {
            let mut measure = crate::widget::measure::Measure::new(at.eng, at.arena, ui);
            measure.of(*child, &at.theme)
        })
        .collect()
}

/// The children as the canvas's nodes, each where the scene or the drag
/// holding it puts it; and each node by name.
fn canvas_of<'a>(
    at: &Painting<'a>,
    children: &[usize],
    moving: &Moving,
) -> (Snarl<usize>, FxHashMap<&'a str, NodeId>) {
    let mut snarl = Snarl::new();
    let mut place: FxHashMap<&str, NodeId> = FxHashMap::default();
    for child in children {
        let held = &at.arena[*child];
        let [x, y] = held.widget.egui.graph_position;
        let dragged = moving.0.iter().find(|(entity, ..)| *entity == held.entity);
        let node = snarl.insert_node(dragged.map_or(pos2(x, y), |(.., at)| *at), *child);
        place.insert(held.name.as_str(), node);
    }
    (snarl, place)
}

/// The canvas as the graph draws it: no frame or selection of its own,
/// straight wires, and its zoom kept to [`ZOOM_RANGE`].
fn canvas_style() -> SnarlStyle {
    SnarlStyle {
        bg_frame: Some(egui::Frame::NONE),
        pin_size: Some(PORT_SIZE),
        header_drag_space: Some(Vec2::ZERO),
        collapsible: Some(false),
        min_scale: Some(ZOOM_RANGE.0),
        max_scale: Some(ZOOM_RANGE.1),
        centering: Some(false),
        wire_style: Some(WireStyle::Line),
        select_style: Some(egui_snarl::ui::SelectionStyle {
            margin: egui::Margin::ZERO,
            rounding: egui::CornerRadius::ZERO,
            fill: Color32::TRANSPARENT,
            stroke: Stroke::NONE,
        }),
        ..SnarlStyle::new()
    }
}

fn place_names(at: &Painting<'_>, children: &[usize]) -> Vec<SmolStr> {
    children
        .iter()
        // copy: a name is inline, and the edits outlive the arena they name.
        .map(|child| at.arena[*child].name.clone())
        .collect()
}

/// A link's arrow over the canvas's line: in its role's colour, with its
/// words at its middle on a plate and its marker where `progress` says.
fn draw_link(
    brush: &Brush,
    at: &Painting<'_>,
    link: &GraphLink,
    (start, end): (Pos2, Pos2),
    (pen, font): (Color32, &egui::FontId),
    picked: bool,
) -> Option<Rect> {
    let role = at.theme.resolved(w::GRAPH, &link.role);
    let color = role.stroke.unwrap_or(pen);
    let width = role.stroke_width.unwrap_or(1.0) * if picked { 2.5 } else { 1.0 };
    let along = (end - start).normalized();
    if along == Vec2::ZERO || !along.is_finite() {
        return None;
    }
    let tip = end;
    brush.segment([start, tip], Stroke::new(width, color));
    let back = tip - along * ARROW_LENGTH;
    let side = along.rot90() * (ARROW_LENGTH / 2.0);
    brush.polygon(vec![tip, back + side, back - side], color);
    if link.progress >= 0.0 {
        let reached = start + (tip - start) * link.progress.min(1.0);
        brush.segment([start, reached], Stroke::new(width * 2.5, color));
        brush.disc(reached, MARKER_RADIUS, color);
    }
    if link.text.is_empty() {
        return None;
    }
    let words = role.text_color.unwrap_or(pen);
    let galley = brush.line_of(link.text.to_string(), font.clone(), words);
    // On the link's own side, so the words of a link each way stay apart.
    let beside = along.rot90() * (galley.size().y / 2.0 + PORT_SIZE);
    let middle = start + (tip - start) * 0.5 + beside;
    let plate = Rect::from_center_size(middle, galley.size()).expand(PORT_SIZE / 2.0);
    if let Some(fill) = role.fill {
        brush.fill(plate, role.radius.unwrap_or(0.0), fill);
    }
    brush.galley(plate.min + Vec2::splat(PORT_SIZE / 2.0), galley, words);
    Some(plate)
}

/// A link's line from one box's edge to the other's, beside the line between
/// their middles, so a link each way between two boxes runs apart.
fn between(from: Rect, to: Rect) -> Option<(Pos2, Pos2)> {
    let along = (to.center() - from.center()).normalized();
    if along == Vec2::ZERO || !along.is_finite() {
        return None;
    }
    let exit = |rect: Rect| {
        let half = rect.size() / 2.0;
        let across = if along.x.abs() > f32::EPSILON {
            half.x / along.x.abs()
        } else {
            f32::INFINITY
        };
        let down = if along.y.abs() > f32::EPSILON {
            half.y / along.y.abs()
        } else {
            f32::INFINITY
        };
        across.min(down)
    };
    let side = along.rot90() * LANE;
    Some((
        from.center() + side + along * exit(from),
        to.center() + side - along * exit(to),
    ))
}

/// Each link of the scene's `links` as the ports it joins.
fn wires_of(links: &[GraphLink], place: &FxHashMap<&str, NodeId>) -> Vec<(OutPinId, InPinId)> {
    links
        .iter()
        .filter_map(|link| {
            let output = usize::try_from(link.output).ok()?;
            let input = usize::try_from(link.input).ok()?;
            Some((
                OutPinId {
                    node: *place.get(link.from.as_str())?,
                    output,
                },
                InPinId {
                    node: *place.get(link.to.as_str())?,
                    input,
                },
            ))
        })
        .collect()
}

/// What the canvas heard, as the graph's edits: links joined and taken off,
/// and a child picked or opened.
fn heard_into(at: &mut Painting<'_>, entity: Entity, heard: &Heard, names: &[SmolStr]) {
    let wire = |(from, to): &(OutPinId, InPinId)| Wire {
        from: names[from.node.0].to_string(),
        output: from.output,
        to: names[to.node.0].to_string(),
        input: to.input,
    };
    for pair in &heard.linked {
        at.edits.push((entity, Edit::Linked(wire(pair))));
    }
    for pair in &heard.unlinked {
        at.edits.push((entity, Edit::Unlinked(wire(pair))));
    }
    if let Some(node) = heard.activated {
        at.edits
            .push((entity, Edit::Activated(names[node].to_string())));
    } else if let Some(node) = heard.picked {
        at.edits
            .push((entity, Edit::NodePicked(names[node].to_string())));
    }
}

/// A click on the canvas off every child, near a link, picks the link.
fn click_on_link(
    ui: &egui::Ui,
    at: &mut Painting<'_>,
    entity: Entity,
    (outer, to_global): (Rect, TSTransform),
    heard: &Heard,
    (links, plates): (&[GraphLink], &[(usize, Rect)]),
    ends: &dyn Fn(&GraphLink) -> Option<(Pos2, Pos2)>,
) {
    let clicked = ui.input(|i| {
        i.pointer
            .primary_clicked()
            .then(|| i.pointer.interact_pos())
            .flatten()
    });
    let Some(point) = clicked.filter(|point| outer.contains(*point)) else {
        return;
    };
    if heard.picked.is_some() || heard.activated.is_some() {
        return;
    }
    let point = to_global.inverse() * point;
    if heard.boxes.values().any(|rect| rect.contains(point)) {
        return;
    }
    let reach = LINK_REACH / to_global.scaling;
    let on_words = plates.iter().find(|(_, plate)| plate.contains(point));
    let nearest = on_words.map(|(n, _)| (*n, 0.0)).or_else(|| {
        links
            .iter()
            .enumerate()
            .filter_map(|(n, link)| {
                let (start, end) = ends(link)?;
                Some((n, distance_to_segment(point, start, end)))
            })
            .filter(|(_, distance)| *distance <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
    });
    if let Some((n, _)) = nearest {
        at.edits.push((
            entity,
            Edit::LinkPicked(i64::try_from(n).unwrap_or(i64::MAX)),
        ));
    }
}

fn distance_to_segment(point: Pos2, start: Pos2, end: Pos2) -> f32 {
    let span = end - start;
    let length = span.length_sq();
    if length <= f32::EPSILON {
        return point.distance(start);
    }
    let t = ((point - start).dot(span) / length).clamp(0.0, 1.0);
    point.distance(start + span * t)
}

/// A child the canvas moved is written where it now sits, as it moves; the
/// graph says `node_moved` for each once the drag is let go.
fn moved(
    ui: &egui::Ui,
    at: &mut Painting<'_>,
    (graph, id): (Entity, egui::Id),
    children: &[usize],
    snarl: &Snarl<usize>,
    mut moving: Moving,
) {
    let key = id.with(MOVING);
    for (place, child) in children.iter().enumerate() {
        let Some(info) = snarl.get_node_info(NodeId(place)) else {
            continue;
        };
        let held = &at.arena[*child];
        let now = [info.pos.x, info.pos.y];
        #[allow(clippy::float_cmp, reason = "any move at all is the drag's, to write")]
        let moved = now != held.widget.egui.graph_position;
        if moved {
            at.edits.push((held.entity, Edit::GraphPlaced(now)));
            match moving
                .0
                .iter_mut()
                .find(|(entity, ..)| *entity == held.entity)
            {
                Some(dragged) => dragged.2 = info.pos,
                None => moving.0.push((held.entity, held.name.clone(), info.pos)),
            }
        }
    }
    if ui.input(|i| i.pointer.any_released()) {
        for (_, name, now) in moving.0.drain(..) {
            at.edits
                .push((graph, Edit::NodeMoved(name.to_string(), [now.x, now.y])));
        }
    }
    ui.data_mut(|d| d.insert_temp(key, moving));
}
