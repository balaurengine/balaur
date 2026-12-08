//! Back and the order a key reaches the scene in: what is drawn last hears
//! first, a node's children before it, so a screen asks before the app
//! around it; a Back no script takes goes to the system.

use super::interactivity::{BYSTANDER_HEARS, GATEKEEPER_HEARS, HEARERS, app_with_scripts, hits};

/// The gatekeeper hears the key and lets it by, as the bystander does.
const GATEKEEPER_LETS_BY: &str = r"pub class Gatekeeper { node: Node }
impl Gatekeeper {
    pub fn on_key_down(key: any) -> bool {
        hit(1);
        false
    }
}
";

fn press_back(app: &mut balaur::App) {
    {
        let input = app.engine.resource::<balaur::input::InputSnapshot>();
        let mut input = input.borrow_mut();
        input.begin_frame();
        input.key_event("BrowserBack", true);
    }
    app.tick(1.0 / 60.0);
}

#[test]
fn a_back_no_script_takes_goes_to_the_system() {
    let (_dir, mut app) = app_with_scripts(
        HEARERS,
        &[
            ("scripts/bystander.bs", BYSTANDER_HEARS),
            ("scripts/gatekeeper.bs", GATEKEEPER_LETS_BY),
        ],
    );
    app.tick(1.0 / 60.0);
    press_back(&mut app);
    assert_eq!(hits(&app), 2, "both heard it");
    assert_eq!(
        balaur::platform::backs_handed(&app.engine),
        1,
        "and neither took it"
    );
}

#[test]
fn a_back_a_script_takes_stays_the_game_s() {
    let (_dir, mut app) = app_with_scripts(
        HEARERS,
        &[
            ("scripts/bystander.bs", BYSTANDER_HEARS),
            ("scripts/gatekeeper.bs", GATEKEEPER_HEARS),
        ],
    );
    app.tick(1.0 / 60.0);
    press_back(&mut app);
    assert_eq!(balaur::platform::backs_handed(&app.engine), 0);
}

#[test]
fn a_key_other_than_back_is_never_the_system_s() {
    let (_dir, mut app) = app_with_scripts(
        HEARERS,
        &[
            ("scripts/bystander.bs", BYSTANDER_HEARS),
            ("scripts/gatekeeper.bs", GATEKEEPER_LETS_BY),
        ],
    );
    app.tick(1.0 / 60.0);
    {
        let input = app.engine.resource::<balaur::input::InputSnapshot>();
        let mut input = input.borrow_mut();
        input.begin_frame();
        input.key_event("Escape", true);
    }
    app.tick(1.0 / 60.0);
    assert_eq!(balaur::platform::backs_handed(&app.engine), 0);
}

/// An app around a screen, as a game's shell holds its pages, each with a
/// script.
const NESTED: &str = r#"
[variables]
hits = { type = "int", value = 0 }

[[nodes]]
id = "n_app"
name = "App"
script = { source = "scripts/app.bs" }

[[nodes]]
id = "n_screen"
name = "Screen"
parent = "n_app"
script = { source = "scripts/screen.bs" }
"#;

/// The app's fallback: Back goes back a page.
const APP_TAKES_BACK: &str = r"pub class App { node: Node }
impl App {
    pub fn on_key_down(key: any) -> bool {
        hit(100);
        true
    }
}
";

fn screen_answering(takes: bool) -> String {
    format!(
        "pub class Screen {{ node: Node }}\nimpl Screen {{\n    pub fn on_key_down(key: any) -> bool {{\n        hit(1);\n        {takes}\n    }}\n}}\n"
    )
}

#[test]
fn a_screen_hears_a_key_before_the_app_around_it() {
    let screen = screen_answering(true);
    let (_dir, mut app) = app_with_scripts(
        NESTED,
        &[
            ("scripts/app.bs", APP_TAKES_BACK),
            ("scripts/screen.bs", &screen),
        ],
    );
    app.tick(1.0 / 60.0);
    press_back(&mut app);
    assert_eq!(hits(&app), 1, "the screen asked first and took it");
}

#[test]
fn what_a_screen_lets_by_reaches_the_app_around_it() {
    let screen = screen_answering(false);
    let (_dir, mut app) = app_with_scripts(
        NESTED,
        &[
            ("scripts/app.bs", APP_TAKES_BACK),
            ("scripts/screen.bs", &screen),
        ],
    );
    app.tick(1.0 / 60.0);
    press_back(&mut app);
    assert_eq!(hits(&app), 101, "the screen, then the app");
    assert_eq!(
        balaur::platform::backs_handed(&app.engine),
        0,
        "the app took it"
    );
}
