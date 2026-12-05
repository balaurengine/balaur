//! OS events into the input snapshot: one pump per frame, and the key names
//! the input plugin knows.

use balaur_core::App;
use balaur_input::InputSnapshot;
use kiss3d::event::{Action, ImeEvent, TouchAction, WindowEvent};
use kiss3d::window::Window;

/// Feed this frame's OS events into the input resource (if the input plugin
/// is installed). Answers whether any arrived; without the plugin nothing
/// counts them, so it answers as though one did.
pub(crate) fn pump_input(app: &App, window: &Window) -> bool {
    // A screen reader's request is input too: a lazy UI owes it a pass.
    let heard = crate::access::hear_reader(&app.engine, window);
    let Some(input) = app.engine.try_resource::<InputSnapshot>() else {
        // The display's own word still counts with no input to feed.
        for event in window.events().iter() {
            crate::device::hear(&event.value);
        }
        return true;
    };
    #[cfg(target_family = "wasm")]
    balaur_input::set_command_is_meta(&app.engine, apple_browser());
    let mut input = input.borrow_mut();
    input.begin_frame();
    // As the last pass left it: a field focused there keeps this frame's keys
    // from firing actions.
    input.set_keyboard_taken(window.is_egui_capturing_keyboard());
    input.hold_mouse(window.is_cursor_held());
    let mut seen = heard;
    let mut closing = false;
    for mut event in window.events().iter() {
        seen = true;
        crate::device::hear(&event.value);
        if matches!(
            event.value,
            WindowEvent::Key(_, Action::Press, _)
                | WindowEvent::MouseButton(_, Action::Press, _)
                | WindowEvent::Touch(_, _, _, TouchAction::Start, _)
        ) && app
            .engine
            .try_resource::<balaur_core::UserActivation>()
            .is_none()
        {
            app.engine.insert_resource(balaur_core::UserActivation);
        }
        match event.value {
            WindowEvent::Key(key, action, _) => {
                if let Some(code) = key_code(key) {
                    input.key_event(code, action == Action::Press);
                }
            }
            WindowEvent::MouseButton(button, action, _) => {
                let idx = button as usize;
                match action {
                    Action::Press => input.mouse_button_event(idx, true),
                    Action::Release => input.mouse_button_event(idx, false),
                }
            }
            WindowEvent::Char(c) | WindowEvent::CharModifiers(c, _) => {
                // Control characters are key presses that produced no text.
                if !c.is_control() {
                    input.char_event(c);
                }
            }
            WindowEvent::CursorPos(x, y, _) => input.set_mouse_pos(x as f32, y as f32),
            WindowEvent::CursorEnter(false) => input.mouse_exited(),
            WindowEvent::MouseMotion(dx, dy) => input.add_mouse_motion(dx as f32, dy as f32),
            WindowEvent::Scroll(dx, dy, _) => input.add_scroll(dx as f32, dy as f32),
            WindowEvent::Touch(id, x, y, action, _) => {
                let phase = match action {
                    TouchAction::Start => balaur_input::TouchPhase::Start,
                    TouchAction::Move => balaur_input::TouchPhase::Move,
                    TouchAction::End => balaur_input::TouchPhase::End,
                    TouchAction::Cancel => balaur_input::TouchPhase::Cancel,
                };
                input.touch_event(id, x as f32, y as f32, phase);
            }
            WindowEvent::Focus(focused) => crate::device::set_focused(app, focused),
            WindowEvent::Iconify(hidden) => crate::device::set_suspended(app, hidden),
            WindowEvent::LowMemory => crate::device::warn_low_memory(app),
            // Ours to answer: kiss3d would close the window on it, past any
            // script's `engine::hold_quit`.
            WindowEvent::Close => {
                event.inhibited = true;
                closing = true;
            }
            _ => {}
        }
    }
    // A preedit shows under the caret; a commit is typed like any character.
    for ime in window.ime_events() {
        match ime {
            ImeEvent::Preedit { text, .. } => input.set_composing(&text),
            ImeEvent::Commit(text) => {
                input.set_composing("");
                for c in text.chars().filter(|c| !c.is_control()) {
                    input.char_event(c);
                }
            }
            ImeEvent::Enabled | ImeEvent::Disabled => input.set_composing(""),
        }
    }
    // Dragging a file onto the window needs a desktop with a file manager;
    // kiss3d has no such event on mobile.
    #[cfg(not(mobile))]
    for path in window.dropped_files() {
        seen = true;
        input.file_drop_event(path.to_string_lossy().into_owned());
    }
    // What a page handed over is the reader's to give, as a dropped file is:
    // `fs` may read the folder it was written to.
    for path in balaur_input::take_handed() {
        seen = true;
        if let Some(folder) = std::path::Path::new(&path).parent() {
            balaur_core::file_api::add_root(&app.engine, folder);
        }
        input.file_drop_event(path);
    }
    // Outside the borrow above: a handler reading input would re-enter that
    // `RefCell`. A handler holds the close to ask about unsaved work first.
    drop(input);
    if closing {
        close_asked(app);
    }
    seen
}

/// The window was asked to close: every script hears it, and the app goes
/// unless one held it. Only a hold asked while this close is heard counts.
fn close_asked(app: &App) {
    app.engine.take_quit_held();
    if let Some(host) = app.engine.script_host() {
        host.announce(balaur_core::hooks::ON_QUIT_REQUESTED, &[]);
    }
    if !app.engine.take_quit_held() {
        app.engine.request_quit();
    }
}

/// Whether the page runs on an Apple platform, where `cmd` is ⌘: a browser
/// says only through its user agent, and iPadOS calls itself a Mac.
#[cfg(target_family = "wasm")]
fn apple_browser() -> bool {
    thread_local! {
        static APPLE: bool = web_sys::window()
            .and_then(|window| window.navigator().user_agent().ok())
            .is_some_and(|agent| ["Mac", "iPhone", "iPad"].iter().any(|name| agent.contains(name)));
    }
    APPLE.with(|apple| *apple)
}

/// The W3C `KeyboardEvent.code` for a key kiss3d reports, which is the name
/// `balaur_input` keeps. `None` for a key with no code, which no binding can
/// name.
fn key_code(key: kiss3d::event::Key) -> Option<&'static str> {
    typing_code(key)
        .or_else(|| control_code(key))
        .or_else(|| system_code(key))
}

/// Letters, digits, punctuation and the space bar.
fn typing_code(key: kiss3d::event::Key) -> Option<&'static str> {
    use kiss3d::event::Key;
    Some(match key {
        Key::Key0 => "Digit0",
        Key::Key1 => "Digit1",
        Key::Key2 => "Digit2",
        Key::Key3 => "Digit3",
        Key::Key4 => "Digit4",
        Key::Key5 => "Digit5",
        Key::Key6 => "Digit6",
        Key::Key7 => "Digit7",
        Key::Key8 => "Digit8",
        Key::Key9 => "Digit9",
        Key::A => "KeyA",
        Key::B => "KeyB",
        Key::C => "KeyC",
        Key::D => "KeyD",
        Key::E => "KeyE",
        Key::F => "KeyF",
        Key::G => "KeyG",
        Key::H => "KeyH",
        Key::I => "KeyI",
        Key::J => "KeyJ",
        Key::K => "KeyK",
        Key::L => "KeyL",
        Key::M => "KeyM",
        Key::N => "KeyN",
        Key::O => "KeyO",
        Key::P => "KeyP",
        Key::Q => "KeyQ",
        Key::R => "KeyR",
        Key::S => "KeyS",
        Key::T => "KeyT",
        Key::U => "KeyU",
        Key::V => "KeyV",
        Key::W => "KeyW",
        Key::X => "KeyX",
        Key::Y => "KeyY",
        Key::Z => "KeyZ",
        Key::Space => "Space",
        Key::AbntC1 => "IntlRo",
        Key::Apostrophe => "Quote",
        Key::Backslash => "Backslash",
        Key::Comma => "Comma",
        Key::Equals => "Equal",
        Key::Grave => "Backquote",
        Key::LBracket => "BracketLeft",
        Key::Minus => "Minus",
        Key::OEM102 => "IntlBackslash",
        Key::Period => "Period",
        Key::RBracket => "BracketRight",
        Key::Semicolon => "Semicolon",
        Key::Slash => "Slash",
        Key::Yen => "IntlYen",
        _ => return None,
    })
}

/// Function, navigation and editing keys, and the numeric keypad.
fn control_code(key: kiss3d::event::Key) -> Option<&'static str> {
    use kiss3d::event::Key;
    Some(match key {
        Key::Escape => "Escape",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::F13 => "F13",
        Key::F14 => "F14",
        Key::F15 => "F15",
        Key::F16 => "F16",
        Key::F17 => "F17",
        Key::F18 => "F18",
        Key::F19 => "F19",
        Key::F20 => "F20",
        Key::F21 => "F21",
        Key::F22 => "F22",
        Key::F23 => "F23",
        Key::F24 => "F24",
        Key::Snapshot => "PrintScreen",
        Key::Scroll => "ScrollLock",
        Key::Pause => "Pause",
        Key::Insert => "Insert",
        Key::Home => "Home",
        Key::Delete => "Delete",
        Key::End => "End",
        Key::PageDown => "PageDown",
        Key::PageUp => "PageUp",
        Key::Left => "ArrowLeft",
        Key::Up => "ArrowUp",
        Key::Right => "ArrowRight",
        Key::Down => "ArrowDown",
        Key::Back => "Backspace",
        Key::Return => "Enter",
        Key::Numlock => "NumLock",
        Key::Numpad0 => "Numpad0",
        Key::Numpad1 => "Numpad1",
        Key::Numpad2 => "Numpad2",
        Key::Numpad3 => "Numpad3",
        Key::Numpad4 => "Numpad4",
        Key::Numpad5 => "Numpad5",
        Key::Numpad6 => "Numpad6",
        Key::Numpad7 => "Numpad7",
        Key::Numpad8 => "Numpad8",
        Key::Numpad9 => "Numpad9",
        Key::Add => "NumpadAdd",
        Key::Apps => "ContextMenu",
        Key::Capital => "CapsLock",
        Key::Decimal => "NumpadDecimal",
        Key::Divide => "NumpadDivide",
        Key::Multiply => "NumpadMultiply",
        Key::NumpadComma => "NumpadComma",
        Key::NumpadEnter => "NumpadEnter",
        Key::NumpadEquals => "NumpadEqual",
        Key::Subtract => "NumpadSubtract",
        Key::Tab => "Tab",
        _ => return None,
    })
}

/// Modifiers, media and browser keys, and the IME keys.
fn system_code(key: kiss3d::event::Key) -> Option<&'static str> {
    use kiss3d::event::Key;
    Some(match key {
        Key::Convert => "Convert",
        Key::Kana => "KanaMode",
        Key::LAlt => "AltLeft",
        Key::LControl => "ControlLeft",
        Key::LShift => "ShiftLeft",
        Key::LWin => "MetaLeft",
        Key::Mail => "LaunchMail",
        Key::MediaSelect => "MediaSelect",
        Key::MediaStop => "MediaStop",
        Key::Mute => "AudioVolumeMute",
        Key::NavigateForward => "BrowserForward",
        Key::NavigateBackward => "BrowserBack",
        Key::NextTrack => "MediaTrackNext",
        Key::NoConvert => "NonConvert",
        Key::PlayPause => "MediaPlayPause",
        Key::Power => "Power",
        Key::PrevTrack => "MediaTrackPrevious",
        Key::RAlt => "AltRight",
        Key::RControl => "ControlRight",
        Key::RShift => "ShiftRight",
        Key::RWin => "MetaRight",
        Key::Sleep => "Sleep",
        Key::VolumeDown => "AudioVolumeDown",
        Key::VolumeUp => "AudioVolumeUp",
        Key::Wake => "WakeUp",
        Key::WebHome => "BrowserHome",
        Key::WebRefresh => "BrowserRefresh",
        Key::WebSearch => "BrowserSearch",
        Key::Copy => "Copy",
        Key::Paste => "Paste",
        Key::Cut => "Cut",
        _ => return None,
    })
}

#[cfg(test)]
mod key_code_tests {
    use super::key_code;
    use kiss3d::event::Key;

    #[test]
    fn every_code_the_backend_reports_is_a_key_scripts_can_name() {
        for key in [
            Key::Space,
            Key::Return,
            Key::A,
            Key::Key1,
            Key::LShift,
            Key::RWin,
            Key::Capital,
            Key::Apps,
            Key::Decimal,
            Key::OEM102,
        ] {
            let code = key_code(key).expect("a key games use has a code");
            assert!(
                balaur_input::is_known_key(code),
                "{code} is not in balaur_input's table"
            );
        }
        assert_eq!(key_code(Key::A), Some("KeyA"));
        assert_eq!(key_code(Key::Return), Some("Enter"));
        assert_eq!(key_code(Key::Unknown), None);
    }
}
