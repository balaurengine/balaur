//! Pointer, key, action, scroll and resize hooks, dispatched on the tick.
//!
//! Here rather than in either plugin: what the pointer is over is the
//! renderer's to answer and what the pointer did is input's, and this crate
//! is the one that has both. Every hook goes to the node's `bindings` first
//! and its script second, so a scene is interactive with or without code.
//!
//! Resolved from state the tick already carries, so a replayed session
//! dispatches the same hooks on every machine.

use balaur_core::hecs::Entity;
use balaur_core::{Engine, Stage, bindings, hooks, node_id_of};
use balaur_script::Value;

/// What the pointer was over and doing last tick, so this tick can say what
/// changed. Not simulation state: it is derived from input, which is.
#[derive(Default)]
pub(crate) struct Pointer {
    over: Option<Entity>,
    /// The node each button's press landed on, so a release over it is a
    /// click and a left release elsewhere is a drop.
    pressed: [Option<Entity>; hooks::BUTTONS.len()],
    /// Whether the left button moved while held: a drag, not a click.
    dragging: bool,
    /// The window as it was, so a resize is dispatched once per change.
    size: (u32, u32),
    /// Where the pointer was, so `pointer_moved` is said once per move.
    at: (f32, f32),
}

/// What input says from no node when the pointer moved, with where it is in
/// window pixels, `[x, y]`; and when a button went down or up anywhere, the
/// UI included, as `{ button, x, y }`. Only while someone listens: what an
/// overlay showing the input listens for instead of reading it every frame.
pub(crate) const POINTER_MOVED: &str = "pointer_moved";
pub(crate) const POINTER_PRESSED: &str = "pointer_pressed";
pub(crate) const POINTER_RELEASED: &str = "pointer_released";

/// What input says from no node when the wheel turned, with the turn as
/// `[x, y]`; and when two fingers pinched or panned, as `{ scale, x, y,
/// pan_x, pan_y }`, `scale` zero for a pan alone. Only while someone listens:
/// what a viewport's camera listens for instead of reading them every frame.
pub(crate) const POINTER_SCROLLED: &str = "pointer_scrolled";
pub(crate) const POINTER_GESTURED: &str = "pointer_gestured";

/// What input says from no node when files were dropped on the window, with
/// their paths: what an editor's import listens for instead of asking every
/// frame. Only while someone listens.
pub(crate) const FILES_DROPPED: &str = "files_dropped";

/// What this module says from no node, for `events::declare`: each one's
/// payload, and when it is said.
#[rustfmt::skip]
const SAID: &[balaur_core::events::Said] = &[
    (POINTER_MOVED, "where the pointer is in window pixels, `[x, y]`", "The pointer moved."),
    (POINTER_PRESSED, "`{ button, x, y }`", "A button went down anywhere, the UI included."),
    (POINTER_RELEASED, "`{ button, x, y }`", "A button came up anywhere, the UI included."),
    (POINTER_SCROLLED, "the turn, `[x, y]`", "The wheel turned."),
    (POINTER_GESTURED, "`{ scale, x, y, pan_x, pan_y }`, `scale` zero for a pan alone", "Two fingers pinched or panned."),
    (FILES_DROPPED, "the files' paths, as a list", "Files were dropped on the window."),
];

/// Say where the pointer went and which buttons moved, from no node, to
/// whoever listens.
fn say_pointer(eng: &Engine, state: &mut Pointer, at: (f32, f32), buttons: &[(bool, bool)]) {
    if at != state.at {
        state.at = at;
        if balaur_core::events::heard(eng, POINTER_MOVED) {
            let spot = Value::List(vec![
                Value::Num(f64::from(at.0)),
                Value::Num(f64::from(at.1)),
            ]);
            balaur_core::events::emit(eng, POINTER_MOVED, spot);
        }
    }
    for (button, (pressed, released)) in buttons.iter().enumerate() {
        for (moved, name) in [(*pressed, POINTER_PRESSED), (*released, POINTER_RELEASED)] {
            if moved && balaur_core::events::heard(eng, name) {
                let report = Value::Map(vec![
                    ("button".into(), button_name(button)),
                    ("x".into(), Value::Num(f64::from(at.0))),
                    ("y".into(), Value::Num(f64::from(at.1))),
                ]);
                balaur_core::events::emit(eng, name, report);
            }
        }
    }
}

/// Say the wheel and the two-finger gestures, from no node, to whoever
/// listens.
fn say_motion(eng: &Engine, scroll: (f32, f32)) {
    if (scroll.0 != 0.0 || scroll.1 != 0.0) && balaur_core::events::heard(eng, POINTER_SCROLLED) {
        let turn = Value::List(vec![
            Value::Num(f64::from(scroll.0)),
            Value::Num(f64::from(scroll.1)),
        ]);
        balaur_core::events::emit(eng, POINTER_SCROLLED, turn);
    }
    if !balaur_core::events::heard(eng, POINTER_GESTURED) {
        return;
    }
    let Some(gestures) = eng.try_resource::<balaur_input::Gestures>() else {
        return;
    };
    let (pinch, pan) = {
        let gestures = gestures.borrow();
        (gestures.pinch(), gestures.pan())
    };
    if pinch.is_none() && pan == (0.0, 0.0) {
        return;
    }
    let (scale, (x, y)) = pinch.map_or((0.0, (0.0, 0.0)), |p| (p.scale, p.center));
    let report = Value::Map(vec![
        ("scale".into(), Value::Num(f64::from(scale))),
        ("x".into(), Value::Num(f64::from(x))),
        ("y".into(), Value::Num(f64::from(y))),
        ("pan_x".into(), Value::Num(f64::from(pan.0))),
        ("pan_y".into(), Value::Num(f64::from(pan.1))),
    ]);
    balaur_core::events::emit(eng, POINTER_GESTURED, report);
}

/// Send one hook to a node: its bindings, then its script, each handed the
/// hook's values and then the node. True when the script answered `true`:
/// the node has handled the event.
///
/// Bindings first, so a node carrying both sees the world the table left, and
/// a script that wants to run first simply does not use a binding.
fn dispatch(eng: &Engine, entity: Entity, event: &str, args: &[Value]) -> bool {
    bindings::fire(eng, entity, event, args);
    let Some(host) = eng.script_host() else {
        return false;
    };
    let node = node_id_of(entity);
    let hook = hooks::hook_of(event);
    host.has_method(node, &hook)
        && handled(host.call_on(node, &hook, &bindings::with_source(args, entity)))
}

fn handled(answer: Option<Value>) -> bool {
    answer.is_some_and(|value| matches!(value, Value::Bool(true)))
}

/// Send a hook to every node in the scene but `skip`, what is drawn last
/// first (`scene::hearing_order`: children before their parent, the root
/// last), until one answers `true`: for the events that belong to the whole
/// window rather than to one node, and for a press the node under the pointer
/// let through. Whether one took it.
fn broadcast(eng: &Engine, event: &str, args: &[Value], skip: Option<Entity>) -> bool {
    let everyone = {
        let world = eng.world();
        balaur_core::scene::hearing_order(&world, eng.root())
    };
    // The hook's name and arguments are built once for the whole scene, not
    // once a node: each node is written into the last argument.
    let hook = hooks::hook_of(event);
    let host = eng.script_host();
    let mut called = bindings::with_source(args, eng.root());
    for entity in everyone {
        if Some(entity) == skip {
            continue;
        }
        bindings::fire(eng, entity, event, args);
        let Some(host) = host.as_ref() else {
            continue;
        };
        let node = node_id_of(entity);
        if !host.has_method(node, &hook) {
            continue;
        }
        if let Some(source) = called.last_mut() {
            *source = Value::Node(node.0);
        }
        if handled(host.call_on(node, &hook, &called)) {
            return true;
        }
    }
    false
}

/// Whether a script in the scene has this hook.
fn someone_declares(eng: &Engine, hook: &str) -> bool {
    let Some(host) = eng.script_host() else {
        return false;
    };
    let everyone = {
        let world = eng.world();
        balaur_core::scene::collect_subtree(&world, eng.root())
    };
    everyone
        .into_iter()
        .any(|entity| host.has_method(node_id_of(entity), hook))
}

/// The node under the pointer, or `None`.
///
/// 3D asks the renderer, which casts against the triangles a node actually
/// draws; 2D takes the smallest shape whose box contains the point, which is
/// the rule the editor's own picker uses.
fn under_pointer(eng: &Engine) -> Option<Entity> {
    balaur_render::pick_under_pointer(eng)
}

fn button_name(button: usize) -> Value {
    let name = hooks::BUTTONS.get(button).unwrap_or(&hooks::BUTTONS[0]);
    Value::Str((*name).to_string())
}

/// A button went down: the node under the pointer answers first, and every
/// other node hears it unless it was handled, as a panel closes on a click
/// outside it.
fn press(eng: &Engine, state: &mut Pointer, button: usize, over: Option<Entity>) {
    state.pressed[button] = over;
    if button == 0 {
        state.dragging = false;
    }
    let args = [button_name(button)];
    let taken = over.is_some_and(|node| dispatch(eng, node, hooks::POINTER_DOWN, &args));
    if !taken {
        broadcast(eng, hooks::POINTER_DOWN, &args, over);
    }
}

/// A button came up: a click on the node it went down on, and for the left
/// button, a drop on another.
fn release(eng: &Engine, state: &mut Pointer, button: usize, over: Option<Entity>) {
    let args = [button_name(button)];
    let pressed = state.pressed[button].take();
    let taken = pressed.is_some_and(|node| dispatch(eng, node, hooks::POINTER_UP, &args));
    if !taken {
        broadcast(eng, hooks::POINTER_UP, &args, pressed);
    }
    let dragged = button == 0 && std::mem::take(&mut state.dragging);
    let Some(node) = pressed else {
        return;
    };
    if over == Some(node) && !dragged {
        dispatch(eng, node, hooks::POINTER_CLICK, &args);
    } else if let Some(landed) = over.filter(|_| button == 0) {
        let from = [Value::Node(node_id_of(node).0)];
        dispatch(eng, landed, hooks::POINTER_DROP, &from);
    }
}

/// Everything the pointer did this tick.
fn pointer_system(eng: &Engine, state: &mut Pointer) {
    let Some(input) = eng.try_resource::<balaur_input::InputSnapshot>() else {
        return;
    };
    let (buttons, delta, scroll, at, dropped, inside) = {
        let input = input.borrow();
        let buttons: [(bool, bool); hooks::BUTTONS.len()] = std::array::from_fn(|button| {
            (
                input.mouse_just_pressed(button),
                input.mouse_just_released(button),
            )
        });
        (
            buttons,
            input.mouse_delta(),
            input.scroll_delta(),
            input.mouse_pos(),
            input.dropped_files().to_vec(),
            input.mouse_inside(),
        )
    };
    say_pointer(eng, state, at, &buttons);
    say_motion(eng, scroll);
    if !dropped.is_empty() && balaur_core::events::heard(eng, FILES_DROPPED) {
        let paths = dropped.into_iter().map(Value::Str).collect();
        balaur_core::events::emit(eng, FILES_DROPPED, Value::List(paths));
    }
    // The UI first: what a dialog, a popup, a window or a widget took never
    // reaches a node under it, and a press keeps its answer until it is up.
    let ui = balaur_ui::pointer_is_ui(eng);
    // A pointer outside the window is over nothing, so what it was over hears
    // it leave.
    let over = if ui || !inside {
        None
    } else {
        under_pointer(eng)
    };
    if over != state.over {
        // Nil where a widget's own enter and exit carry nil: one shape.
        if let Some(was) = state.over {
            dispatch(eng, was, hooks::POINTER_EXIT, &[Value::Nil]);
        }
        if let Some(now) = over {
            dispatch(eng, now, hooks::POINTER_ENTER, &[Value::Nil]);
        }
        state.over = over;
    }
    for (button, (pressed, _)) in buttons.into_iter().enumerate() {
        if pressed && !ui {
            press(eng, state, button, over);
        }
    }
    if state.pressed[0].is_some() && (delta.0 != 0.0 || delta.1 != 0.0) {
        state.dragging = true;
        if let Some(node) = state.pressed[0] {
            dispatch(
                eng,
                node,
                hooks::POINTER_DRAG,
                &[
                    Value::Num(f64::from(delta.0)),
                    Value::Num(f64::from(delta.1)),
                ],
            );
        }
    }
    for (button, (_, released)) in buttons.into_iter().enumerate() {
        if released && !ui {
            release(eng, state, button, over);
        }
    }
    if !ui && (scroll.1 != 0.0 || scroll.0 != 0.0) {
        let args = [
            Value::Num(f64::from(scroll.0)),
            Value::Num(f64::from(scroll.1)),
        ];
        match over {
            Some(node) => {
                dispatch(eng, node, hooks::SCROLL, &args);
            }
            None => {
                broadcast(eng, hooks::SCROLL, &args, None);
            }
        }
    }
}

/// The key Android's Back, a mouse's side button and a browser's back key
/// arrive as.
const BACK: &str = "BrowserBack";

/// Whether a declared action reads Back: then the game took it, whatever
/// hears the action.
fn back_is_an_action(eng: &Engine) -> bool {
    eng.try_resource::<balaur_input::InputActions>()
        .is_some_and(|actions| actions.borrow().binds_any_key(&[BACK]))
}

/// Keys and declared actions, which belong to the scene rather than to a node.
fn input_system(eng: &Engine, state: &mut Pointer) {
    let Some(input) = eng.try_resource::<balaur_input::InputSnapshot>() else {
        return;
    };
    // Only the keys something asked about: broadcasting every key on the
    // board would be a hook per node per keystroke, and a scene that reads
    // none of them would pay for all of them.
    let (down, up) = {
        let input = input.borrow();
        let taken = |test: &dyn Fn(&str) -> bool| -> Vec<&'static str> {
            balaur_input::known_keys().filter(|key| test(key)).collect()
        };
        (
            taken(&|key| input.key_just_pressed(key)),
            taken(&|key| input.key_just_released(key)),
        )
    };
    let hook = hooks::hook_of(hooks::KEY_DOWN);
    for key in down {
        // A script hearing a key makes it the game's, as reading it does.
        if balaur_input::FOCUS_KEYS.contains(&key) && someone_declares(eng, &hook) {
            input.borrow_mut().note_focus_key_read();
        }
        let taken = broadcast(eng, hooks::KEY_DOWN, &[Value::text(key)], None);
        // A Back no script took is the system's, as it is in any other app.
        if !taken && key == BACK && !back_is_an_action(eng) {
            balaur_platform::hand_back(eng);
        }
    }
    for key in up {
        broadcast(eng, hooks::KEY_UP, &[Value::text(key)], None);
    }
    if let Some(actions) = eng.try_resource::<balaur_input::InputActions>() {
        let mut fired = Vec::new();
        let mut let_go = Vec::new();
        {
            let actions = actions.borrow();
            // copy: the names outlive the borrow, which a broadcast's script may need.
            for name in actions.names() {
                if actions.just_pressed(name) {
                    fired.push(name.to_owned());
                } else if actions.just_released(name) {
                    let_go.push(name.to_owned());
                }
            }
        }
        for name in fired {
            broadcast(eng, hooks::ACTION_PRESSED, &[Value::text(name)], None);
        }
        for name in let_go {
            broadcast(eng, hooks::ACTION_RELEASED, &[Value::text(name)], None);
        }
    }
    // The first real size is announced too: a layout `init` made before the
    // window existed was made against a guess.
    let size = balaur_render::viewport_size(eng);
    if size != state.size && size != (0, 0) {
        broadcast(
            eng,
            hooks::RESIZE,
            &[Value::Num(f64::from(size.0)), Value::Num(f64::from(size.1))],
            None,
        );
    }
    state.size = size;
}

/// Say what runs each binding action core cannot run itself.
///
/// Here rather than in each plugin: this crate is the one that has them all,
/// and a build without one is a build whose bindings say so rather than
/// silently doing nothing.
fn fill_action_runners(app: &balaur_core::App) {
    use balaur_core::bindings::{Action, set_runner};
    use std::rc::Rc;

    let eng = &app.engine;
    set_runner(
        eng,
        Action::Play,
        Rc::new(|eng: &Engine, entity, value: &Value| {
            balaur_animation::play(eng, entity, &text_of(value))
        }),
    );
    // Only in a build with audio. A binding naming `sound` in one without it
    // is an error saying so, which is the point of the registry.
    #[cfg(feature = "audio")]
    set_runner(
        eng,
        Action::PlaySound,
        Rc::new(|eng: &Engine, entity, _value: &Value| {
            balaur_audio::play_on(eng, entity).map(|_| ())
        }),
    );
    set_runner(
        eng,
        Action::Instantiate,
        Rc::new(|eng: &Engine, entity, value: &Value| {
            let before = balaur_core::scene::child_count(&eng.world(), entity);
            balaur_core::project::instantiate_scene_file(eng, &text_of(value), entity, true)?;
            balaur_core::scene::announce_added_since(eng, entity, before);
            Ok(())
        }),
    );
    set_runner(
        eng,
        Action::Switch,
        Rc::new(|eng: &Engine, _entity, value: &Value| {
            balaur_core::scene_switch::request(eng, &text_of(value));
            Ok(())
        }),
    );
    set_runner(
        eng,
        Action::OpenUrl,
        Rc::new(|_eng: &Engine, _entity, value: &Value| {
            balaur_project::desktop::open_url(&text_of(value))
        }),
    );
    set_runner(
        eng,
        Action::Emit,
        Rc::new(|eng: &Engine, entity, value: &Value| {
            balaur_core::events::emit_from(eng, entity, &text_of(value), Value::Nil);
            Ok(())
        }),
    );
}

fn text_of(value: &Value) -> String {
    match value {
        Value::Str(s) => s.clone(),
        Value::Num(n) => format!("{n}"),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

/// Register the dispatchers on the app.
///
/// At `First`, after input has been pumped and before scripts update, so a
/// hook and the tick's own `update` see the same world.
pub(crate) fn install(app: &mut balaur_core::App) {
    balaur_core::events::declare(&app.engine, SAID);
    fill_action_runners(app);
    let mut state = Pointer::default();
    app.add_system(Stage::First, move |eng: &Engine, _| {
        pointer_system(eng, &mut state);
        input_system(eng, &mut state);
    });
    app.add_system(Stage::Last, balaur_core::variables::dispatch_changes_system);
    app.add_system(Stage::Last, balaur_core::scene_switch::apply_system);
}
