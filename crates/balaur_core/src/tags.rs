//! The names this run answers to, and the only vocabulary an override is
//! written against.
//!
//! A tag is a fact about where the game is running: the kind of machine, the
//! operating system, the architecture, the build. `[override.android]` in
//! `project.toml` is read when `android` is one of these, which is what lets
//! one project carry two answers to the same setting. See
//! [`crate::settings`] for how an override is stored and resolved.
//!
//! Tags are derived from the same facts a recording restores, so a session
//! recorded on a phone replays against the phone's settings rather than the
//! desktop's.

use crate::vocabulary::keys;
/// The prefix an override is stored under: `override/<tag>/<path>`.
use crate::vocabulary::words;
pub const OVERRIDE: &str = "override";

/// A machine somebody sits at.
pub const DESKTOP: &str = "desktop";
/// A machine somebody holds.
pub const MOBILE: &str = "mobile";

pub const WINDOWS: &str = "windows";
pub const MACOS: &str = "macos";
pub const LINUX: &str = "linux";
pub const ANDROID: &str = "android";
pub const IOS: &str = "ios";
/// Both the operating system and the kind of machine: a page is neither a
/// desktop nor a phone, and a game that cares asks for `web`.
pub const WEB: &str = "web";

/// A screen a finger can reach: every phone, and a page whose browser reports
/// touch points. The other half of a layout's two questions, the first being
/// how much room there is, which is no tag because it changes on a rotation.
pub const TOUCH: &str = "touch";
/// A screen driven by a cursor, which is every machine `TOUCH` is not.
pub const POINTER: &str = "pointer";

pub const X86_64: &str = "x86_64";
pub const ARM64: &str = "arm64";
pub const WASM32: &str = "wasm32";

/// A build with assertions on: the editor's own runs, and a game exported
/// against a debug template.
pub const DEBUG: &str = "debug";
pub const RELEASE: &str = "release";

/// Every tag a project may write an override for, broad to narrow.
///
/// The set is closed: a tag nothing answers to is an override that never
/// applies, and the editor offers this list rather than a text field.
pub const ALL: [&str; 14] = [
    DESKTOP, MOBILE, TOUCH, POINTER, WINDOWS, MACOS, LINUX, ANDROID, IOS, WEB, X86_64, ARM64,
    WASM32, DEBUG,
];

/// Where an export writes the tags it resolved, for the runtime to answer to:
/// `[build] tags`. Written into the pack's manifest, never by hand.
pub const BUILT: &str = "build/tags";

/// `sprites/hero.android.png` as `sprites/hero.png` and `android`: a file
/// that stands in for another in the builds that answer to the tag. `None`
/// when the file name's middle segment is no tag of [`ALL`] or `declared`.
#[must_use]
pub fn variant_of(path: &str, declared: &[String]) -> Option<(String, String)> {
    let (stem, extension) = path.rsplit_once('.')?;
    let (base, tag) = stem.rsplit_once('.')?;
    let known = !tag.contains('/') && (ALL.contains(&tag) || declared.iter().any(|own| own == tag));
    known.then(|| (format!("{base}.{extension}"), tag.to_string()))
}

/// Every tag a manifest names of its own, in the order it first names them:
/// the base `[export] tags` and every override's.
///
/// What makes `[override.demo]` a tag rather than a typo, and
/// `hero.demo.png` a variant rather than a file with a dot in its name.
#[must_use]
pub fn declared_in(doc: &toml::value::Table) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut take = |table: &toml::value::Table| {
        let names = table
            .get(crate::vocabulary::keys::EXPORT)
            .and_then(|export| export.get(keys::TAGS))
            .and_then(toml::Value::as_array);
        for name in names.into_iter().flatten().filter_map(toml::Value::as_str) {
            if !found.iter().any(|held| held == name) {
                found.push(name.to_string());
            }
        }
    };
    take(doc);
    if let Some(toml::Value::Table(overrides)) = doc.get(OVERRIDE) {
        for layer in overrides.values().filter_map(toml::Value::as_table) {
            take(layer);
        }
    }
    found
}

/// The tags an export stamped into a manifest as `[build] tags`.
#[must_use]
pub fn built_in(doc: &toml::value::Table) -> Vec<String> {
    doc.get(keys::BUILD)
        .and_then(|build| build.get(keys::TAGS))
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_str)
        .map(str::to_string)
        .collect()
}

/// The tags in force, broad to narrow: the kind of machine, the operating
/// system, the architecture, the build, then whatever a target added.
///
/// The order is the precedence. Two overrides on one key are resolved by
/// taking the later tag, so `[override.android]` outranks `[override.mobile]`
/// however they sit in the file.
#[derive(Clone, Debug)]
pub struct Tags(pub Vec<String>);

impl Default for Tags {
    fn default() -> Self {
        Self::current()
    }
}

impl Tags {
    /// What this build, on this machine, answers to.
    #[must_use]
    pub fn current() -> Self {
        let mut tags = Vec::new();
        if let Some(group) = group() {
            tags.push(group.to_string());
        }
        tags.push(input_class(crate::facts::touchscreen()).to_string());
        tags.push(os().to_string());
        tags.push(arch().to_string());
        tags.push(
            if cfg!(debug_assertions) {
                DEBUG
            } else {
                RELEASE
            }
            .to_string(),
        );
        Self(tags)
    }

    /// Answer to the input class these facts report rather than the one this
    /// build guessed. A replay restores the recorded facts, and a page cannot
    /// know whether it is on a tablet until the browser answers, so the tag is
    /// settled again once either is known.
    pub fn set_input_class(&mut self, touchscreen: bool) {
        let want = input_class(touchscreen);
        self.0.retain(|tag| tag != TOUCH && tag != POINTER);
        // Where `current` puts it: narrower than the kind of machine, broader
        // than the operating system.
        let at = usize::from(
            self.0
                .first()
                .is_some_and(|first| first == DESKTOP || first == MOBILE),
        );
        self.0.insert(at, want.to_string());
    }

    /// Add a name a target declared, which outranks every derived tag.
    pub fn push(&mut self, tag: &str) {
        if !self.has(tag) {
            self.0.push(tag.to_string());
        }
    }

    #[must_use]
    pub fn has(&self, tag: &str) -> bool {
        self.0.iter().any(|held| held == tag)
    }

    /// How narrow `tag` is among these, larger narrower, or `None` when this
    /// set does not hold it: which of two variants a build takes.
    #[must_use]
    pub fn rank(&self, tag: &str) -> Option<usize> {
        self.0.iter().position(|held| held == tag)
    }

    /// Narrowest first, which is the order an override is looked for in.
    pub fn narrowest_first(&self) -> impl Iterator<Item = &str> {
        self.0.iter().rev().map(String::as_str)
    }

    /// What an export target answers to, for a build that resolves a
    /// project's settings for a machine other than the one exporting.
    ///
    /// A target names an operating system and often an architecture
    /// (`linux-arm64`); a universal binary names two, so it claims neither.
    /// Every export is a release build.
    #[must_use]
    pub fn for_target(target: &str) -> Self {
        let (os, rest) = target.split_once('-').unwrap_or((target, ""));
        // A variant follows the arch, and takes its platform's tags:
        // `linux-x64-server`, `web-2d`.
        let arch = rest.split('-').next().unwrap_or_default();
        let os = match os {
            words::platforms::MACOS => MACOS,
            words::platforms::WINDOWS => WINDOWS,
            words::platforms::ANDROID => ANDROID,
            words::platforms::IOS => IOS,
            words::platforms::WEB => WEB,
            _ => LINUX,
        };
        let mut tags = Vec::new();
        if os == ANDROID || os == IOS {
            tags.push(MOBILE.to_string());
            tags.push(TOUCH.to_string());
        } else if os != WEB {
            tags.push(DESKTOP.to_string());
            tags.push(POINTER.to_string());
        }
        // A page claims neither: the same build serves a tablet and a desktop
        // tab, and only the browser knows which is running it.
        tags.push(os.to_string());
        match arch {
            words::platforms::X64 => tags.push(X86_64.to_string()),
            words::platforms::ARM64 => tags.push(ARM64.to_string()),
            _ if os == WEB => tags.push(WASM32.to_string()),
            _ => {}
        }
        tags.push(RELEASE.to_string());
        Self(tags)
    }
}

/// Which way the screen is driven, as the word an override is written
/// against.
#[must_use]
pub const fn input_class(touchscreen: bool) -> &'static str {
    if touchscreen { TOUCH } else { POINTER }
}

/// The kind of machine, or `None` for the web, where the operating system tag
/// already says it.
#[must_use]
pub fn group() -> Option<&'static str> {
    if cfg!(target_family = "wasm") {
        None
    } else if cfg!(mobile) {
        Some(MOBILE)
    } else {
        Some(DESKTOP)
    }
}

/// The operating system, spelled as `PlatformFacts::os` spells it.
#[must_use]
pub fn os() -> &'static str {
    if cfg!(target_family = "wasm") {
        WEB
    } else {
        match std::env::consts::OS {
            words::platforms::WINDOWS => WINDOWS,
            words::platforms::MACOS => MACOS,
            words::platforms::ANDROID => ANDROID,
            words::platforms::IOS => IOS,
            _ => LINUX,
        }
    }
}

/// The architecture, in the spelling an export target writes: `arm64`, not
/// the `aarch64` the compiler calls it.
#[must_use]
pub fn arch() -> &'static str {
    match std::env::consts::ARCH {
        words::platforms::WASM32 => WASM32,
        words::platforms::AARCH64 | words::platforms::ARM64 => ARM64,
        _ => X86_64,
    }
}

#[cfg(test)]
mod tests {
    use super::{Tags, arch, os};

    #[test]
    fn a_run_answers_to_its_machine_and_its_build() {
        let tags = Tags::current();
        assert!(tags.has(os()), "{tags:?}");
        assert!(tags.has(arch()), "{tags:?}");
        assert!(
            tags.has(super::DEBUG) || tags.has(super::RELEASE),
            "{tags:?}"
        );
    }

    // The narrow tag is offered first, so `android` beats `mobile` whatever
    // order the file wrote them in.
    #[test]
    fn the_narrowest_tag_is_looked_for_first() {
        let mut tags = Tags(vec!["mobile".into(), "android".into()]);
        tags.push("demo");
        let order: Vec<&str> = tags.narrowest_first().collect();
        assert_eq!(order, ["demo", "android", "mobile"]);
    }

    #[test]
    fn a_project_s_own_tags_are_read_from_every_export_table() {
        let doc: toml::value::Table = toml::from_str(
            "[export]\ntags = [\"demo\"]\n\n[override.android.export]\ntags = [\"store\", \"demo\"]\n",
        )
        .unwrap();
        assert_eq!(super::declared_in(&doc), ["demo", "store"]);
    }

    #[test]
    fn a_tag_a_target_added_is_not_added_twice() {
        let mut tags = Tags(vec!["demo".into()]);
        tags.push("demo");
        assert_eq!(tags.0.len(), 1);
    }
}
