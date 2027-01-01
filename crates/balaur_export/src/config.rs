//! The `[export]` table: where a game's builds go and how their assets are
//! re-encoded; and `[windows]`, which identity signs a Windows build.
//!
//! An identity name, a keystore path and a certificate path are not secrets —
//! they belong in the project, in the table of the platform they sign for, so
//! a click in the editor and a run on a runner sign the same way. The
//! passwords and API keys behind them are read from the environment and never
//! from here, because `project.toml` is a file that gets committed.

use std::path::{Path, PathBuf};

use crate::vocabulary::keys;
use crate::vocabulary::words;
use anyhow::{Context, Result};

/// What `balaur new` writes into a project, and what the editor offers. An
/// empty `output` means the working directory, which is what the command line
/// has always done.
pub const DEFAULT_OUTPUT: &str = "export";

/// ```toml
/// [export]
/// output = "export"
/// image_recode = "webp"
/// ```
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ExportConfig {
    /// A project-relative directory; each target gets a subdirectory of it.
    pub output: String,
    /// Drop an asset no scene, script or `include` glob names. Off by default:
    /// a script may compute a path this cannot see, and losing an asset is
    /// worse than shipping one.
    pub strip: bool,
    /// Use the project key to seal the export pack.
    pub seal: bool,
    /// Project-relative path to the key file.
    pub pack_key: String,
    /// Globs an export includes whatever else it decides, for the paths a
    /// script builds at run time.
    pub include: Vec<String>,
    /// `original`, `webp` or `quantized`: how an image is re-encoded on the
    /// way into the pack. Every mode keeps the size; `quantized` is the one
    /// that does not keep the pixels.
    pub image_recode: crate::recode::ImageMode,
    /// imagequant's 0-100 quality target, which `image_recode = "quantized"`
    /// reads and every other mode ignores.
    pub image_quality: u8,
    /// The longest side an image ships at, in pixels; 0 ships every one at
    /// its own size. Per target through `[override.<tag>.export]`.
    pub max_size: u32,
    /// `original` or `subset`: whether a font is cut down to the characters
    /// the project's scenes and scripts name.
    pub font_recode: crate::recode::FontMode,
    /// Code points a subset font keeps beyond the ones found in the project,
    /// as `first-last` hex ranges (`"0020-00FF"`), for text from a server or
    /// typed by a player.
    pub font_ranges: Vec<String>,
    /// Faces that ship whole however `font_recode` is set, as globs: the one a
    /// text field or a line from a server draws with cannot be subset to the
    /// characters this project happens to contain.
    pub font_original: Vec<String>,
    /// Names this build answers to besides its platform's: `demo`, `store`.
    /// Written into the pack as `[build] tags`, so `[override.demo]` and
    /// `hero.demo.png` work the way `[override.android]` does.
    pub tags: Vec<String>,
    /// `original`, `flac` or `vorbis`: how uncompressed audio is re-encoded.
    /// `flac` keeps every sample; `vorbis` does not.
    pub audio_recode: crate::recode::AudioMode,
    /// libvorbis's -0.1 to 1.0 quality, which `audio_recode = "vorbis"`
    /// reads and every other mode ignores.
    pub audio_quality: f32,
    /// Which of a target's runtimes the game is put on: `auto`, the smallest it
    /// fits (the full one where only that is on hand), or `full`, `2d` or `3d`,
    /// where a script builds a name the scan cannot see.
    pub runtime: Runtime,
    /// Whether the scripts ship as native code built from their C.
    pub native_scripts: NativeScripts,
    /// The packs cut out of the default one, by name.
    pub packs: std::collections::BTreeMap<String, balaur::packs::PackConfig>,
}

/// `[export] native_scripts`: whether an export builds the scripts as native
/// code, with Xcode for an Apple target and clang and lld for any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeScripts {
    /// When the target's compiler is found; without one the scripts stay on
    /// the target's engine and the export warns. An iOS export still fails.
    #[default]
    Auto,
    /// Always; an export with no compiler fails.
    On,
    /// Never.
    Off,
}

/// The runtime `[export] runtime` names, for every target that has one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub enum Runtime {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "full")]
    Full,
    #[serde(rename = "2d")]
    World2d,
    #[serde(rename = "3d")]
    World3d,
    /// Neither physics world.
    #[serde(rename = "bare")]
    Bare,
}

impl Runtime {
    /// The suffix a target takes to name this runtime: `web` becomes `web-2d`.
    #[must_use]
    pub fn variant(self) -> Option<&'static str> {
        match self {
            Self::Auto | Self::Full => None,
            Self::World2d => Some("2d"),
            Self::World3d => Some("3d"),
            Self::Bare => Some(crate::vocabulary::words::runtimes::BARE),
        }
    }
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            output: String::new(),
            strip: false,
            seal: false,
            pack_key: "pack.key".into(),
            include: Vec::new(),
            tags: Vec::new(),
            image_recode: crate::recode::ImageMode::Webp,
            image_quality: crate::recode::DEFAULT_IMAGE_QUALITY,
            max_size: 0,
            font_recode: crate::recode::FontMode::Original,
            font_ranges: Vec::new(),
            font_original: Vec::new(),
            audio_recode: crate::recode::AudioMode::Flac,
            audio_quality: crate::recode::DEFAULT_AUDIO_QUALITY,
            runtime: Runtime::Auto,
            native_scripts: NativeScripts::Auto,
            packs: std::collections::BTreeMap::new(),
        }
    }
}

/// The project's manifest as `target` resolves it: every `[override.<tag>]`
/// the target answers to, folded onto the tables it overrides, before any of
/// them is parsed.
///
/// Read through the files backend rather than the disk, so an export from a
/// browser tab reads the project it holds. `None` is the machine exporting,
/// which is what a bare pack is built for.
pub(crate) fn manifest_for(project: &Path, target: Option<&str>) -> Result<toml::Table> {
    let path = project.join("project.toml");
    let Ok(bytes) = balaur::files::default_backend().read(&path) else {
        return Ok(toml::Table::new());
    };
    let source =
        String::from_utf8(bytes).with_context(|| format!("{} is not text", path.display()))?;
    resolved(&source, target, project)
}

/// A manifest's text as `target` resolves it, [`manifest_for`] of text in hand.
pub(crate) fn resolved(source: &str, target: Option<&str>, project: &Path) -> Result<toml::Table> {
    let tags = tags_for(source, target)?;
    balaur::settings::resolve(source, &tags)
        .with_context(|| format!("parsing {}", project.join("project.toml").display()))
}

/// What `target` answers to: its platform's tags, then the project's own the
/// file names for it. Two passes, since `[override.android.export] tags` is
/// itself an override the platform's tags select.
pub(crate) fn tags_for(source: &str, target: Option<&str>) -> Result<balaur::tags::Tags> {
    let mut tags = target.map_or_else(balaur::tags::Tags::current, balaur::tags::Tags::for_target);
    let resolved = balaur::settings::resolve(source, &tags)?;
    let own = resolved
        .get(words::config::EXPORT)
        .and_then(|export| export.get("tags"))
        .and_then(toml::Value::as_array);
    for name in own.into_iter().flatten().filter_map(toml::Value::as_str) {
        tags.push(name);
    }
    Ok(tags)
}

/// The project's manifest text, through the files backend.
pub(crate) fn manifest_text(project: &Path) -> Option<String> {
    let bytes = balaur::files::default_backend()
        .read(&project.join("project.toml"))
        .ok()?;
    String::from_utf8(bytes).ok()
}

/// `[window] orientation` out of a resolved manifest.
///
/// A device decides which way up a game starts before the game runs, so this
/// one window key is written into the platform's own manifest rather than
/// read at startup like the rest of `[window]`.
pub(crate) fn orientation_of(manifest: &toml::Table) -> balaur::project::Orientation {
    manifest
        .get("window")
        .and_then(|window| window.get("orientation"))
        .and_then(toml::Value::as_str)
        .map_or(balaur::project::Orientation::Any, {
            balaur::project::Orientation::parse
        })
}

/// `[application] name`, trimmed; empty when the project declares none.
pub(crate) fn application_name(manifest: &toml::Table) -> String {
    manifest
        .get(keys::APPLICATION)
        .and_then(|a| a.get(keys::NAME))
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// `[microphone] usage`: why the game asks for the microphone, and so
/// whether it does. Empty, no build declares it.
pub(crate) fn microphone_usage(manifest: &toml::Table) -> String {
    manifest
        .get(keys::MICROPHONE)
        .and_then(|microphone| microphone.get(keys::USAGE))
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// `version` when a store's table names one, else `[application] version`.
pub(crate) fn version_or_application(version: String, manifest: &toml::Table) -> String {
    if !version.is_empty() {
        return version;
    }
    manifest
        .get(keys::APPLICATION)
        .and_then(|a| a.get(keys::VERSION))
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// The same, for an export a player sees the name of: there is no folder
/// name to guess with.
pub(crate) fn required_name(manifest: &toml::Table) -> Result<String> {
    let name = application_name(manifest);
    anyhow::ensure!(!name.is_empty(), "{NAME_MISSING}");
    Ok(name)
}

/// The widest name a phone shows whole under an icon, in letters. Neither
/// Apple nor Google gives a number: the longest names Apple gives its own
/// apps stop here.
const PHONE_NAME_WIDEST: usize = 12;

/// What to say of `name` when a phone would cut it under the icon, `table`
/// being where a `display_name` shortens it there.
pub(crate) fn cut_on_a_phone(name: &str, table: &str) -> Option<String> {
    let letters = unicode_width::UnicodeWidthStr::width(name);
    (letters > PHONE_NAME_WIDEST).then(|| {
        format!(
            "\"{name}\" is {letters} letters wide, and a phone may cut a name past \
             {PHONE_NAME_WIDEST} under its icon: set a shorter {table} display_name"
        )
    })
}

pub(crate) const NAME_MISSING: &str = "[application] name is not set: the name a home screen, \
     a dock and a page title show, e.g. name = \"My Game\"";

/// One table out of a resolved manifest, or the defaults when the project
/// declares none.
pub(crate) fn table_of<T: serde::de::DeserializeOwned + Default>(
    manifest: &toml::Table,
    name: &str,
    project: &Path,
) -> Result<T> {
    let Some(table) = manifest.get(name) else {
        return Ok(T::default());
    };
    table.clone().try_into().with_context(|| {
        format!(
            "parsing [{name}] in {}",
            project.join("project.toml").display()
        )
    })
}

/// The `[windows]` table: what signs a Windows build.
///
/// ```toml
/// [windows]
/// certificate = "signing/game.pfx"
/// ```
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct WindowsConfig {
    /// A project-relative `.pfx`, or an Azure Trusted Signing metadata file
    /// when the key lives in a cloud HSM rather than in a file.
    pub certificate: String,
    pub timestamp_url: String,
}

impl Default for WindowsConfig {
    fn default() -> Self {
        Self {
            certificate: String::new(),
            // DigiCert's, which is what signtool's own documentation uses.
            timestamp_url: "http://timestamp.digicert.com".into(),
        }
    }
}

impl WindowsConfig {
    pub(crate) fn from_manifest(manifest: &toml::Table, project: &Path) -> Result<Self> {
        table_of(manifest, words::native::WINDOWS, project)
    }
}

impl ExportConfig {
    /// The `[export]` table of a project as `target` resolves it, or the
    /// defaults when there is none.
    pub fn load(project: &Path, target: Option<&str>) -> Result<Self> {
        Self::from_manifest(&manifest_for(project, target)?, project)
    }

    /// The table out of a manifest already resolved for a target, so the
    /// exporter reads the file once.
    pub(crate) fn from_manifest(manifest: &toml::Table, project: &Path) -> Result<Self> {
        let mut config: Self = table_of(manifest, words::config::EXPORT, project)?;
        // What a pack claims by name ships, whether or not a scene names it.
        config
            .include
            .extend(config.packs.values().flat_map(|pack| &pack.files).cloned());
        Ok(config)
    }

    /// Whether the pack `name` is sealed. Cloud seals what does not say: it
    /// is asked to seal before it holds a key.
    #[must_use]
    pub fn seals(&self, name: &str) -> bool {
        self.packs
            .get(name)
            .and_then(|pack| pack.seal)
            .unwrap_or_else(|| self.seal || crate::seal::preparing())
    }

    /// Whether this export needs a key.
    #[must_use]
    pub fn seals_any(&self) -> bool {
        self.seal || self.packs.values().any(|pack| pack.seal == Some(true))
    }

    /// A path the project named, resolved against the project directory so a
    /// relative one means the same thing from any working directory.
    pub fn beside(project: &Path, named: &str) -> Option<PathBuf> {
        (!named.is_empty()).then(|| project.join(named))
    }

    /// Where a target's export goes when `-o` names nothing, or `None` for a
    /// project that declares no output and so exports where it stands.
    pub fn output_for(&self, project: &Path, target: &str, name: &str) -> Option<PathBuf> {
        Self::beside(project, &self.output).map(|dir| dir.join(target).join(name))
    }
}

/// One credential, read from the environment rather than the project.
///
/// The name is reported when it is missing, because "signing failed" without
/// the variable to set is the failure a first signed build hits.
pub(crate) fn secret(name: &str) -> Result<String> {
    std::env::var(name)
        .with_context(|| format!("{name} is not set; signing reads its credentials from there"))
}

/// A credential that has a default, so an absent one is not a failure.
pub(crate) fn secret_or(name: &str, fallback: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| fallback.to_string())
}

#[cfg(test)]
mod tests {
    use super::{ExportConfig, orientation_of};
    use std::path::Path;

    // The editor draws these keys from `settings.rs`, and a mode it offers
    // that this file cannot parse is a dropdown entry that fails an export.
    #[test]
    fn every_mode_the_editor_offers_can_be_read_back() {
        let schema: toml::Value =
            toml::from_str(crate::settings::EXPORT_SCHEMA).expect("the schema is TOML");
        for key in ["image_recode", "font_recode", "audio_recode"] {
            let options = schema[key]["options"]
                .as_array()
                .expect("an enum lists its options");
            for option in options {
                let word = option.as_str().expect("an option is a word");
                let manifest: toml::Table =
                    toml::from_str(&format!("[export]\n{key} = \"{word}\"\n")).unwrap();
                assert!(
                    ExportConfig::from_manifest(&manifest, Path::new(".")).is_ok(),
                    "the editor offers {key} = \"{word}\", which the exporter rejects"
                );
            }
        }
    }

    // A target's own tags are the ones its resolved `[export] tags` names,
    // including the ones only its override names.
    #[test]
    fn a_target_takes_the_tags_its_override_names() {
        let source =
            "[export]\ntags = [\"demo\"]\n\n[override.android.export]\ntags = [\"store\"]\n";
        let phone = super::tags_for(source, Some("android")).unwrap();
        let desktop = super::tags_for(source, Some("linux-x64")).unwrap();
        assert!(phone.has("store") && !phone.has("demo"), "{phone:?}");
        assert!(desktop.has("demo") && !desktop.has("store"), "{desktop:?}");
    }

    // A target reads its own answers: the same file exports one way for a
    // desktop and another for a phone.
    #[test]
    fn a_target_reads_the_override_it_answers_to() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("project.toml"),
            "[export]\noutput = \"builds\"\n\n\
             [override.mobile.export]\nimage_recode = \"quantized\"\n\n\
             [window]\norientation = \"portrait\"\n\n\
             [override.desktop.window]\norientation = \"any\"\n",
        )
        .unwrap();

        let desktop = ExportConfig::load(dir.path(), Some("linux-x64")).unwrap();
        let phone = ExportConfig::load(dir.path(), Some("android")).unwrap();
        assert_eq!(desktop.image_recode, crate::recode::ImageMode::Webp);
        assert_eq!(phone.image_recode, crate::recode::ImageMode::Quantized);
        assert_eq!(
            phone.output, "builds",
            "what no override touched still lands"
        );

        let manifest = super::manifest_for(dir.path(), Some("android")).unwrap();
        assert_eq!(
            orientation_of(&manifest),
            balaur::project::Orientation::Portrait
        );
        let manifest = super::manifest_for(dir.path(), Some("windows-x64")).unwrap();
        assert_eq!(orientation_of(&manifest), balaur::project::Orientation::Any);
    }

    #[test]
    fn a_store_without_its_own_version_takes_the_applications() {
        let manifest: toml::Table = toml::from_str(
            "[application]\nversion = \"1.4.0\"\n\n[android]\nversion = \"1.4.0-play\"\n",
        )
        .unwrap();
        let apple = crate::apple::AppleConfig::from_manifest(&manifest, Path::new(".")).unwrap();
        let android =
            crate::android::AndroidConfig::from_manifest(&manifest, Path::new(".")).unwrap();
        assert_eq!(apple.version, "1.4.0");
        assert_eq!(android.version, "1.4.0-play", "a store's own version wins");
    }

    #[test]
    fn a_windows_signature_is_read_from_its_own_table() {
        let manifest: toml::Table =
            toml::from_str("[windows]\ncertificate = \"signing/game.pfx\"\n").unwrap();
        let windows = super::WindowsConfig::from_manifest(&manifest, Path::new(".")).unwrap();
        assert_eq!(windows.certificate, "signing/game.pfx");
        assert_eq!(windows.timestamp_url, "http://timestamp.digicert.com");
        let moved: toml::Table =
            toml::from_str("[export]\nwindows_certificate = \"signing/game.pfx\"\n").unwrap();
        assert!(
            ExportConfig::from_manifest(&moved, Path::new(".")).is_err(),
            "a signing key under [export] is refused, not ignored"
        );
    }

    #[test]
    fn a_project_with_no_table_gets_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("project.toml"), "name = \"game\"\n").unwrap();
        let config = ExportConfig::load(dir.path(), None).unwrap();
        assert!(config.output.is_empty(), "no table exports where it stands");
        assert_eq!(config.output_for(dir.path(), "linux-x64", "game"), None);
    }

    #[test]
    fn the_table_is_read_and_paths_resolve_against_the_project() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("project.toml"),
            "[export]\noutput = \"builds\"\n",
        )
        .unwrap();

        let config = ExportConfig::load(dir.path(), None).unwrap();

        assert_eq!(
            config.output_for(dir.path(), "windows-x64", "game.exe"),
            Some(
                dir.path()
                    .join("builds")
                    .join("windows-x64")
                    .join("game.exe")
            )
        );
        assert_eq!(
            ExportConfig::beside(dir.path(), "signing/game.mobileprovision"),
            Some(dir.path().join("signing/game.mobileprovision"))
        );
        assert_eq!(ExportConfig::beside(dir.path(), ""), None);
    }

    // A misspelled key is a build that silently ships unsigned, so the table
    // refuses what it does not know.
    #[test]
    fn an_unknown_key_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("project.toml"),
            "[export]\noutptu = \"typo\"\n",
        )
        .unwrap();
        let err = ExportConfig::load(dir.path(), None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("[export]"), "{err}");
    }
}
