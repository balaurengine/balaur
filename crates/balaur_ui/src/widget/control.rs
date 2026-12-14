//! The records a form's control is, `ui::Control` and what its rows hold.
//! The engine declares them and writes none: a control's own script sends
//! each row to the component that holds it (`editor/scripts/items/control.bs`).

use balaur_core::Engine;
use balaur_script::Module;

const CONTROL: &str = "{ kind: string?, controls: [Control]?, on_click: string?, on_change: string?, on_submit: string?, target: node?, data: any, \
    role: string?, text: string?, tooltip: string?, tooltip_key: string?, icon: string?, icon_color: string?, \
    trailing_icon: string?, trailing_role: string?, image: string?, placeholder_key: string?, \
    font: string?, prefix: string?, trailing: string?, placeholder: string?, fill: string?, stroke: string?, \
    align_items: string?, justify: string?, text_align: string?, anchor: string?, fit: string?, state: string?, \
    grow: float?, width: float?, height: float?, min_width: float?, x: float?, y: float?, \
    font_size: float?, icon_size: float?, corner_radius: float?, row_height: float?, \
    min: float?, max: float?, step: float?, drag_speed: float?, font_weight: int?, decimals: int?, \
    visible: bool?, enabled: bool?, interactive: bool?, wheel_through: bool?, focusable: bool?, checked: bool?, wrap: bool?, truncate: bool?, \
    absolute: bool?, keep_open: bool?, input: string?, enter_key: string?, arrows: bool?, loading: bool?, \
    options: [string]?, items: [Item]?, value: any, text_color: string?, picked_color: Color?, padding: Sides?, inset: Sides?, margin: Sides?, gap: Vec2?, \
    offset: Vec2?, scale: Vec2?, links: [Link]?, pan: Vec2?, zoom: float?, picked_link: int?, \
    graph_position: Vec2?, inputs: int?, outputs: int? }";

pub(crate) fn install(m: &mut Module<Engine>) {
    m.records(&[
        (
            "Sides",
            "{ left: float, top: float, right: float, bottom: float }",
            "A control's `padding`, `margin` or `inset`, side by side; -1 is what the theme gives.",
        ),
        (
            "Control",
            CONTROL,
            "One control: its `kind`, the `widget` rows it sets and those of the component beside it that holds them, the method each of its events calls on its `target` node (`on_click`, `on_change`, `on_submit`) and the `data` that method asks the control for; a control with `controls` is a row holding them.",
        ),
        (
            "Item",
            "{ label: string?, icon: string?, region: [float]?, picture: string?, note: string?, tint: string?, key: string?, depth: int?, marks: [Mark]?, cells: [string]? }",
            "One row of a `list`, `tree` or `table`: what it says, the name of its icon in the theme's icon font, on a card the `region` of the list's sheet it shows instead, or the `picture` it shows whole, its `key`, which `text`, `selection` and every row event know it by and which is its label or first cell where it names none, how deep in a tree it sits, its marks, and a table's `cells`.",
        ),
        (
            "Link",
            "{ from: string, output: int?, to: string, input: int?, text: string?, role: string?, progress: float? }",
            "One link of a `graph`: the child it leaves by name and its output port, the child it enters and its input port, the words at its middle, the role it is drawn in, and how far along it its marker sits, below zero for none.",
        ),
        (
            "Mark",
            "{ name: string, icon: string }",
            "A mark at the right of a row: the name of the glyph it draws in the theme's icon font, and the name its `marked` event reports.",
        ),
    ]);
}
