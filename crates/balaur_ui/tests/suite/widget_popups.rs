//! An open popup follows its rows: what comes to it after it opened, and
//! what leaves it.

use crate::support::*;
use balaur_core::hecs::Entity;

const WIDE: f32 = 173.0;
const TALL: f32 = 22.0;

fn add_rows(app: &balaur_core::App, menu: Entity, from: usize, to: usize) -> Vec<Entity> {
    (from..to)
        .map(|n| {
            let row = toml::toml! { kind = "button" text = "row" width = 173.0 height = 22.0 };
            add_child_widget(app, menu, &format!("R{n}"), &row.into())
        })
        .collect()
}

/// How many rows are drawn whole, none of them cut by a scroll.
fn whole_rows(out: &egui::FullOutput) -> usize {
    out.shapes
        .iter()
        .filter(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) => {
                (r.rect.width() - WIDE).abs() < 1.0
                    && (r.rect.height() - TALL).abs() < 1.0
                    && s.clip_rect.expand(1.0).contains_rect(r.rect)
            }
            _ => false,
        })
        .count()
}

fn grows_and_shrinks(params: &toml::Value) {
    let (_dir, app) = app();
    let menu = add_widget(&app, params);
    add_rows(&app, menu, 0, 2);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    settle(&app, &ctx);
    assert_eq!(whole_rows(&pass(&app, &ctx, vec![])), 2, "the menu is open");

    let late = add_rows(&app, menu, 2, 8);
    settle(&app, &ctx);
    settle(&app, &ctx);
    assert_eq!(
        whole_rows(&pass(&app, &ctx, vec![])),
        8,
        "the rows that came late are cut off"
    );

    for row in late {
        set_shown(&app, row, false);
    }
    settle(&app, &ctx);
    settle(&app, &ctx);
    assert_eq!(whole_rows(&pass(&app, &ctx, vec![])), 2);
}

#[test]
fn an_open_menu_grows_for_the_rows_that_come_to_it() {
    grows_and_shrinks(
        &toml::toml! {
            kind = "menu" text = "Menu" x = 10.0 y = 10.0 widget_menu = { showing = true }
        }
        .into(),
    );
}

#[test]
fn an_open_menu_of_a_stated_width_grows_for_the_rows_that_come_to_it() {
    grows_and_shrinks(
        &toml::toml! {
            kind = "menu" text = "Menu" x = 10.0 y = 10.0
            widget_menu = { showing = true, popup_width = 220.0, placement = "below_end", popup_gap = 6.0 }
        }
        .into(),
    );
}

// Growing stops at the room there is: past it the rows scroll.
#[test]
fn a_menu_with_more_rows_than_room_still_scrolls() {
    let (_dir, app) = app();
    let params = toml::toml! {
        kind = "menu" text = "Menu" x = 10.0 y = 10.0 widget_menu = { showing = true }
    };
    let menu = add_widget(&app, &params.into());
    add_rows(&app, menu, 0, 2);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    add_rows(&app, menu, 2, 60);
    settle(&app, &ctx);
    settle(&app, &ctx);
    let open = pass(&app, &ctx, vec![]);
    let whole = whole_rows(&open);
    assert!(
        whole > 2 && whole < 60,
        "{whole} of 60 rows are drawn whole"
    );
}
