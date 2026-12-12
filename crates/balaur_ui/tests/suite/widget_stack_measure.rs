//! A `stack` keeps what each child measured until something the measure
//! reads moves: the child or a widget under or above it, the theme, the
//! text, the scale.

use balaur_core::hecs::Entity;

use crate::support::{add_child_widget, add_widget, app, pass, set_scale, settle};

fn drew_at(entity: Entity) -> egui::Rect {
    balaur_ui::widget_rect(entity).expect("the widget drew")
}

/// A stack over the window with one caption at its top left, which sizes
/// itself by what it says.
fn stack_with_caption(app: &balaur_core::App) -> (Entity, Entity) {
    let stack = add_widget(
        app,
        &toml::toml! { kind = "stack" x = 0.0 y = 0.0 width = 400.0 height = 200.0 }.into(),
    );
    let caption = add_child_widget(
        app,
        stack,
        "Caption",
        &toml::toml! { kind = "label" text = "Short" role = "word" anchor = "top_left" }.into(),
    );
    (stack, caption)
}

fn write(app: &balaur_core::App, entity: Entity, key: &str, value: &str) {
    balaur::components::set_property(
        &app.engine,
        entity,
        "widget",
        key,
        &toml::Value::String(value.to_owned()),
    )
    .unwrap();
}

#[test]
fn a_stack_whose_children_did_not_change_measures_nothing_again() {
    let (_dir, app) = app();
    let (_, caption) = stack_with_caption(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let before = balaur_ui::stack_children_measured();
    let placed = drew_at(caption);
    for _ in 0..3 {
        pass(&app, &ctx, vec![]);
    }
    assert!(before > 0, "the stack measured its child once at least");
    assert_eq!(
        balaur_ui::stack_children_measured(),
        before,
        "a still stack measured its child again"
    );
    assert_eq!(drew_at(caption), placed, "the child stayed where it was");
}

#[test]
fn a_write_outside_a_stack_leaves_its_children_measured() {
    let (_dir, app) = app();
    stack_with_caption(&app);
    let apart = add_widget(
        &app,
        &toml::toml! { kind = "label" text = "Elsewhere" x = 0.0 y = 300.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let before = balaur_ui::stack_children_measured();
    write(&app, apart, "text", "Somewhere else entirely");
    pass(&app, &ctx, vec![]);
    assert!(
        drew_at(apart).width() > 100.0,
        "the write outside the stack was drawn"
    );
    assert_eq!(
        balaur_ui::stack_children_measured(),
        before,
        "a write outside the stack measured its child again"
    );
}

#[test]
fn a_stack_child_whose_text_changed_is_measured_again_and_placed_by_it() {
    let (_dir, app) = app();
    let (_, caption) = stack_with_caption(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let before = balaur_ui::stack_children_measured();
    let short = drew_at(caption).width();
    write(&app, caption, "text", "A caption three times as long");
    pass(&app, &ctx, vec![]);
    assert!(
        balaur_ui::stack_children_measured() > before,
        "the written child was not measured again"
    );
    let long = drew_at(caption).width();
    assert!(
        long > short * 2.0,
        "the child kept its old width: {short} -> {long}"
    );
}

#[test]
fn a_theme_written_above_a_stack_child_measures_it_again_and_places_it_by_it() {
    let (dir, app) = app();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/big.toml"),
        "type = \"widget_theme\"\n\n[roles.word]\nfont_size = 48\n",
    )
    .unwrap();
    let (stack, caption) = stack_with_caption(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let before = balaur_ui::stack_children_measured();
    let small = drew_at(caption).height();
    write(&app, stack, "theme", "themes/big.toml");
    pass(&app, &ctx, vec![]);
    assert!(
        balaur_ui::stack_children_measured() > before,
        "the child under the new theme was not measured again"
    );
    let big = drew_at(caption).height();
    assert!(
        big > small * 2.0,
        "the child kept its old height: {small} -> {big}"
    );
}

/// The caption's box at scale 2, drawn from the start at it or moved to it
/// after a settled pass at 1, and how many measures the move took.
fn caption_at_double(moved: bool) -> (egui::Vec2, u64) {
    let (_dir, app) = app();
    let (_, caption) = stack_with_caption(&app);
    let ctx = egui::Context::default();
    if moved {
        settle(&app, &ctx);
    }
    let before = balaur_ui::stack_children_measured();
    set_scale(&app, &ctx, 2.0);
    settle(&app, &ctx);
    (
        drew_at(caption).size(),
        balaur_ui::stack_children_measured() - before,
    )
}

#[test]
fn a_new_scale_measures_a_stack_child_again() {
    let (moved, measures) = caption_at_double(true);
    let (fresh, _) = caption_at_double(false);
    assert!(
        measures > 0,
        "the child was not measured again at the new scale"
    );
    assert!(
        (moved - fresh).length() < 0.5,
        "the child is placed as one drawn at the new scale from the start: {moved:?} against {fresh:?}"
    );
}
