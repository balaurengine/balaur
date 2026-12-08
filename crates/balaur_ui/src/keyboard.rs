//! What a field being typed into asks of a phone's keyboard: the keys it
//! shows, what the system may fill in, and the label on its Return key. The
//! words are HTML's, `type`/`inputmode`/`autocomplete` folded into one
//! [`Input`] and `enterkeyhint` as [`EnterKey`], so a field reads as the
//! site's `<input>` does.

use crate::vocabulary::words as w;

/// What a field holds, and so which keyboard it raises.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Input {
    /// Any text, with the system's corrections.
    #[default]
    Text,
    /// An email address, filled in as the account's name.
    Email,
    /// Digits, a sign and a point.
    Number,
    /// A telephone number.
    Phone,
    /// A web address.
    Url,
    /// An account's password, drawn as dots and filled in from the keychain.
    Password,
    /// A password being chosen, which the system may offer to make.
    NewPassword,
    /// A one-time code, which the system may fill in from a message.
    Code,
}

impl Input {
    /// The word a scene writes it as.
    pub fn word(self) -> &'static str {
        match self {
            Self::Text => w::input::TEXT,
            Self::Email => w::input::EMAIL,
            Self::Number => w::input::NUMBER,
            Self::Phone => w::input::PHONE,
            Self::Url => w::input::URL,
            Self::Password => w::input::PASSWORD,
            Self::NewPassword => w::input::NEW_PASSWORD,
            Self::Code => w::input::CODE,
        }
    }

    /// The kind `word` names; text for a word that names none.
    pub fn from_word(word: &str) -> Self {
        [
            Self::Email,
            Self::Number,
            Self::Phone,
            Self::Url,
            Self::Password,
            Self::NewPassword,
            Self::Code,
        ]
        .into_iter()
        .find(|input| input.word() == word)
        .unwrap_or_default()
    }

    /// Drawn as dots, kept off the clipboard and out of a screen reader.
    pub fn secret(self) -> bool {
        matches!(self, Self::Password | Self::NewPassword)
    }

    /// Whether `c` may be typed into it: a number's digits, sign and point, a
    /// phone number's digits and dialling marks, a code's digits.
    pub fn admits(self, c: char) -> bool {
        match self {
            Self::Number => c.is_ascii_digit() || matches!(c, '-' | '.'),
            Self::Phone => {
                c.is_ascii_digit() || matches!(c, '+' | '-' | '(' | ')' | ' ' | '*' | '#')
            }
            Self::Code => c.is_ascii_digit(),
            _ => true,
        }
    }
}

/// The label on the keyboard's Return key. Whatever it says, it presses
/// Enter: a single line submits, a text area breaks the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EnterKey {
    /// The system's own: Return, or a line break in a text area.
    #[default]
    Enter,
    Done,
    Go,
    Next,
    Search,
    Send,
}

impl EnterKey {
    /// The word a scene writes it as.
    pub fn word(self) -> &'static str {
        match self {
            Self::Enter => w::enter_key::ENTER,
            Self::Done => w::enter_key::DONE,
            Self::Go => w::enter_key::GO,
            Self::Next => w::enter_key::NEXT,
            Self::Search => w::enter_key::SEARCH,
            Self::Send => w::enter_key::SEND,
        }
    }

    /// The label `word` names; the system's own for a word that names none.
    pub fn from_word(word: &str) -> Self {
        [Self::Done, Self::Go, Self::Next, Self::Search, Self::Send]
            .into_iter()
            .find(|key| key.word() == word)
            .unwrap_or_default()
    }
}

/// The keyboard a field being typed into asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Keyboard {
    pub input: Input,
    pub enter_key: EnterKey,
    /// A text area: Return breaks the line.
    pub multiline: bool,
}

/// Where the field drawn this pass leaves its [`Keyboard`] for the pass's end.
pub(crate) fn asked_id() -> egui::Id {
    egui::Id::unique("balaur_ui::keyboard")
}
