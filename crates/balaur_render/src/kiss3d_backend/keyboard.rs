//! The on-screen keyboard a field being typed into asks for, raised on the
//! window: the field's input and Return key as kiss3d's hints, and on
//! Android the shim's text view standing in for NativeActivity's, whose
//! edits are fed back into the window as typing.

use kiss3d::event::{EnterKey, InputKind, TextInput};

/// The hints the window reads for the keyboard `asked` for.
pub(super) fn text_input(asked: balaur_ui::Keyboard) -> TextInput {
    use balaur_ui::{EnterKey as Enter, Input};
    TextInput {
        kind: match asked.input {
            Input::Text => InputKind::Text,
            Input::Email => InputKind::Email,
            Input::Number => InputKind::Number,
            Input::Phone => InputKind::Phone,
            Input::Url => InputKind::Url,
            Input::Password => InputKind::Password,
            Input::NewPassword => InputKind::NewPassword,
            Input::Code => InputKind::Code,
        },
        enter: match asked.enter_key {
            Enter::Enter => EnterKey::Enter,
            Enter::Done => EnterKey::Done,
            Enter::Go => EnterKey::Go,
            Enter::Next => EnterKey::Next,
            Enter::Search => EnterKey::Search,
            Enter::Send => EnterKey::Send,
        },
        multiline: asked.multiline,
    }
}

/// Raise or put away the keyboard `asked` for, and on Android feed what the
/// shim's view heard since the last frame.
pub(super) fn follow(window: &kiss3d::window::Window, asked: Option<balaur_ui::Keyboard>) {
    #[cfg(target_os = "android")]
    android::take_over(window);
    window.set_text_input(asked.map(text_input));
}

/// What the keyboard typed since the last frame, into the window.
pub(super) fn feed(window: &kiss3d::window::Window) {
    #[cfg(target_os = "android")]
    android::feed(window);
    #[cfg(not(target_os = "android"))]
    let _ = window;
}

#[cfg(target_os = "android")]
mod android {
    use std::sync::Once;

    use balaur_platform::TextEdit;
    use kiss3d::event::{EnterKey, ImeEvent, InputKind, TextInput, Typed};

    /// Have the shim's view raise the keyboard, the first time one is asked for.
    pub(super) fn take_over(_window: &kiss3d::window::Window) {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| kiss3d::window::set_android_text_input(show));
    }

    fn show(input: Option<TextInput>) {
        let Some(input) = input else {
            balaur_platform::hide_keyboard();
            return;
        };
        let kind = match input.kind {
            InputKind::Text => "text",
            InputKind::Email => "email",
            InputKind::Number => "number",
            InputKind::Phone => "phone",
            InputKind::Url => "url",
            InputKind::Password => "password",
            InputKind::NewPassword => "new_password",
            InputKind::Code => "code",
        };
        let enter = match input.enter {
            EnterKey::Enter => "enter",
            EnterKey::Done => "done",
            EnterKey::Go => "go",
            EnterKey::Next => "next",
            EnterKey::Search => "search",
            EnterKey::Send => "send",
        };
        balaur_platform::show_keyboard(kind, enter, input.multiline);
    }

    pub(super) fn feed(window: &kiss3d::window::Window) {
        for edit in balaur_platform::take_text_edits() {
            window.push_typed(match edit {
                TextEdit::Text(text) => Typed::Text(text),
                TextEdit::Commit(text) => Typed::Ime(ImeEvent::Commit(text)),
                TextEdit::Compose(text) => {
                    let end = text.len();
                    Typed::Ime(ImeEvent::Preedit {
                        text,
                        cursor: Some((end, end)),
                    })
                }
                TextEdit::Backspace => Typed::Backspace,
                TextEdit::Delete => Typed::Delete,
                TextEdit::Enter => Typed::Enter,
            });
        }
    }
}
