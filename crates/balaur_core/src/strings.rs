//! Localization: `strings/<locale>.toml`, one file per language.
//!
//! ```toml
//! # strings/en.toml
//! "menu.play" = "Play"
//! "menu.items" = { one = "{n} item", other = "{n} items" }
//! ```
//!
//! `strings.tr("menu.play")` reads the current locale, falls back to the
//! project's fallback locale, and failing both answers with the key itself:
//! visible in the game rather than blank, because a missing string is a bug
//! to notice and an empty label is a bug to miss.

use std::cell::RefCell;
use std::collections::BTreeMap;

use anyhow::Result;

use crate::engine::Engine;
use crate::vocabulary::words;

const FEW: &str = "few";
const MANY: &str = "many";
const TWO: &str = "two";
const ZERO: &str = "zero";
const ONE: &str = "one";
const OTHER: &str = "other";

/// What `project.toml` says about languages, read through the settings
/// registry so a platform may start in its own.
#[derive(Clone, Debug)]
pub struct LocaleConfig {
    /// The locale a fresh run starts in; empty is the system's where the
    /// project ships it, else [`LocaleConfig::fallback`].
    pub default: String,
    /// Where a key missing from the current locale is looked for next. One
    /// step, not a chain: two hops means two files to keep in mind, and the
    /// second one is always the language the game was written in.
    pub fallback: String,
    /// The languages, or whole locales, written right to left: a UI in one
    /// of them lays out mirrored (`balaur_ui`). `[locale] right_to_left`
    /// replaces the list; [`RIGHT_TO_LEFT`] is what it starts as.
    pub right_to_left: Vec<String>,
}

/// The languages written right to left, as BCP 47 spells them: Arabic,
/// Sorani Kurdish, Dhivehi, Persian, Hebrew, Pashto, Sindhi, Uyghur, Urdu and
/// Yiddish. The website's `@rtl_locales` is the four of these it ships.
pub const RIGHT_TO_LEFT: &[&str] = &["ar", "ckb", "dv", "fa", "he", "ps", "sd", "ug", "ur", "yi"];

impl Default for LocaleConfig {
    fn default() -> Self {
        Self {
            default: String::new(),
            fallback: "en".to_string(),
            right_to_left: RIGHT_TO_LEFT
                .iter()
                .map(|code| (*code).to_string())
                .collect(),
        }
    }
}

impl LocaleConfig {
    /// `[locale]` as this run resolves it, or the defaults.
    #[must_use]
    pub fn load(eng: &Engine) -> Self {
        let fallback = Self::default();
        let read = |path: &str, or: String| {
            crate::settings::get(eng, path)
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or(or)
        };
        let right_to_left = crate::settings::get(eng, "locale/right_to_left")
            .and_then(|v| {
                v.as_array().map(|codes| {
                    codes
                        .iter()
                        .filter_map(|code| code.as_str().map(str::to_string))
                        .collect()
                })
            })
            .unwrap_or(fallback.right_to_left);
        Self {
            default: read("locale/initial", fallback.default),
            fallback: read("locale/fallback", fallback.fallback),
            right_to_left,
        }
    }
}

/// The loaded catalogues and which one is current.
#[derive(Default)]
pub struct Strings {
    /// Inline strings: `tr` copies both on every call, and a locale name is
    /// short enough to sit in the value rather than on the heap.
    current: smol_str::SmolStr,
    fallback: smol_str::SmolStr,
    /// `[locale] right_to_left`, as read when the strings were made ready.
    right_to_left: Vec<smol_str::SmolStr>,
    /// Locale name to its catalogue, read once and kept.
    loaded: RefCell<BTreeMap<String, Catalogue>>,
    /// What a key with nothing to fill in reads as now, for a caption asking
    /// every frame. Emptied with whatever it was read from.
    plain: RefCell<rustc_hash::FxHashMap<String, smol_str::SmolStr>>,
    /// The content root `loaded` was read under, so a new one is read again
    /// rather than answered from the last project's catalogues.
    read_under: Option<std::path::PathBuf>,
    ready: bool,
}

/// One locale's strings, as read from its file.
#[derive(Default)]
struct Catalogue {
    entries: BTreeMap<String, Entry>,
}

/// A string, or the plural forms of one.
enum Entry {
    One(String),
    /// Keyed by CLDR category: `one`, `few`, `many`, `other`, `zero`.
    Plural(BTreeMap<String, String>),
}

/// Which plural category a count falls in, for the languages named here:
/// CLDR's rule for a whole number, as `Intl.PluralRules` answers it.
///
/// Not the whole CLDR table: that is a generated artefact of some size, and
/// what a game needs is the handful of shapes its own translators write in.
/// A language nobody listed gets the English rule, which is also the rule for
/// most of the languages in the table.
fn category(language: &str, n: i64) -> &'static str {
    let abs = n.unsigned_abs();
    let (ten, hundred) = (abs % 10, abs % 100);
    // A round million, in the languages that say "de"/"di" after one.
    let million = abs != 0 && abs.is_multiple_of(1_000_000);
    match language {
        // One form for everything: no count changes the wording.
        words::locales::JA
        | words::locales::ZH
        | words::locales::KO
        | words::locales::VI
        | words::locales::TH
        | words::locales::ID => OTHER,
        // Arabic: 0, 1 and 2 each their own; 3-10 few, 11-99 many (by the
        // last two digits).
        words::locales::AR => match (abs, hundred) {
            (0, _) => ZERO,
            (1, _) => ONE,
            (2, _) => TWO,
            (_, 3..=10) => FEW,
            (_, 11..=99) => MANY,
            _ => OTHER,
        },
        // Romanian: 1 is one; 0 and 2..=19 (and the same mod 100) are few.
        words::locales::RO | words::locales::MO => {
            if n == 1 {
                ONE
            } else if abs == 0 || (1..=19).contains(&hundred) {
                FEW
            } else {
                OTHER
            }
        }
        // East Slavic: 1 but not 11; 2-4 but not 12-14; the rest many.
        words::locales::RU | words::locales::UK | words::locales::BE => {
            if ten == 1 && hundred != 11 {
                ONE
            } else if (2..=4).contains(&ten) && !(12..=14).contains(&hundred) {
                FEW
            } else {
                MANY
            }
        }
        // Polish: 1 alone is one; 2-4 but not 12-14 few; the rest many.
        words::locales::PL => {
            if abs == 1 {
                ONE
            } else if (2..=4).contains(&ten) && !(12..=14).contains(&hundred) {
                FEW
            } else {
                MANY
            }
        }
        // South Slavic: as East Slavic, with the rest other.
        words::locales::HR | words::locales::SR | words::locales::BS => {
            if ten == 1 && hundred != 11 {
                ONE
            } else if (2..=4).contains(&ten) && !(12..=14).contains(&hundred) {
                FEW
            } else {
                OTHER
            }
        }
        // Czech and Slovak: 1 one, 2-4 few (many is for fractions).
        words::locales::CS | words::locales::SK => match abs {
            1 => ONE,
            2..=4 => FEW,
            _ => OTHER,
        },
        // French and Portuguese count 0 and 1 alike (`pt` is Brazil's rule,
        // as CLDR's own `pt`).
        words::locales::FR | words::locales::PT => {
            if abs <= 1 {
                ONE
            } else if million {
                MANY
            } else {
                OTHER
            }
        }
        words::locales::ES | words::locales::IT | words::locales::CA => {
            if n == 1 {
                ONE
            } else if million {
                MANY
            } else {
                OTHER
            }
        }
        _ => {
            if n == 1 {
                ONE
            } else {
                OTHER
            }
        }
    }
}

/// `en-GB` is English for the purpose of counting.
fn language_of(locale: &str) -> &str {
    locale.split(['-', '_']).next().unwrap_or(locale)
}

/// Read a locale's file. A locale with no file is an empty catalogue rather
/// than an error: a game may ship one language ahead of the rest.
fn read(eng: &Engine, locale: &str) -> Catalogue {
    let path = format!("strings/{locale}.toml");
    let root = crate::project::content_root(eng);
    let read = match &root {
        Some(root) => crate::files::backend(eng)
            .read(&root.join(&path))
            .and_then(|b| String::from_utf8(b).map_err(anyhow::Error::from)),
        None => crate::project::scene_text(eng, &path),
    };
    let Ok(source) = read else {
        return Catalogue::default();
    };
    let parsed: toml::Value = match toml::from_str(&source) {
        Ok(parsed) => parsed,
        Err(err) => {
            tracing::warn!("{path}: {err}; that locale reads as empty");
            return Catalogue::default();
        }
    };
    let mut catalogue = Catalogue::default();
    let Some(table) = parsed.as_table() else {
        return catalogue;
    };
    for (key, value) in table {
        let entry = match value {
            toml::Value::String(text) => Entry::One(text.clone()),
            toml::Value::Table(forms) => Entry::Plural(
                forms
                    .iter()
                    // copy: the table outlives the parsed file.
                    .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                    .collect(),
            ),
            other => {
                tracing::warn!("{path}: '{key}' is a {}, not a string", other.type_str());
                continue;
            }
        };
        catalogue.entries.insert(key.clone(), entry);
    }
    catalogue
}

/// Make sure the catalogues exist and the locale is the project's default.
fn ensure_ready(eng: &Engine) {
    follow_content_root(eng);
    let strings = eng.resource::<Strings>();
    if strings.borrow().ready {
        return;
    }
    let config = LocaleConfig::load(eng);
    let start = if config.default.is_empty() {
        let shipped = locales(eng);
        crate::facts::platform_with(eng, |facts| {
            closest(facts.system_locale.as_deref()?, &shipped)
        })
        .unwrap_or_else(|| config.fallback.clone())
    } else {
        config.default
    };
    let mut strings = strings.borrow_mut();
    strings.current = start.as_str().into();
    strings.fallback = config.fallback.as_str().into();
    strings.right_to_left = config
        .right_to_left
        .iter()
        .map(|code| code.as_str().into())
        .collect();
    strings.ready = true;
}

/// The locale in `shipped` nearest what a system reports: `pt-BR` is `pt_BR`,
/// and `pt` where a project has only that; `zh-Hant`, `zh-TW` and `zh-HK` are
/// `zh_TW`, any other `zh` is `zh_CN`; `nb` and `nn` are `no`. `None` where the
/// project ships nothing in that language.
#[must_use]
pub fn closest(reported: &str, shipped: &[String]) -> Option<String> {
    let tag = reported.replace('-', "_").to_lowercase();
    let language = language_of(&tag);
    let spelled = |wanted: &str| {
        shipped
            .iter()
            .find(|locale| locale.to_lowercase() == wanted)
            .cloned()
    };
    let region = match language {
        words::locales::ZH
            if ["hant", "tw", "hk", "mo"]
                .iter()
                .any(|part| tag.split('_').any(|held| held == *part)) =>
        {
            "zh_tw"
        }
        words::locales::ZH => "zh_cn",
        words::locales::NB | words::locales::NN => "no",
        _ => "",
    };
    spelled(&tag)
        .or_else(|| spelled(region))
        .or_else(|| spelled(language))
        .or_else(|| {
            shipped
                .iter()
                .find(|locale| language_of(&locale.to_lowercase()) == language)
                .cloned()
        })
}

pub fn locale(eng: &Engine) -> String {
    ensure_ready(eng);
    eng.resource::<Strings>().borrow().current.to_string()
}

/// Whether the locale in force is written right to left: its language, or the
/// whole locale, is in `[locale] right_to_left`. A UI in one lays out mirrored.
#[must_use]
pub fn right_to_left(eng: &Engine) -> bool {
    ensure_ready(eng);
    let strings = eng.resource::<Strings>();
    let strings = strings.borrow();
    writes_right_to_left(&strings.current, &strings.right_to_left)
}

/// Whether `locale` is in `list`, whole or by its language: `ar_EG` is in a
/// list that names `ar`.
fn writes_right_to_left(locale: &str, list: &[smol_str::SmolStr]) -> bool {
    let tag = locale.replace('-', "_").to_lowercase();
    let language = language_of(&tag);
    list.iter().any(|code| {
        let code = code.replace('-', "_").to_lowercase();
        code == tag || code == language
    })
}

/// Switch locale. Takes effect on the next `tr`, which for a widget showing a
/// key means the next frame.
pub fn set_locale(eng: &Engine, locale: &str) {
    ensure_ready(eng);
    let strings = eng.resource::<Strings>();
    let mut strings = strings.borrow_mut();
    strings.current = locale.into();
    strings.plain.borrow_mut().clear();
}

/// Forget the catalogues read under another content root: the editor opening
/// a game reads the game's `strings/`, not the editor's, which has none.
fn follow_content_root(eng: &Engine) {
    let strings = eng.resource::<Strings>();
    let moved = {
        let held = strings.borrow();
        match eng.try_resource::<crate::project::ContentRoot>() {
            Some(root) => held.read_under.as_ref() != Some(&root.borrow().0),
            None => held.read_under.is_some(),
        }
    };
    if moved {
        let mut held = strings.borrow_mut();
        held.read_under = crate::project::content_root(eng);
        held.loaded.borrow_mut().clear();
        held.plain.borrow_mut().clear();
        // Another project ships other locales, and starts in its own.
        held.ready = false;
    }
}

/// Every locale the project ships a file for, in name order.
pub fn locales(eng: &Engine) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(documents) = eng.try_resource::<crate::pack::Documents>() {
        out.extend(documents.borrow().0.iter().filter_map(|path| {
            let name = path.strip_prefix("strings/")?.strip_suffix(".toml")?;
            (!name.contains('/')).then(|| name.to_string())
        }));
        return out;
    }
    let root = crate::project::content_root(eng).unwrap_or_else(|| {
        eng.try_resource::<crate::project::ProjectRoot>()
            // copy: the borrow ends here.
            .map(|r| r.borrow().0.clone())
            .unwrap_or_default()
    });
    {
        for (name, _) in crate::files::backend(eng).list(&root.join(words::modules::STRINGS)) {
            if let Some(locale) = name.strip_suffix(".toml") {
                out.push(locale.to_string());
            }
        }
    }
    out.sort();
    out
}

/// The string for `key` in the current locale, with nothing to fill in: what a
/// widget's `text_key` draws, read once per locale rather than every frame.
pub fn plain(eng: &Engine, key: &str) -> smol_str::SmolStr {
    ensure_ready(eng);
    let held = eng.resource::<Strings>();
    if let Some(text) = held.borrow().plain.borrow().get(key) {
        return text.clone();
    }
    let text: smol_str::SmolStr = tr_ready(eng, key, &[]).into();
    held.borrow()
        .plain
        .borrow_mut()
        .insert(key.to_owned(), text.clone());
    text
}

/// The string for `key` in the current locale, with `args` interpolated.
///
/// `args` may carry an `n`, which also picks the plural form. A key nothing
/// has a string for comes back as itself.
pub fn tr(eng: &Engine, key: &str, args: &[(String, balaur_script::Value)]) -> String {
    ensure_ready(eng);
    tr_ready(eng, key, args)
}

/// [`tr`] once [`ensure_ready`] has followed the content root.
fn tr_ready(eng: &Engine, key: &str, args: &[(String, balaur_script::Value)]) -> String {
    let (current, fallback) = {
        let strings = eng.resource::<Strings>();
        let strings = strings.borrow();
        (strings.current.clone(), strings.fallback.clone())
    };
    let count = args
        .iter()
        .find(|(name, _)| name == "n")
        .and_then(|(_, v)| match v {
            balaur_script::Value::Int(n) => Some(*n),
            balaur_script::Value::Num(n) => Some(*n as i64),
            _ => None,
        });
    let text = lookup(eng, &current, key, count)
        .or_else(|| lookup(eng, &fallback, key, count))
        // The key itself: visible in the game, which is how a missing string
        // gets noticed rather than showing as a blank label.
        .unwrap_or_else(|| key.to_string());
    interpolate(text, args)
}

/// One locale's answer for a key, if it has one.
fn lookup(eng: &Engine, locale: &str, key: &str, count: Option<i64>) -> Option<String> {
    // Read outside every borrow: a catalogue comes from the pack or the disk,
    // and that path reaches the script host.
    let missing = {
        let strings = eng.resource::<Strings>();
        let strings = strings.borrow();
        let loaded = strings.loaded.borrow();
        !loaded.contains_key(locale)
    };
    if missing {
        let catalogue = read(eng, locale);
        let strings = eng.resource::<Strings>();
        let strings = strings.borrow();
        strings
            .loaded
            .borrow_mut()
            .insert(locale.to_string(), catalogue);
    }
    let strings = eng.resource::<Strings>();
    let strings = strings.borrow();
    let loaded = strings.loaded.borrow();
    match loaded.get(locale)?.entries.get(key)? {
        Entry::One(text) => Some(text.clone()),
        Entry::Plural(forms) => {
            let wanted = category(language_of(locale), count.unwrap_or(0));
            forms.get(wanted).or_else(|| forms.get(OTHER)).cloned()
        }
    }
}

/// `{name}` becomes the argument called `name`. A placeholder nothing was
/// passed for is left as it is, so a translator sees the hole.
fn interpolate(text: String, args: &[(String, balaur_script::Value)]) -> String {
    use std::fmt::Write as _;
    if args.is_empty() || !text.contains('{') {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let name = after.find('}').map(|close| &after[..close]);
        let value = name
            .filter(|name| !name.contains('{'))
            .and_then(|name| args.iter().find(|(arg, _)| arg == name));
        let (Some(name), Some((_, value))) = (name, value) else {
            out.push('{');
            rest = after;
            continue;
        };
        let _ = match value {
            balaur_script::Value::Str(s) => {
                out.push_str(s);
                Ok(())
            }
            balaur_script::Value::Int(n) => write!(out, "{n}"),
            balaur_script::Value::Num(n) => write!(out, "{n}"),
            balaur_script::Value::Bool(b) => write!(out, "{b}"),
            other => {
                out.push_str(other.type_name());
                Ok(())
            }
        };
        rest = &after[name.len() + 1..];
    }
    out.push_str(rest);
    out
}

/// Forget every catalogue, so the next `tr` re-reads the files. What the
/// watcher calls when a strings file is saved.
pub fn reload(eng: &Engine) -> Result<()> {
    if let Some(strings) = eng.try_resource::<Strings>() {
        let strings = strings.borrow();
        strings.loaded.borrow_mut().clear();
        strings.plain.borrow_mut().clear();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::category;
    use balaur_script::Value;

    #[test]
    fn interpolation_fills_each_placeholder_once_and_leaves_the_unknown() {
        let args = [
            ("who".to_string(), Value::Str("{n}".into())),
            ("n".to_string(), Value::Int(3)),
        ];
        assert_eq!(
            super::interpolate("{who} has {n} {coins} {a{n}".into(), &args),
            "{n} has 3 {coins} {a3",
            "a value is not read for placeholders"
        );
        assert_eq!(super::interpolate("{n".into(), &args), "{n");
    }

    #[test]
    fn a_locale_is_right_to_left_by_its_language_or_whole() {
        let list: Vec<smol_str::SmolStr> =
            super::RIGHT_TO_LEFT.iter().map(|c| (*c).into()).collect();
        for locale in ["ar", "ar_EG", "ar-SA", "he", "fa_IR", "ur"] {
            assert!(super::writes_right_to_left(locale, &list), "{locale}");
        }
        for locale in ["en", "ro", "pt_BR", "zh_TW", "arn"] {
            assert!(!super::writes_right_to_left(locale, &list), "{locale}");
        }
        let one: Vec<smol_str::SmolStr> = vec!["pt_BR".into()];
        assert!(
            super::writes_right_to_left("pt-BR", &one),
            "a whole locale names itself"
        );
        assert!(
            !super::writes_right_to_left("pt", &one),
            "and not its language"
        );
    }

    // Samples of each rule, as Node's
    // `Intl.PluralRules` answers them.
    #[test]
    fn a_count_falls_in_the_category_cldr_gives_it() {
        let cases: &[(&str, &[(i64, &str)])] = &[
            (
                "en",
                &[(0, "other"), (1, "one"), (2, "other"), (21, "other")],
            ),
            (
                "ar",
                &[
                    (0, "zero"),
                    (1, "one"),
                    (2, "two"),
                    (3, "few"),
                    (10, "few"),
                    (11, "many"),
                    (99, "many"),
                    (100, "other"),
                    (103, "few"),
                ],
            ),
            (
                "cs",
                &[
                    (0, "other"),
                    (1, "one"),
                    (2, "few"),
                    (4, "few"),
                    (5, "other"),
                    (22, "other"),
                ],
            ),
            (
                "pl",
                &[
                    (1, "one"),
                    (2, "few"),
                    (5, "many"),
                    (12, "many"),
                    (21, "many"),
                    (22, "few"),
                ],
            ),
            (
                "ru",
                &[
                    (1, "one"),
                    (2, "few"),
                    (5, "many"),
                    (11, "many"),
                    (21, "one"),
                    (111, "many"),
                ],
            ),
            ("hr", &[(1, "one"), (3, "few"), (5, "other"), (21, "one")]),
            (
                "ro",
                &[
                    (0, "few"),
                    (1, "one"),
                    (2, "few"),
                    (19, "few"),
                    (20, "other"),
                    (101, "few"),
                ],
            ),
            (
                "fr",
                &[(0, "one"), (1, "one"), (2, "other"), (1_000_000, "many")],
            ),
            ("pt", &[(0, "one"), (1, "one"), (2, "other")]),
            ("es", &[(0, "other"), (1, "one"), (1_000_000, "many")]),
            ("ja", &[(1, "other")]),
        ];
        for (language, counts) in cases {
            for &(n, want) in *counts {
                assert_eq!(category(language, n), want, "{language} {n}");
            }
        }
    }
}
