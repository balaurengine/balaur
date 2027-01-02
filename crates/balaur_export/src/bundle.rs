//! Exporting to a platform whose game is a directory rather than a file: the
//! iOS `.app`, the Android APK layout, the web directory a static host
//! serves, and the signed macOS `.app`.
//!
//! Split out of `main.rs`, which keeps the command line itself.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::android::AndroidConfig;
use crate::apple::{AppleConfig, Build, IosTemplate, Platform};
use crate::icon::Icons;
use crate::profile::Profile;
use crate::roots_for_message;
use crate::vocabulary::{keys, words};

/// Where a Mac bundle carries its provisioning profile, under `Contents`.
pub(crate) const EMBEDDED_MAC_PROFILE: &str = "embedded.provisionprofile";
pub(crate) const WEB_MODULE: &str = "balaur_bg.wasm";

/// Where an iOS bundle carries its own, at its top.
pub(crate) const EMBEDDED_IOS_PROFILE: &str = "embedded.mobileprovision";

/// A platform whose game is a directory the OS launches, not a file it runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bundle {
    /// An `.app`, with the pack beside the executable inside it.
    Ios,
    /// An APK layout, with the pack under `assets/`.
    Android,
    /// A directory for a static host: the shell page, the wasm and its
    /// glue, and the pack beside them.
    Web,
}

impl Bundle {
    /// A variant (`ios-2d`) is its platform's bundle over a template of its own,
    /// and so is the simulator: `ios-sim` is the same `.app` over a template
    /// built for it.
    pub(crate) fn for_target(target: &str) -> Option<Self> {
        match crate::split_variant(target).0 {
            words::targets::IOS | words::targets::IOS_SIM => Some(Self::Ios),
            words::targets::ANDROID => Some(Self::Android),
            words::targets::WEB => Some(Self::Web),
            _ => None,
        }
    }

    /// The runtime directory `package_runtime.sh` produces for `target`. An
    /// iOS variant's `.app` sits in a directory named for it.
    fn runtime_dir(self, target: &str) -> String {
        match self {
            Self::Ios if target == words::targets::IOS => "Balaur.app".to_string(),
            Self::Ios => format!("balaur-runtime-{target}/Balaur.app"),
            Self::Android | Self::Web => format!("balaur-runtime-{target}"),
        }
    }

    pub(crate) const fn platform(self) -> &'static str {
        match self {
            Self::Ios => words::targets::IOS,
            Self::Android => words::targets::ANDROID,
            Self::Web => words::targets::WEB,
        }
    }
}

/// The page a web export ships, unless the project has `web/index.html` of
/// its own. `{{title}}`, `{{pack}}` and `{{icons}}` are filled in.
const WEB_SHELL: &str = include_str!("web/index.html");

/// Every file of the project's `web/` folder but its `index.html`, as a
/// path inside the folder and its bytes: what a page of its own links to
/// (a picture, a font, a stylesheet), copied beside it. The picture
/// `[application] splash` names comes along as `splash.<ext>`, unless
/// `web/` has a file of that name.
///
/// # Errors
/// If a file there, or the splash, cannot be read.
pub(crate) fn web_files(project: &Path, manifest: &toml::Table) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let fs = balaur::files::default_backend();
    let original = crate::config::manifest_text(project).unwrap_or_default();
    let mut keys = balaur::pack::seal::key_paths(&toml::from_str(&original)?);
    keys.extend(balaur::pack::seal::key_paths(manifest));
    let excluded: Vec<_> = keys
        .iter()
        .map(|p| fs.canonicalize(&project.join(p)))
        .collect();
    let root = project.join(words::targets::WEB);
    let mut found = Vec::new();
    let mut dirs = vec![root.clone()];
    while let Some(dir) = dirs.pop() {
        if !fs.is_dir(&dir) {
            continue;
        }
        for (name, is_dir) in fs.list(&dir) {
            let path = dir.join(&name);
            if is_dir {
                dirs.push(path);
                continue;
            }
            let rel = path.strip_prefix(&root).unwrap_or(&path).to_path_buf();
            if rel == Path::new("index.html") || excluded.contains(&fs.canonicalize(&path)) {
                continue;
            }
            found.push((rel, fs.read(&path)?));
        }
    }
    if let Some(splash) = manifest
        .get(keys::APPLICATION)
        .and_then(|a| a.get(crate::launch::SPLASH))
        .and_then(toml::Value::as_str)
        .filter(|path| !path.trim().is_empty())
    {
        anyhow::ensure!(
            !excluded.contains(&fs.canonicalize(&project.join(splash))),
            "splash names a pack key"
        );
        let mut beside = PathBuf::from(crate::launch::SPLASH);
        if let Some(ext) = Path::new(splash).extension() {
            beside.set_extension(ext);
        }
        if !found.iter().any(|(rel, _)| *rel == beside) {
            let bytes = fs
                .read(&project.join(splash))
                .with_context(|| format!("[application] splash = \"{splash}\""))?;
            found.push((beside, bytes));
        }
    }
    found.sort();
    Ok(found)
}

/// The shell for a project: its own, or the built-in one.
///
/// # Errors
/// If the project has a shell of its own that cannot be read as text.
pub fn web_shell(project: &Path) -> Result<String> {
    // Through the file backend, so a project edited in a browser ships its
    // own shell page the same way one on a disk does.
    let fs = balaur::files::default_backend();
    let own = project.join(words::targets::WEB).join("index.html");
    if fs.exists(&own) && !fs.is_dir(&own) {
        let manifest = crate::config::manifest_text(project).unwrap_or_default();
        let own_path = fs.canonicalize(&own);
        anyhow::ensure!(
            !balaur::pack::seal::key_paths(&toml::from_str(&manifest)?)
                .iter()
                .any(|key| fs.canonicalize(&project.join(key)) == own_path),
            "web shell names a pack key"
        );
        let bytes = fs.read(&own)?;
        return String::from_utf8(bytes).with_context(|| format!("{} is not text", own.display()));
    }
    Ok(WEB_SHELL.to_string())
}

/// Replace what an earlier export wrote, and refuse anything else: `-o .`
/// would otherwise delete the working directory before writing into it.
fn replace_export(dir: &Path, pack_inside: &Path) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    let empty = std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_none());
    anyhow::ensure!(
        dir.join(pack_inside).exists() || empty,
        "{} already exists and is not an export of this game; \
         move it aside or name another output with -o",
        dir.display()
    );
    std::fs::remove_dir_all(dir).with_context(|| format!("replacing {}", dir.display()))
}

/// Whether a bundle's file called `file` is its default pack or a named one.
pub(crate) fn is_pack(file: &Path) -> bool {
    file.to_str()
        .and_then(|file| file.strip_prefix(balaur::standalone::BUNDLED_PACK))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// Copy a bundle runtime and put the pack where that platform looks for it.
#[allow(
    clippy::too_many_arguments,
    reason = "what to write, and what each platform adds; a struct here would exist to satisfy a count"
)]
pub(crate) fn export_bundle(
    kind: Bundle,
    runtime: &Path,
    pieces: &crate::seal::Pieces,
    name: &str,
    output: Option<PathBuf>,
    apple: &AppleConfig,
    android: &AndroidConfig,
    shell: &str,
    web_assets: &[(PathBuf, Vec<u8>)],
    icons: Option<&Icons>,
) -> Result<PathBuf> {
    let mark;
    let icons = if kind == Bundle::Web {
        icons
    } else {
        mark = crate::icon_or_mark(icons, kind.platform())?;
        Some(&*mark)
    };
    if kind == Bundle::Ios {
        apple.check(Platform::Ios)?;
        if let Some(floor) = template_floor(&runtime.join("Info.plist")) {
            apple.check_floor(Platform::Ios, floor)?;
        }
    }
    let long_name = match kind {
        Bundle::Ios => apple.long_name(Platform::Ios),
        Bundle::Android => android.long_name(),
        Bundle::Web => None,
    };
    if let Some(why) = long_name {
        tracing::warn!("{why}");
    }
    let output = output.unwrap_or_else(|| PathBuf::from(bundle_name(kind, name, apple)));
    let inside = match kind {
        Bundle::Ios | Bundle::Web => PathBuf::from(balaur::standalone::BUNDLED_PACK),
        Bundle::Android => Path::new(words::bundle::ASSETS).join(balaur::standalone::BUNDLED_PACK),
    };
    if let Some(dir) = output.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    replace_export(&output, &inside)?;
    copy_dir(runtime, &output)?;
    // After the copy, because both read the layout the runtime just became:
    // a game keeps the ABIs it names, and the manifest stops being the
    // runtime's own.
    if kind == Bundle::Android {
        android.prune(&output)?;
        let path = output.join("AndroidManifest.xml");
        let staged = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let mut xml = android.manifest(&staged)?;
        xml = android.libraries(&output, &xml)?;
        xml = android.notification_icon(&output, &xml)?;
        if let Some(icons) = icons {
            icons.write_android(&output)?;
            xml = crate::android::name_icon(&xml);
            if let Some(launch) = icons.launch() {
                launch.write_android(&output)?;
                xml = crate::launch::name_style(&xml)?;
            }
        }
        balaur::whole::write_cached(&path, xml)
            .with_context(|| format!("writing {}", path.display()))?;
    }
    let packs = match kind {
        Bundle::Ios | Bundle::Web => std::borrow::Cow::Borrowed(output.as_path()),
        Bundle::Android => {
            let assets = output.join(words::bundle::ASSETS);
            std::fs::create_dir_all(&assets)?;
            std::borrow::Cow::Owned(assets)
        }
    };
    pieces.write_named(&packs)?;
    let pack_path = packs.join(balaur::standalone::BUNDLED_PACK);
    balaur::whole::write_cached(&pack_path, &pieces.default)
        .with_context(|| format!("writing {}", pack_path.display()))?;
    if kind == Bundle::Web {
        let page = crate::icon::web_page(shell, name, balaur::standalone::BUNDLED_PACK, icons);
        for (file, bytes) in web_assets {
            if file == Path::new(WEB_MODULE) || is_pack(file) {
                continue;
            }
            let path = output.join(file);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            balaur::whole::write_cached(&path, bytes)
                .with_context(|| format!("writing {}", path.display()))?;
        }
        let index = output.join("index.html");
        balaur::whole::write_cached(&index, page)
            .with_context(|| format!("writing {}", index.display()))?;
        for (file, bytes) in icons.map(|i| i.web_files(name)).unwrap_or_default() {
            let path = output.join(&file);
            balaur::whole::write_cached(&path, bytes)
                .with_context(|| format!("writing {}", path.display()))?;
        }
        tracing::info!(
            "exported for the web -> {} (serve the directory; the page fetches the pack beside it)",
            output.display()
        );
        return Ok(output);
    }
    if kind == Bundle::Ios {
        write_ios_plist(&output, name, apple, icons)?;
    }
    tracing::info!("exported for {} -> {}", kind.platform(), output.display());
    Ok(output)
}

/// What a bundle is called when `--output` names nothing: an iOS one for its
/// product, as Xcode names it, the others for the project.
pub(crate) fn bundle_name(kind: Bundle, name: &str, apple: &AppleConfig) -> String {
    match kind {
        Bundle::Ios => format!("{}.app", apple.product_name()),
        Bundle::Android => format!("{name}-android"),
        Bundle::Web => format!("{name}-web"),
    }
}

/// An iOS bundle's own `Info.plist` over the template's, its executable
/// named for the product, its privacy manifest, and the entitlements beside
/// it for the identity the project declares. A device bundle App Store
/// Connect would refuse fails here, naming the keys.
fn write_ios_plist(
    output: &Path,
    name: &str,
    apple: &AppleConfig,
    icons: Option<&Icons>,
) -> Result<()> {
    let plist = output.join("Info.plist");
    let staged =
        std::fs::read_to_string(&plist).with_context(|| format!("reading {}", plist.display()))?;
    let template = IosTemplate::read(&staged)
        .with_context(|| format!("reading the template's {}", plist.display()))?;
    let runtime = output.join(template.executable.as_deref().unwrap_or("Balaur"));
    let binary =
        std::fs::read(&runtime).with_context(|| format!("reading {}", runtime.display()))?;
    let template = template.built(&binary);
    let executable = apple.product_name();
    let named = output.join(&executable);
    if named != runtime {
        anyhow::ensure!(
            !named.exists(),
            "[application] name names {executable}, which the iOS bundle already holds: \
             the executable is named for the game"
        );
        let moved = std::fs::rename(&runtime, &named); // whole: one file moved inside the bundle
        moved.with_context(|| format!("naming {} {executable}", runtime.display()))?;
    }
    let icon_keys = match icons {
        Some(icons) => icons.write_ios(output, &apple.min_ios, template.simulator)?,
        None => String::new(),
    };
    keep_microphone(output, apple, &template)?;
    crate::apple::privacy::write(output, Platform::Ios, apple, &binary)?;
    let text = apple.ios_plist(&executable, &icon_keys, &template)?;
    crate::apple::store::check(&text, &template, crate::apple::store::Part::App)?;
    balaur::whole::write_cached(&plist, text)
        .with_context(|| format!("writing {}", plist.display()))?;
    // The identity the project declares, which `--sign` may replace; the
    // signing step writes this file again for the one it signs with.
    let declared = crate::identity(None, &apple.ios_identity);
    if let Some(path) = apple.write_entitlements(
        output,
        name,
        Platform::Ios,
        crate::apple::Build::of(declared),
        false,
        false,
    )? {
        tracing::info!(
            "entitlements -> {} (codesign --entitlements {} --sign <identity> {})",
            path.display(),
            path.display(),
            output.display()
        );
    }
    Ok(())
}

/// The template's framework that asks for the microphone, kept with a plist
/// of its own for a game that asks and dropped from every other: the App
/// Store refuses a build holding that call with no reason beside it.
fn keep_microphone(output: &Path, apple: &AppleConfig, template: &IosTemplate) -> Result<()> {
    let name = words::bundle::MICROPHONE;
    let frameworks = output.join("Frameworks");
    let dir = frameworks.join(format!("{name}.framework"));
    if !apple.microphone_usage.is_empty() {
        anyhow::ensure!(
            dir.join(name).is_file(),
            "[microphone] asks for the microphone, and this iOS template carries no {name}.framework: \
             build the template again with scripts/package_runtime.sh"
        );
        let plist = apple.framework_plist(name, template.platform(), &template.toolchain)?;
        crate::apple::store::check(&plist, template, crate::apple::store::Part::Framework)?;
        return balaur::whole::write_cached(dir.join("Info.plist"), plist)
            .with_context(|| format!("writing {name}.framework's Info.plist"));
    }
    if dir.is_dir() {
        std::fs::remove_dir_all(&dir).with_context(|| format!("dropping {}", dir.display()))?;
        // The template's only one: an empty directory is left by no Xcode.
        let _ = std::fs::remove_dir(&frameworks);
    }
    Ok(())
}

/// The executable a bundle's plist names: the template's before an export
/// writes its own, the product's after.
pub(crate) fn bundle_executable(plist: &Path) -> Option<String> {
    crate::plist::string_at(plist, crate::apple::store::EXECUTABLE)
}

/// The OS the template was built for, from its own plist's
/// `MinimumOSVersion`, which `package_runtime.sh` writes from the target it
/// builds with.
fn template_floor(plist: &Path) -> Option<(u32, u32)> {
    crate::apple::version_of(&crate::plist::string_at(
        plist,
        crate::apple::store::MINIMUM_OS,
    )?)
}

pub(crate) fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("creating {}", to.display()))?;
    for entry in
        std::fs::read_dir(from).with_context(|| format!("reading runtime {}", from.display()))?
    {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            balaur::whole::copy_cached(entry.path(), &target)?;
            // The executable inside an .app has to stay executable, and a
            // runtime that came through an artifact store has already lost
            // the bit once.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(entry.path())?.permissions().mode();
                if mode & 0o111 != 0 {
                    std::fs::set_permissions(
                        &target,
                        std::fs::Permissions::from_mode(mode | 0o755),
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// A macOS game as a signable `.app`: the runtime binary untouched, the
/// pack a resource beside it (`standalone::own_pack` looks there inside a
/// bundle), the extensions in `Contents/PlugIns`, a `--steam` export's
/// `steam_api` in `Contents/MacOS`, and `codesign` run over the result.
#[allow(
    clippy::too_many_arguments,
    reason = "what to write, and what a Mac adds, as `export_bundle` takes them"
)]
pub(crate) fn export_macos_app(
    runtime: &Path,
    pieces: &crate::seal::Pieces,
    name: &str,
    output: Option<PathBuf>,
    sign: Option<&str>,
    apple: &AppleConfig,
    project: &Path,
    icons: Option<&Icons>,
    native: Option<&crate::native::Request>,
    steam: &crate::steam::Steam,
    profile: Option<&Path>,
) -> Result<PathBuf> {
    let icons = crate::icon_or_mark(icons, words::native::MACOS)?;
    apple.check(Platform::Macos)?;
    if let Some(why) = apple.long_name(Platform::Macos) {
        tracing::warn!("{why}");
    }
    let bytes =
        std::fs::read(runtime).with_context(|| format!("reading runtime {}", runtime.display()))?;
    // A flat runtime has no plist to say what it was built for; its binary does.
    if let Some(floor) = crate::macho::minimum_os(&bytes) {
        apple.check_floor(Platform::Macos, floor)?;
    }
    // Read before anything is written: a signature with no profile fails the
    // export rather than the first launch, and what a profile does not grant
    // is left out of what the bundle claims.
    let granted = profile.map(Profile::read).transpose()?;
    let kept;
    let apple = match (&granted, profile) {
        (Some(granted), Some(path)) => {
            let narrowed = apple.granted_by(Platform::Macos, granted, path);
            // An ad-hoc signature claims nothing only a profile names.
            kept = match sign {
                Some(_) => narrowed.signed_against(Platform::Macos, granted),
                None => narrowed,
            };
            &kept
        }
        _ if sign.is_some() => {
            apple.needs_profile(Platform::Macos)?;
            apple
        }
        _ => apple,
    };
    let app = output.unwrap_or_else(|| PathBuf::from(format!("{name}.app")));
    if let Some(dir) = app.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let macos_dir = app.join("Contents").join("MacOS");
    let resources = app.join("Contents").join("Resources");
    replace_export(
        &app,
        &Path::new("Contents")
            .join("Resources")
            .join(balaur::standalone::BUNDLED_PACK),
    )?;
    std::fs::create_dir_all(&macos_dir)?;
    std::fs::create_dir_all(&resources)?;
    let executable = macos_dir.join(name);
    balaur::standalone::write_executable(&executable, &bytes, runtime)?;
    // Before codesign, which signs nested code first and seals it into the bundle.
    crate::extensions::ship_for(project, &bytes, &executable)?;
    // Beside the executable, as Valve's `@loader_path` install name says; its
    // app id file goes beside the bundle, outside the seal.
    let run_from = app.parent().unwrap_or_else(|| Path::new(""));
    crate::steam::ship_for(
        steam,
        Some(words::targets::MACOS_UNIVERSAL),
        runtime,
        &bytes,
        &executable,
        run_from,
    )?;
    let scripts_native = match native {
        Some(request) => {
            crate::native::build_desktop(&executable, words::targets::MACOS_UNIVERSAL, request)?
                .is_some()
        }
        None => false,
    };
    balaur::whole::write_cached(
        resources.join(balaur::standalone::BUNDLED_PACK),
        &pieces.default,
    )?;
    pieces.write_named(&resources)?;
    let icon_keys = icons.write_macos(&app, &apple.min_macos)?;
    balaur::whole::write_cached(
        app.join("Contents").join("Info.plist"),
        apple.macos_plist(name, &icon_keys)?,
    )?;
    crate::apple::privacy::write(&app, Platform::Macos, apple, &bytes)?;
    sign_mac_app(
        &app,
        name,
        sign,
        apple,
        profile,
        granted.as_ref(),
        !scripts_native,
        steam.build,
    )?;
    tracing::info!(
        "exported {} ({} signature)",
        app.display(),
        match sign {
            _ if crate::seal::preparing() => "pending",
            Some(identity) => identity,
            None if cfg!(target_os = "macos") => "ad-hoc",
            None => "no",
        }
    );
    Ok(app)
}

/// Embed the profile, write the entitlements beside the bundle and sign it:
/// ad hoc with the hardened runtime's exceptions and the microphone alone when
/// no identity does, and without the hardened runtime for the Mac App Store.
#[allow(
    clippy::too_many_arguments,
    reason = "what one signature reads, as `export_macos_app` holds it"
)]
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "two independent exceptions the hardened runtime is asked for"
)]
fn sign_mac_app(
    app: &Path,
    name: &str,
    sign: Option<&str>,
    apple: &AppleConfig,
    profile: Option<&Path>,
    granted: Option<&Profile>,
    scripts_on_engine: bool,
    steam: bool,
) -> Result<()> {
    // Inside the bundle before codesign seals it, where macOS looks for it.
    if let Some(path) = profile {
        let embedded = app.join("Contents").join(EMBEDDED_MAC_PROFILE);
        balaur::whole::copy_cached(path, &embedded)
            .with_context(|| format!("copying the provisioning profile {}", path.display()))?;
    }
    let build = granted
        .and_then(|granted| Build::granted(granted, Platform::Macos))
        .unwrap_or_else(|| Build::of(sign));
    // The store's build runs without the hardened runtime, so asks for none
    // of its exceptions.
    let jit = scripts_on_engine && !apple.app_store;
    // Beside the bundle whatever signs it here: a signer that applies the
    // identity later reads the capabilities from it.
    let entitlements = apple.write_entitlements(app, name, Platform::Macos, build, jit, steam)?;
    if crate::seal::preparing() {
        return Ok(());
    }
    let restricted = apple.restricted(Platform::Macos);
    let ad_hoc = sign.is_none() && !restricted.is_empty() && cfg!(target_os = "macos");
    if ad_hoc {
        let names: Vec<&str> = restricted.iter().map(|(name, _)| *name).collect();
        tracing::warn!(
            "an ad-hoc signature leaves out what only a provisioning profile grants: {} \
             answer as unavailable until the bundle is signed with an identity and its profile",
            names.join(", ")
        );
    }
    let signed_with = if ad_hoc {
        apple.write_ad_hoc_entitlements(app, name, jit, steam)?
    } else {
        entitlements
    };
    let signed = crate::sign::codesign(app, sign, signed_with.as_deref(), !apple.app_store);
    if ad_hoc && let Some(path) = &signed_with {
        let _ = std::fs::remove_file(path);
    }
    signed?;
    if sign.is_some() {
        crate::sign::verify(app)?;
        if granted.is_some() && cfg!(target_os = "macos") {
            crate::apple::store::check_signature(
                &crate::sign::signed_entitlements(app)?,
                Platform::Macos,
                apple,
            )?;
        }
    }
    Ok(())
}

/// Find the bundle runtime for a mobile or web target.
pub(crate) fn find_bundle_runtime(
    kind: Bundle,
    target: &str,
    roots: &[PathBuf],
) -> Result<PathBuf> {
    let dir = kind.runtime_dir(target);
    for root in roots {
        let candidate = root.join(&dir);
        if candidate.is_dir() {
            return Ok(candidate);
        }
    }
    anyhow::bail!(
        "no {target} runtime (looked for {dir} in: {}). Unpack balaur-runtime-{target} \
         from the release into the runtimes directory, or pass --runtime <dir>.",
        roots_for_message(roots),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // `-o .` names a directory full of someone's work; only a directory this
    // exporter wrote may be replaced.
    #[test]
    fn replacing_refuses_a_directory_that_is_not_an_export() {
        let dir = tempfile::tempdir().unwrap();
        let occupied = dir.path().join("Documents");
        std::fs::create_dir(&occupied).unwrap();
        std::fs::write(occupied.join("thesis.txt"), b"years of work").unwrap();

        let err = replace_export(&occupied, Path::new(balaur::standalone::BUNDLED_PACK))
            .unwrap_err()
            .to_string();

        assert!(err.contains("not an export"), "{err}");
        assert!(occupied.join("thesis.txt").exists());
    }

    #[test]
    fn replacing_removes_an_earlier_export_of_this_game() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("game.app");
        std::fs::create_dir(&app).unwrap();
        std::fs::write(app.join(balaur::standalone::BUNDLED_PACK), b"pack").unwrap();

        replace_export(&app, Path::new(balaur::standalone::BUNDLED_PACK)).unwrap();

        assert!(!app.exists());
    }

    #[test]
    fn a_web_export_is_the_runtime_the_pack_and_a_page_that_names_both() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = dir.path().join("balaur-runtime-web");
        std::fs::create_dir(&runtime).unwrap();
        std::fs::write(runtime.join("balaur.js"), b"export default 1;").unwrap();
        std::fs::write(runtime.join("balaur_bg.wasm"), b"\0asm").unwrap();
        let out = dir.path().join("game-web");

        export_bundle(
            Bundle::Web,
            &runtime,
            &crate::seal::Pieces {
                default: b"pack".to_vec(),
                named: vec![("game.bpak.words".into(), b"words".to_vec())],
            },
            "Tide",
            Some(out.clone()),
            &AppleConfig::default(),
            &AndroidConfig::default(),
            WEB_SHELL,
            &[],
            None,
        )
        .unwrap();

        assert_eq!(
            std::fs::read(out.join("balaur.js")).unwrap(),
            b"export default 1;"
        );
        assert_eq!(std::fs::read(out.join("balaur_bg.wasm")).unwrap(), b"\0asm");
        assert_eq!(
            std::fs::read(out.join(balaur::standalone::BUNDLED_PACK)).unwrap(),
            b"pack"
        );
        assert_eq!(
            std::fs::read(out.join("game.bpak.words")).unwrap(),
            b"words"
        );
        let page = std::fs::read_to_string(out.join("index.html")).unwrap();
        assert!(page.contains("<title>Tide</title>"), "{page}");
        assert!(
            page.contains(&format!("./{}", balaur::standalone::BUNDLED_PACK)),
            "the page fetches the pack beside it: {page}"
        );
        assert!(!page.contains("{{"), "every placeholder was filled: {page}");
    }

    #[test]
    fn the_splash_goes_beside_the_page_unless_web_has_its_own() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("art")).unwrap();
        std::fs::write(dir.path().join("art").join("logo.png"), b"splash").unwrap();
        let manifest: toml::Table =
            toml::from_str("[application]\nsplash = \"art/logo.png\"").unwrap();

        assert_eq!(
            web_files(dir.path(), &manifest).unwrap(),
            [(PathBuf::from("splash.png"), b"splash".to_vec())]
        );

        std::fs::create_dir(dir.path().join("web")).unwrap();
        std::fs::write(dir.path().join("web").join("splash.png"), b"mine").unwrap();
        assert_eq!(
            web_files(dir.path(), &manifest).unwrap(),
            [(PathBuf::from("splash.png"), b"mine".to_vec())]
        );
    }

    #[test]
    fn a_projects_own_page_wins_over_the_built_in_shell() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("web")).unwrap();
        std::fs::write(dir.path().join("web").join("index.html"), "<p>mine</p>").unwrap();
        assert_eq!(web_shell(dir.path()).unwrap(), "<p>mine</p>");
        let other = tempfile::tempdir().unwrap();
        assert_eq!(web_shell(other.path()).unwrap(), WEB_SHELL);
    }

    #[test]
    fn replacing_accepts_an_empty_directory_the_user_made() {
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("out");
        std::fs::create_dir(&empty).unwrap();

        replace_export(&empty, Path::new(balaur::standalone::BUNDLED_PACK)).unwrap();

        assert!(!empty.exists());
    }
}
