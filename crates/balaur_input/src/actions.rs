//! Named input actions: what a game asks about instead of a key.
//!
//! A project declares its actions in `project.toml`; scripts ask by name, and
//! the raw snapshot stays underneath. That layering is the point for replay:
//! a recording holds the keys and pads that were pressed, and the actions are
//! derived from them again on the way back, so a recording does not go stale
//! when a binding changes.
//!
//! ```toml
//! [input.actions]
//! jump = ["Space", "gamepad:south"]
//! move_x = ["keys:KeyA,KeyD", "axis:left_x"]
//! save = ["cmd+KeyS"]
//! ```
//!
//! A key binding reads nothing while a text field holds the keyboard, so an
//! action never fires from what someone is typing.

use serde::Deserialize as _;
use std::collections::BTreeMap;
use std::path::PathBuf;

use balaur_core::Engine;
use balaur_script::{Effect, Module};

use crate::InputSnapshot;
use crate::gamepad::GamepadState;
use crate::vocabulary::words;

const ACTION_DOWN: &str = "action_down";
const ACTION_JUST_PRESSED: &str = "action_just_pressed";
const ACTION_JUST_RELEASED: &str = "action_just_released";
const ACTION_VALUE: &str = "action_value";
const ACTIONS: &str = "actions";
const BIND: &str = "bind";
const BINDINGS: &str = "bindings";
const SET_ACTION_VALUE: &str = "set_action_value";
const RESET_BINDINGS: &str = "reset_bindings";

/// At or past this magnitude an action counts as pressed. Half of full throw:
/// far enough that a resting stick never trips it, near enough that a player
/// pushing in a direction always does.
const PRESSED: f32 = 0.5;

/// One source of an action's value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Binding {
    /// A key, spelled as `input.KEY_*` spells it: `"Space"`, `"KeyA"`.
    Key(String),
    /// `"mouse:left"`, `"mouse:right"`, `"mouse:middle"`, `"mouse:back"`,
    /// `"mouse:forward"`.
    Mouse(usize),
    /// `"gamepad:south"`, using the `input.GAMEPAD_BUTTON_*` spelling.
    Pad(String),
    /// `"axis:left_x"`, and the half-axes `"axis:left_y+"` and
    /// `"axis:left_y-"` for a direction that should read as one action.
    Axis { name: String, half: Half },
    /// `"keys:KeyA,KeyD"`: two keys as one axis, the first negative.
    KeyPair(String, String),
    /// `"cmd+shift+KeyS"`: a key with exactly these modifiers held. `cmd` is
    /// the platform's command key, ⌘ on Apple platforms and Ctrl elsewhere,
    /// where `ctrl` is the same key.
    Chord(Chord),
}

/// The modifiers a [`Binding::Chord`] holds, besides its key.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one switch a modifier, as a chord is written"
)]
pub(crate) struct Chord {
    cmd: bool,
    ctrl: bool,
    alt: bool,
    shift: bool,
    key: String,
}

/// A chord as `[input.actions]` spells it, `cmd+shift+KeyS`: the modifiers
/// it holds and its key's W3C code. A widget's `shortcut` reads the same
/// spelling through it, so a chord is written one way everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one switch a modifier, as a chord is written"
)]
pub struct ChordParts<'a> {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: &'a str,
}

/// Read a chord, or say why it is not one: a key name with any of `cmd`,
/// `ctrl`, `alt` and `shift` before it, joined by `+`.
///
/// # Errors
/// A key that is no W3C code, or a modifier that is none of the four.
pub fn chord_parts(text: &str) -> Result<ChordParts<'_>, String> {
    let (held, key) = match text.rsplit_once('+') {
        Some((held, key)) => (Some(held), key.trim()),
        None => (None, text.trim()),
    };
    if !crate::is_known_key(key) {
        return Err(format!("'{key}' is not a key name"));
    }
    let mut chord = ChordParts {
        cmd: false,
        ctrl: false,
        alt: false,
        shift: false,
        key,
    };
    for part in held.into_iter().flat_map(|held| held.split('+')) {
        let held = match part.trim() {
            words::bindings::CMD => &mut chord.cmd,
            words::bindings::CTRL => &mut chord.ctrl,
            words::bindings::ALT => &mut chord.alt,
            words::bindings::SHIFT => &mut chord.shift,
            other => {
                return Err(format!(
                    "'{other}' is not a modifier: cmd, ctrl, alt or shift"
                ));
            }
        };
        *held = true;
    }
    Ok(chord)
}

impl Chord {
    fn parse(text: &str) -> Result<Self, String> {
        let parts = chord_parts(text)?;
        Ok(Self {
            cmd: parts.cmd,
            ctrl: parts.ctrl,
            alt: parts.alt,
            shift: parts.shift,
            key: parts.key.to_string(),
        })
    }

    /// Whether the key is down with exactly these modifiers, so `cmd+KeyZ`
    /// stays quiet while `cmd+shift+KeyZ` is held.
    fn held(&self, keys: &InputSnapshot, command_is_meta: bool) -> bool {
        let (meta, control) = (keys.key_down("Meta"), keys.key_down("Control"));
        let commands = if command_is_meta {
            meta == self.cmd && control == self.ctrl
        } else {
            control == (self.cmd || self.ctrl) && !meta
        };
        commands
            && keys.key_down("Alt") == self.alt
            && keys.key_down("Shift") == self.shift
            && (keys.key_down(&self.key) || keys.key_just_pressed(&self.key))
    }

    fn text(&self) -> String {
        let mut text = String::new();
        for (on, name) in [
            (self.cmd, words::bindings::CMD),
            (self.ctrl, words::bindings::CTRL),
            (self.alt, words::bindings::ALT),
            (self.shift, words::bindings::SHIFT),
        ] {
            if on {
                text.push_str(name);
                text.push('+');
            }
        }
        text.push_str(&self.key);
        text
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Half {
    Both,
    Positive,
    Negative,
}

impl Binding {
    /// Parse one binding string, or say why it is not one.
    fn parse(text: &str) -> Result<Self, String> {
        let Some((kind, rest)) = text.split_once(':') else {
            if text.contains('+') {
                return Chord::parse(text).map(Self::Chord);
            }
            return if crate::is_known_key(text) {
                Ok(Self::Key(text.to_string()))
            } else {
                Err(format!("'{text}' is not a key name"))
            };
        };
        match kind {
            words::bindings::MOUSE => match rest {
                words::bindings::LEFT => Ok(Self::Mouse(0)),
                words::bindings::RIGHT => Ok(Self::Mouse(1)),
                words::bindings::MIDDLE => Ok(Self::Mouse(2)),
                words::bindings::BACK => Ok(Self::Mouse(3)),
                words::bindings::FORWARD => Ok(Self::Mouse(4)),
                other => Err(format!("'{other}' is not a mouse button")),
            },
            words::bindings::GAMEPAD => {
                if crate::PAD_BUTTON_NAMES.contains(&rest) {
                    Ok(Self::Pad(rest.to_string()))
                } else {
                    Err(format!("'{rest}' is not a gamepad button"))
                }
            }
            words::bindings::AXIS => {
                let (name, half) = match rest.strip_suffix('+') {
                    Some(name) => (name, Half::Positive),
                    None => match rest.strip_suffix('-') {
                        Some(name) => (name, Half::Negative),
                        None => (rest, Half::Both),
                    },
                };
                if crate::PAD_AXIS_NAMES.contains(&name) {
                    Ok(Self::Axis {
                        name: name.to_string(),
                        half,
                    })
                } else {
                    Err(format!("'{name}' is not a gamepad axis"))
                }
            }
            words::bindings::KEYS => {
                let Some((low, high)) = rest.split_once(',') else {
                    return Err(format!("'{rest}' needs two key names, as 'KeyA,KeyD'"));
                };
                let (low, high) = (low.trim(), high.trim());
                for key in [low, high] {
                    if !crate::is_known_key(key) {
                        return Err(format!("'{key}' is not a key name"));
                    }
                }
                Ok(Self::KeyPair(low.to_string(), high.to_string()))
            }
            other => Err(format!("'{other}:' is not a binding kind")),
        }
    }

    /// This binding's contribution this frame, in -1..1. A press counts for
    /// its frame even when the release landed in it too, so a tap between two
    /// frames is an action's one-frame press rather than nothing.
    fn value(&self, keys: &InputSnapshot, pads: &GamepadState, command_is_meta: bool) -> f32 {
        let typing = keys.keyboard_taken();
        let key = |key: &str| !typing && (keys.key_down(key) || keys.key_just_pressed(key));
        match self {
            Self::Key(name) => f32::from(u8::from(key(name))),
            Self::Chord(chord) => f32::from(u8::from(!typing && chord.held(keys, command_is_meta))),
            Self::Mouse(button) => f32::from(u8::from(
                keys.mouse_down(*button) || keys.mouse_just_pressed(*button),
            )),
            Self::Pad(button) => f32::from(u8::from(
                pads.pads()
                    .iter()
                    .any(|pad| pad.is_down(button) || pad.just_pressed(button)),
            )),
            Self::Axis { name, half } => {
                // Any pad, because a game with one player does not care which
                // controller the value came from.
                let raw = pads
                    .pads()
                    .iter()
                    .map(|pad| pad.axis(name))
                    .fold(
                        0.0_f32,
                        |best, v| {
                            if v.abs() > best.abs() { v } else { best }
                        },
                    );
                match half {
                    Half::Both => raw,
                    Half::Positive => raw.max(0.0),
                    Half::Negative => (-raw).max(0.0),
                }
            }
            Self::KeyPair(low, high) => {
                f32::from(u8::from(key(high))) - f32::from(u8::from(key(low)))
            }
        }
    }

    /// The spelling this binding was parsed from, for `input.bindings` and
    /// for the file rebindings are saved to.
    fn text(&self) -> String {
        match self {
            Self::Key(key) => key.clone(),
            Self::Mouse(0) => String::from("mouse:left"),
            Self::Mouse(1) => String::from("mouse:right"),
            Self::Mouse(2) => String::from("mouse:middle"),
            Self::Mouse(3) => String::from("mouse:back"),
            Self::Mouse(_) => String::from("mouse:forward"),
            Self::Pad(button) => format!("gamepad:{button}"),
            Self::Axis { name, half } => match half {
                Half::Both => format!("axis:{name}"),
                Half::Positive => format!("axis:{name}+"),
                Half::Negative => format!("axis:{name}-"),
            },
            Self::KeyPair(low, high) => format!("keys:{low},{high}"),
            Self::Chord(chord) => chord.text(),
        }
    }
}

/// One action's value, this frame and last, so an edge is a comparison rather
/// than a special case per binding kind: a stick pushed past the threshold
/// fires `just_pressed` exactly as a key does.
#[derive(Clone, Copy, Default)]
struct ActionState {
    value: f32,
    previous: f32,
}

/// Every action a project declares, with what each is bound to now.
///
/// Loaded on the first tick rather than at plugin build: the manifest is read
/// when the project loads, which is after every plugin has been added.
#[derive(Default)]
pub struct InputActions {
    bound: BTreeMap<String, Vec<Binding>>,
    state: BTreeMap<String, ActionState>,
    /// Actions the player rebound, kept apart from the project's so
    /// `reset_bindings` has something to go back to.
    overrides: BTreeMap<String, Vec<Binding>>,
    /// What a touch control or a script put into an action this frame,
    /// without a binding: Godot's `InputEventAction`, which is how a
    /// `TouchScreenButton` presses `jump` on a project that bound `jump` to
    /// the space bar and never mentioned touch. Filled before [`tick`] and
    /// emptied by it, so it lasts exactly one frame.
    fed: BTreeMap<String, f32>,
    /// The table a host declared for the project it runs, which a reset goes
    /// back to rather than the host's own manifest.
    declared: Option<BTreeMap<String, Vec<Binding>>>,
    /// Whether `cmd` was ⌘ on the machine that made the loaded recording,
    /// read in place of this machine's only while it plays.
    replayed_command_is_meta: Option<bool>,
    loaded: bool,
}

impl InputActions {
    /// Action names, in a stable order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.bound.keys().map(String::as_str)
    }

    /// What `name` is bound to now, as the strings a project file would use.
    pub fn bindings(&self, name: &str) -> Vec<String> {
        self.bound
            .get(name)
            .map(|list| list.iter().map(Binding::text).collect())
            .unwrap_or_default()
    }

    /// -1..1, the contribution furthest from rest. A key beats a resting
    /// stick; a stick pushed hard beats a key that is not down.
    pub fn value(&self, name: &str) -> f32 {
        self.state.get(name).map_or(0.0, |s| s.value)
    }

    pub fn is_down(&self, name: &str) -> bool {
        self.value(name).abs() >= PRESSED
    }

    pub fn just_pressed(&self, name: &str) -> bool {
        self.state
            .get(name)
            .is_some_and(|s| s.value.abs() >= PRESSED && s.previous.abs() < PRESSED)
    }

    pub fn just_released(&self, name: &str) -> bool {
        self.state
            .get(name)
            .is_some_and(|s| s.value.abs() < PRESSED && s.previous.abs() >= PRESSED)
    }

    pub fn is_declared(&self, name: &str) -> bool {
        self.bound.contains_key(name)
    }

    /// Whether any action reads one of `keys` on its own, without a modifier.
    pub fn binds_any_key(&self, keys: &[&str]) -> bool {
        self.bound.values().flatten().any(|binding| match binding {
            Binding::Key(key) => keys.contains(&key.as_str()),
            Binding::KeyPair(low, high) => {
                keys.contains(&low.as_str()) || keys.contains(&high.as_str())
            }
            _ => false,
        })
    }

    /// Put a value into an action for this frame, as if a binding had
    /// produced it. The furthest from rest wins, so two controls feeding one
    /// action behave like two bindings on it.
    ///
    /// An action nothing declared still answers: a scene may carry its own
    /// controls into a project whose manifest never named them.
    pub fn feed(&mut self, name: &str, value: f32) {
        let slot = self.fed.entry(name.to_string()).or_insert(0.0);
        if value.abs() > slot.abs() {
            *slot = value;
        }
    }

    /// Declare the project's actions outright, replacing what was declared
    /// before and keeping the player's own rebindings on top.
    ///
    /// For a host running a project other than its own: the editor, whose
    /// `project.toml` is the editor's and not the game's, so without this
    /// every action a played game asks for reads zero.
    pub(crate) fn declare(&mut self, actions: BTreeMap<String, Vec<Binding>>) {
        self.declared = Some(actions.clone());
        self.bound = actions;
        for (name, bindings) in &self.overrides {
            self.bound.insert(name.clone(), bindings.clone());
        }
        self.loaded = true;
    }

    /// Rebind one action, replacing every binding it had. An unparseable
    /// string is refused so a rebinding screen can say so.
    pub fn rebind(&mut self, name: &str, bindings: &[String]) -> Result<(), String> {
        let parsed = bindings
            .iter()
            .map(|b| Binding::parse(b))
            .collect::<Result<Vec<_>, _>>()?;
        self.overrides.insert(name.to_string(), parsed.clone());
        self.bound.insert(name.to_string(), parsed);
        Ok(())
    }

    /// Drop every rebinding, going back to the table a host declared for the
    /// project it runs, or else to `manifest`, the project's own.
    fn reset(&mut self, manifest: impl FnOnce() -> BTreeMap<String, Vec<Binding>>) {
        self.overrides.clear();
        self.bound = self.declared.clone().unwrap_or_else(manifest);
    }
}

/// Recompute every action from this frame's raw input.
///
/// Runs in `Stage::First`, after the gamepad poll and after a replay has
/// restored the recorded snapshot: which is what makes a replayed action
/// identical to the one that was played, edges included.
pub(crate) fn tick(eng: &Engine) {
    let actions = eng.resource::<InputActions>();
    ensure_loaded(eng);
    let command_is_meta = command_is_meta(eng);
    let keys = eng.resource::<InputSnapshot>();
    let pads = eng.resource::<GamepadState>();
    let keys = keys.borrow();
    let pads = pads.borrow();
    let mut actions = actions.borrow_mut();
    let InputActions {
        bound, state, fed, ..
    } = &mut *actions;
    // Every action with a binding, and every action only a control fed. The
    // second set is what lets a scene carry its own controls.
    let names: Vec<&String> = bound
        .keys()
        .chain(fed.keys().filter(|name| !bound.contains_key(*name)))
        .collect();
    let mut next: Vec<(String, f32)> = Vec::with_capacity(names.len());
    for name in names {
        let bound_value = bound.get(name).map_or(0.0, |bindings| {
            bindings
                .iter()
                .map(|b| b.value(&keys, &pads, command_is_meta))
                .fold(
                    0.0_f32,
                    |best, v| if v.abs() > best.abs() { v } else { best },
                )
        });
        let value = match fed.get(name) {
            Some(v) if v.abs() > bound_value.abs() => *v,
            _ => bound_value,
        };
        next.push((name.clone(), value));
    }
    for (name, value) in next {
        // Looked up before inserting: the entry is there after the first
        // frame, and `entry` would clone the name on every one.
        let slot = match state.get_mut(&name) {
            Some(slot) => slot,
            None => state.entry(name).or_default(),
        };
        slot.previous = slot.value;
        slot.value = value;
    }
    // One frame, like a key's edge: a control that stopped feeding stops
    // holding the action down.
    fed.clear();
}

/// Load the project's table and the player's rebindings over it, once.
///
/// Lazy because the manifest is read when the project loads, which is after
/// every plugin has been built, and because a recording's header may have
/// put a table here first, in which case there is nothing to load.
fn ensure_loaded(eng: &Engine) {
    let actions = eng.resource::<InputActions>();
    if actions.borrow().loaded {
        return;
    }
    let loaded = load(eng);
    let mut actions = actions.borrow_mut();
    actions.bound = loaded;
    actions.loaded = true;
    apply_saved_rebindings(eng, &mut actions);
}

/// What a recording carries, so a replay derives its actions from the
/// bindings that were in force when it was made.
///
/// Every binding, not only the rebound ones: the project's table can change
/// between recording and replay too.
fn capture_bindings(eng: &Engine) -> serde_json::Value {
    ensure_loaded(eng);
    let actions = eng.resource::<InputActions>();
    let actions = actions.borrow();
    let table: BTreeMap<&str, Vec<String>> = actions
        .names()
        .map(|name| (name, actions.bindings(name)))
        .collect();
    serde_json::to_value(table).unwrap_or(serde_json::Value::Null)
}

/// Put a recording's bindings in front of the session, and mark the table
/// loaded so nothing overwrites them with this machine's.
fn restore_bindings(eng: &Engine, value: &serde_json::Value) {
    let Ok(table) = BTreeMap::<String, Vec<String>>::deserialize(value) else {
        tracing::warn!("the recording's input bindings did not parse; using this project's");
        return;
    };
    let actions = eng.resource::<InputActions>();
    let mut actions = actions.borrow_mut();
    actions.bound.clear();
    actions.overrides.clear();
    actions.state.clear();
    actions.loaded = true;
    for (name, bindings) in table {
        if let Err(why) = actions.rebind(&name, &bindings) {
            tracing::warn!("recorded binding for '{name}': {why}");
        }
    }
    // `rebind` files everything as an override; a replay's table is not the
    // player's, so it must not be written back to their file.
    actions.overrides.clear();
}

/// Whether `cmd` is ⌘: as the machine that made a playing recording had it,
/// else as this one has it.
fn command_is_meta(eng: &Engine) -> bool {
    let replayed = eng
        .resource::<InputActions>()
        .borrow()
        .replayed_command_is_meta;
    replayed
        .filter(|_| balaur_core::replay::is_playing(eng))
        .unwrap_or_else(|| eng.resource::<InputSnapshot>().borrow().command_is_meta())
}

fn capture_command_key(eng: &Engine) -> serde_json::Value {
    command_is_meta(eng).into()
}

fn restore_command_key(eng: &Engine, value: &serde_json::Value) {
    let Some(meta) = value.as_bool() else {
        tracing::warn!("the recording's command key is not a bool; using this machine's");
        return;
    };
    eng.resource::<InputActions>()
        .borrow_mut()
        .replayed_command_is_meta = Some(meta);
}

/// Register the header seam. Called from the plugin's `build`.
pub(crate) fn add_replay_setup(reg: &mut balaur_plugin::Registry<'_>) {
    reg.add_replay_setup("input_bindings", capture_bindings, restore_bindings);
    reg.add_replay_setup(
        words::replay::COMMAND_IS_META,
        capture_command_key,
        restore_command_key,
    );
}

/// The `[input.actions]` table of the project's manifest.
///
/// A binding that does not parse is reported and dropped; an action with no
/// usable binding still exists, reading zero, because a game asking for it
/// should get a neutral answer rather than a crash.
fn load(eng: &Engine) -> BTreeMap<String, Vec<Binding>> {
    // Resolved, so `[override.mobile.input.actions]` rebinds an action on a
    // phone and leaves the rest as the file has them.
    let table = balaur_core::settings::table(eng, "input/actions");
    let declared: BTreeMap<String, Vec<String>> = match toml::Value::Table(table).try_into() {
        Ok(declared) => declared,
        Err(err) => {
            tracing::warn!("project.toml [input.actions]: {err}; no actions declared");
            return BTreeMap::new();
        }
    };
    let mut out = BTreeMap::new();
    for (name, bindings) in declared {
        let mut parsed = Vec::with_capacity(bindings.len());
        for text in &bindings {
            match Binding::parse(text) {
                Ok(binding) => parsed.push(binding),
                Err(why) => tracing::warn!("action '{name}': {why}"),
            }
        }
        out.insert(name, parsed);
    }
    out
}

/// Where a player's rebindings live: beside their saves, not in the project.
fn bindings_path(eng: &Engine) -> PathBuf {
    balaur_core::engine_api::user_data_dir_of(eng).join("bindings.toml")
}

fn apply_saved_rebindings(eng: &Engine, actions: &mut InputActions) {
    let path = bindings_path(eng);
    let Ok(bytes) = balaur_core::files::backend(eng).read(&path) else {
        return;
    };
    let source = String::from_utf8_lossy(&bytes);
    let saved: BTreeMap<String, Vec<String>> = match toml::from_str(&source) {
        Ok(saved) => saved,
        Err(err) => {
            tracing::warn!("{}: {err}; ignoring the saved bindings", path.display());
            return;
        }
    };
    for (name, bindings) in saved {
        if let Err(why) = actions.rebind(&name, &bindings) {
            tracing::warn!("saved binding for '{name}': {why}");
        }
    }
}

/// Write every rebinding to the user data directory. Called after each
/// `input.bind`, because a rebinding screen that loses an edit on a crash is
/// worse than a file write per click.
fn save_rebindings(eng: &Engine, actions: &InputActions) {
    let table: BTreeMap<&str, Vec<String>> = actions
        .overrides
        .iter()
        .map(|(name, list)| (name.as_str(), list.iter().map(Binding::text).collect()))
        .collect();
    let path = bindings_path(eng);
    let encoded = match toml::to_string(&table) {
        Ok(encoded) => encoded,
        Err(err) => {
            tracing::error!("encoding rebindings: {err}");
            return;
        }
    };
    let fs = balaur_core::files::backend(eng);
    if let Some(parent) = path.parent()
        && let Err(err) = fs.mkdir(parent)
    {
        tracing::error!("creating {}: {err}", parent.display());
        return;
    }
    if let Err(err) = fs.write(&path, encoded.as_bytes()) {
        tracing::error!("writing {}: {err}", path.display());
    }
}

/// Warn once per action nobody declared, the way an unknown key does.
fn check_action(eng: &Engine, name: &str) {
    // A script's `init` asks before the first tick has loaded the table.
    ensure_loaded(eng);
    if eng.resource::<InputActions>().borrow().is_declared(name) {
        return;
    }
    if balaur_core::logbuf::first_time("input action", name) {
        tracing::warn!(
            action = name,
            "no such action in [input.actions]; it reads 0"
        );
    }
}

/// `input.action_*`, `input.actions`, `input.bind`.
pub(crate) fn install_actions(m: &mut Module<Engine>) {
    use balaur_script::Value;

    m.describe(&[
        (ACTIONS, &[], "() -> [string]", "Every action `[input.actions]` declares, so a rebinding screen can list them."),
        (ACTION_VALUE, &[], "", "How far the action is pushed, -1 to 1; a key answers 0 or 1, a stick or `keys:KeyA,KeyD` the whole range."),
        (ACTION_DOWN, &[], "", "Whether the action is held down now."),
        (ACTION_JUST_PRESSED, &[], "", "Whether the action went down this frame."),
        (ACTION_JUST_RELEASED, &[], "", "Whether the action came up this frame."),
        (BINDINGS, &[], "(action: string) -> [string]", "What the action is bound to now, whether from the project or from the player's own rebinding."),
        (BIND, &[], "(action: string, bindings: [string])", "Rebind the action to a list of bindings, spelled as `[input.actions]` spells them, replacing what it had and saving to the user data directory."),
        (RESET_BINDINGS, &[], "", "Drop every saved rebinding and go back to what the project declared."),
        (SET_ACTION_VALUE, &[], "(name: string, value: float)", "Put a value into an action for one frame without a binding, the way a `touch_button` does; the furthest from rest wins where something else feeds the same action. Takes effect on the next tick, since actions derive at the top of one."),
    ]);

    // Godot's `parse_input_event` with an `InputEventAction`, and the seam a
    // `touch_button` goes through: an action gains a source without gaining a
    // binding, so a project that never mentioned touch still answers.
    m.function(
        SET_ACTION_VALUE,
        |eng: &Engine, (name, value): (String, f32)| {
            eng.resource::<InputActions>()
                .borrow_mut()
                .feed(&name, value.clamp(-1.0, 1.0));
            Ok(())
        },
    )
    .effect(Effect::External);
    // Every declared action, so a rebinding screen can list them.
    m.function(ACTIONS, |eng: &Engine, ()| {
        ensure_loaded(eng);
        let actions = eng.resource::<InputActions>();
        let names = actions.borrow().names().map(Value::text).collect();
        Ok(Value::List(names))
    })
    .effect(Effect::Reads);
    // -1..1. A digital binding reads 0 or 1; `keys:KeyA,KeyD` and an axis read the
    // whole range, so one action serves a key, a stick and a d-pad at once.
    m.function(ACTION_VALUE, |eng: &Engine, name: String| {
        check_action(eng, &name);
        let v = eng.resource::<InputActions>().borrow().value(&name);
        Ok(v)
    })
    .effect(Effect::Reads);
    m.function(ACTION_DOWN, |eng: &Engine, name: String| {
        check_action(eng, &name);
        let v = eng.resource::<InputActions>().borrow().is_down(&name);
        Ok(v)
    })
    .effect(Effect::Reads);
    m.function(ACTION_JUST_PRESSED, |eng: &Engine, name: String| {
        check_action(eng, &name);
        let v = eng.resource::<InputActions>().borrow().just_pressed(&name);
        Ok(v)
    })
    .effect(Effect::Reads);
    m.function(ACTION_JUST_RELEASED, |eng: &Engine, name: String| {
        check_action(eng, &name);
        let v = eng.resource::<InputActions>().borrow().just_released(&name);
        Ok(v)
    })
    .effect(Effect::Reads);
    // What the action is bound to now, project declaration or rebinding both.
    m.function(BINDINGS, |eng: &Engine, name: String| {
        check_action(eng, &name);
        let list = eng.resource::<InputActions>().borrow().bindings(&name);
        Ok(Value::List(list.into_iter().map(Value::text).collect()))
    })
    .effect(Effect::Reads);
    // `input.bind("jump", ["gamepad:north"])`. Replaces what the action had
    // and saves to the user data directory.
    install_rebinding(m);
}

/// The half a player drives rather than the project: `bind` and the reset
/// that undoes every one of them.
/// Declare a hosted project's `[input]` table: its actions, and the
/// emulation and gesture settings beside them.
///
/// For a host running a project other than its own. The editor's engine read
/// the *editor's* `project.toml`, so without this every action a played game
/// asks for reads zero.
pub fn declare_manifest(eng: &Engine, input: &toml::Value) -> anyhow::Result<()> {
    if let Some(actions) = input.get(ACTIONS).and_then(toml::Value::as_table) {
        let mut declared = BTreeMap::new();
        for (name, value) in actions {
            let texts: Vec<&str> = match value {
                toml::Value::String(one) => vec![one.as_str()],
                toml::Value::Array(many) => many.iter().filter_map(toml::Value::as_str).collect(),
                _ => continue,
            };
            let mut parsed = Vec::with_capacity(texts.len());
            for text in texts {
                match Binding::parse(text) {
                    Ok(binding) => parsed.push(binding),
                    Err(why) => tracing::warn!("action '{name}': {why}"),
                }
            }
            declared.insert(name.clone(), parsed);
        }
        eng.resource::<InputActions>()
            .borrow_mut()
            .declare(declared);
    }
    crate::settings::declare(eng, input.clone())
}

fn install_rebinding(m: &mut Module<Engine>) {
    use balaur_script::Value;

    m.function(BIND, |eng: &Engine, (name, bindings): (String, Value)| {
        let Value::List(many) = bindings else {
            anyhow::bail!("bindings are a list, got {}", bindings.type_name());
        };
        let bindings = many
            .into_iter()
            .map(|v| match v {
                Value::Str(s) => Ok(s),
                other => Err(anyhow::anyhow!(
                    "a binding is a string, got {}",
                    other.type_name()
                )),
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let actions = eng.resource::<InputActions>();
        actions
            .borrow_mut()
            .rebind(&name, &bindings)
            .map_err(|why| anyhow::anyhow!("{why}"))?;
        save_rebindings(eng, &actions.borrow());
        Ok(())
    })
    .effect(Effect::External);
    // Back to what the project declared, and the saved file with it.
    m.function(RESET_BINDINGS, |eng: &Engine, ()| {
        let actions = eng.resource::<InputActions>();
        actions.borrow_mut().reset(|| load(eng));
        save_rebindings(eng, &actions.borrow());
        Ok(())
    })
    .effect(Effect::External);
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Binding, InputActions};
    use crate::InputSnapshot;
    use crate::gamepad::GamepadState;

    #[test]
    fn every_mouse_button_writes_back_the_name_it_was_read_from() {
        for name in ["left", "right", "middle", "back", "forward"] {
            let text = format!("mouse:{name}");
            assert_eq!(Binding::parse(&text).unwrap().text(), text);
        }
    }

    fn table(name: &str, key: &str) -> BTreeMap<String, Vec<Binding>> {
        BTreeMap::from([(name.to_string(), vec![Binding::parse(key).unwrap()])])
    }

    fn holding(keys: &[&str], command_is_meta: bool) -> InputSnapshot {
        let mut input = InputSnapshot::default();
        input.set_command_is_meta(command_is_meta);
        for key in keys {
            input.key_event(key, true);
        }
        input
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_binding_to_a_pad_opens_the_pads_and_a_key_does_not() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static OPENED: AtomicU32 = AtomicU32::new(0);
        fn open(_: &[String]) -> std::sync::Arc<crate::pad_thread::Hub> {
            OPENED.fetch_add(1, Ordering::SeqCst);
            std::sync::Arc::default()
        }
        let mut pads = GamepadState::opening_with(open);
        let input = InputSnapshot::default();
        let settings = crate::settings::PadSettings::default();
        let _ = Binding::parse("Space").unwrap().value(&input, &pads, false);
        pads.poll(1.0 / 60.0, &settings);
        assert_eq!(OPENED.load(Ordering::SeqCst), 0, "a key asks for no pad");
        let _ = Binding::parse("axis:left_x")
            .unwrap()
            .value(&input, &pads, false);
        pads.poll(1.0 / 60.0, &settings);
        assert_eq!(OPENED.load(Ordering::SeqCst), 1, "a stick binding asks");
    }

    fn fires(binding: &str, input: &InputSnapshot) -> bool {
        Binding::parse(binding).unwrap().value(
            input,
            &GamepadState::default(),
            input.command_is_meta(),
        ) > 0.5
    }

    #[test]
    fn a_chord_fires_with_exactly_its_modifiers() {
        assert!(fires("cmd+KeyS", &holding(&["MetaLeft", "KeyS"], true)));
        assert!(!fires(
            "cmd+KeyS",
            &holding(&["MetaLeft", "ShiftLeft", "KeyS"], true)
        ));
        assert!(fires(
            "cmd+shift+KeyS",
            &holding(&["MetaLeft", "ShiftLeft", "KeyS"], true)
        ));
        assert!(!fires("cmd+KeyS", &holding(&["KeyS"], true)));
    }

    #[test]
    fn cmd_is_control_where_the_platform_has_no_command_key() {
        assert!(fires("cmd+KeyZ", &holding(&["ControlLeft", "KeyZ"], false)));
        assert!(!fires("cmd+KeyZ", &holding(&["ControlLeft", "KeyZ"], true)));
        assert!(fires("ctrl+KeyZ", &holding(&["ControlLeft", "KeyZ"], true)));
    }

    #[test]
    fn a_chord_reads_back_as_it_was_written() {
        let binding = Binding::parse("cmd+shift+KeyS").unwrap();
        assert_eq!(binding.text(), "cmd+shift+KeyS");
        assert!(Binding::parse("hyper+KeyS").is_err());
        assert!(Binding::parse("cmd+Nope").is_err());
    }

    #[test]
    fn a_key_binding_reads_nothing_while_a_text_field_holds_the_keyboard() {
        let mut input = holding(&["Delete", "MetaLeft", "KeyS"], true);
        input.set_keyboard_taken(true);
        assert!(!fires("Delete", &input), "typing deleted the selection");
        assert!(!fires("cmd+KeyS", &input));
        input.set_keyboard_taken(false);
        assert!(fires("Delete", &input));
    }

    // The editor declares a played game's table; resetting must not hand the
    // game the editor's own actions.
    #[test]
    fn a_reset_goes_back_to_the_table_a_host_declared() {
        let mut actions = InputActions::default();
        actions.declare(table("jump", "KeyJ"));
        actions.rebind("jump", &[String::from("KeyK")]).unwrap();
        actions.reset(|| table("jump", "Space"));
        assert_eq!(actions.bindings("jump"), ["KeyJ"]);
    }

    #[test]
    fn with_nothing_declared_a_reset_goes_back_to_the_manifest() {
        let mut actions = InputActions::default();
        actions.rebind("jump", &[String::from("KeyK")]).unwrap();
        actions.reset(|| table("jump", "Space"));
        assert_eq!(actions.bindings("jump"), ["Space"]);
    }
}
