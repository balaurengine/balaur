//! What `[apple]` writes into a bundle beyond its plist: the provisioning
//! profile a signed build embeds and is checked against.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use balaur_export::Options;

const IDENTITY: &str = "Developer ID Application: Studio (AB12CD34EF)";

fn project(apple: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        format!(
            "[application]\nname = \"t\"\n\n[apple]\nbundle_id = \"com.studio.t\"\n\
             team_id = \"AB12CD34EF\"\nversion = \"1.0\"\nbuild_number = \"1\"\n{apple}"
        ),
    )
    .unwrap();
    dir
}

/// A provisioning profile granting `entitlements`: its plist, inside bytes
/// standing for the CMS envelope Apple's portal wraps it in.
fn profile(dir: &Path, entitlements: &[(&str, &str)]) -> PathBuf {
    let mut granted = String::new();
    for (key, value) in entitlements {
        let _ = writeln!(granted, "    <key>{key}</key>{value}");
    }
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Entitlements</key>
  <dict>
    <key>com.apple.application-identifier</key><string>AB12CD34EF.com.studio.t</string>
{granted}  </dict>
  <key>Name</key><string>t</string>
</dict>
</plist>"#
    );
    let path = dir.join("t.provisionprofile");
    std::fs::write(
        &path,
        [&[0x30, 0x80, 0x06, 0x09][..], plist.as_bytes(), &[0, 0]].concat(),
    )
    .unwrap();
    path
}

fn mac_runtime(dir: &Path) -> PathBuf {
    let path = dir.join("balaur-runtime-macos-universal");
    crate::mac::runtime(&path);
    path
}

fn export_mac(dir: &Path, sign: Option<&str>, profile: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    let app = dir.join("out").join("t.app");
    balaur_export::export(&Options {
        path: dir.to_path_buf(),
        output: Some(app.clone()),
        target: Some("macos-universal".into()),
        runtime: Some(mac_runtime(dir)),
        app: true,
        sign: sign.map(str::to_string),
        provisioning_profile: profile,
        ..Options::default()
    })?;
    Ok(app)
}

/// The keys `package_runtime.sh` writes from the SDK and the Xcode it built
/// a template with.
const TOOLCHAIN: &str = "<key>BuildMachineOSBuild</key><string>26B131</string>\
    <key>DTCompiler</key><string>com.apple.compilers.llvm.clang.1_0</string>\
    <key>DTPlatformName</key><string>iphoneos</string>\
    <key>DTPlatformVersion</key><string>27.1</string>\
    <key>DTSDKBuild</key><string>24A94232</string>\
    <key>DTSDKName</key><string>iphoneos27.1</string>\
    <key>DTXcode</key><string>2710</string>\
    <key>DTXcodeBuild</key><string>27A9275</string>";

/// An iOS template: its plist with `toolchain` in it, and a file standing
/// for the executable; and the stand-in catalog compiler an export onto it
/// runs (`stand_in_actool`, named by `BALAUR_ACTOOL`).
fn ios_runtime(dir: &Path, toolchain: &str) -> PathBuf {
    let tool = stand_in_actool(dir);
    // SAFETY: nextest runs each test in a process of its own.
    unsafe { std::env::set_var("BALAUR_ACTOOL", &tool) };
    let app = dir.join("Balaur.app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("Info.plist"),
        format!(
            "<plist><dict><key>CFBundleExecutable</key><string>Balaur</string>\
             <key>MinimumOSVersion</key><string>15.0</string>{toolchain}</dict></plist>"
        ),
    )
    .unwrap();
    std::fs::write(app.join("Balaur"), b"\0runtime\0").unwrap();
    app
}

/// A stand-in for the asset catalog compiler an iOS export runs, named by
/// `BALAUR_ACTOOL`: it takes actool's arguments, writes an `Assets.car` and
/// answers the icon's keys, so a device bundle is exported the same on a
/// runner with no actool (Windows, a Linux one without accord) as on a Mac.
fn stand_in_actool(dir: &Path) -> PathBuf {
    const KEYS: &str = "<plist><dict><key>CFBundleIcons</key><dict><key>CFBundlePrimaryIcon</key>\
<dict><key>CFBundleIconName</key><string>AppIcon</string></dict></dict></dict></plist>";
    if cfg!(windows) {
        let tool = dir.join("actool.cmd");
        let escaped = KEYS.replace('<', "^<").replace('>', "^>");
        std::fs::write(
            &tool,
            format!(
                "@echo off\r\nsetlocal\r\n:loop\r\nif \"%~1\"==\"\" goto done\r\n\
                 if \"%~1\"==\"--compile\" set \"out=%~2\"\r\n\
                 if \"%~1\"==\"--output-partial-info-plist\" set \"plist=%~2\"\r\n\
                 shift\r\ngoto loop\r\n:done\r\ntype nul > \"%out%\\Assets.car\"\r\n\
                 > \"%plist%\" echo {escaped}\r\n"
            ),
        )
        .unwrap();
        return tool;
    }
    let tool = dir.join("actool");
    std::fs::write(
        &tool,
        format!(
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do case $1 in --compile) out=$2;; \
             --output-partial-info-plist) plist=$2;; esac; shift; done\n\
             touch \"$out/Assets.car\"\nprintf '%s' '{KEYS}' > \"$plist\"\n"
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    tool
}

fn export_ios(dir: &Path, profile: Option<PathBuf>) -> anyhow::Result<PathBuf> {
    let app = dir.join("out").join("t.app");
    balaur_export::export(&Options {
        path: dir.to_path_buf(),
        output: Some(app.clone()),
        target: Some("ios".into()),
        runtime: Some(ios_runtime(dir, TOOLCHAIN)),
        provisioning_profile: profile,
        ..Options::default()
    })?;
    Ok(app)
}

/// The entitlements an export wrote beside its bundle, named for the project.
fn entitlements_in(dir: &Path) -> PathBuf {
    std::fs::read_dir(dir.join("out"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|e| e == "entitlements"))
        .expect("an entitlements file beside the bundle")
}

// The Dock, Finder and /Applications show a bundle's file name: exported
// into a folder (as docker/export.sh does), the .app and its executable are
// the game's name, never the project folder's (`/src` in a build sandbox).
#[test]
fn a_mac_app_exported_into_a_folder_is_named_for_the_game() {
    let dir = project("");
    let manifest = dir.path().join("project.toml");
    let named = std::fs::read_to_string(&manifest)
        .unwrap()
        .replace("name = \"t\"", "name = \"My Game\"");
    std::fs::write(&manifest, named).unwrap();
    let out = dir.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    balaur_export::export(&Options {
        path: dir.path().to_path_buf(),
        output: Some(out.clone()),
        target: Some("macos-universal".into()),
        runtime: Some(mac_runtime(dir.path())),
        app: true,
        ..Options::default()
    })
    .unwrap();
    assert!(out.join("My Game.app/Contents/MacOS/My Game").is_file());
}

#[test]
fn a_signed_mac_build_whose_capabilities_need_a_profile_is_refused_without_one() {
    let dir = project("capabilities = [\"sign-in-with-apple\", \"push-notifications\"]\n");
    let why = export_mac(dir.path(), Some(IDENTITY), None).unwrap_err();
    let why = format!("{why:#}");
    assert!(
        why.contains("sign-in-with-apple, push-notifications")
            && why.contains("macos_provisioning_profile"),
        "{why}"
    );
}

// iOS refuses a profile short of the capabilities; a Mac leaves out what its
// profile lacks, as a Developer ID profile lacks Sign in with Apple.
#[test]
fn a_profile_short_of_a_capability_is_refused_on_ios_and_narrows_a_mac() {
    let ios = project("capabilities = [\"game-center\"]\n");
    let granted = profile(ios.path(), &[]);
    let why = format!("{:#}", export_ios(ios.path(), Some(granted)).unwrap_err());
    assert!(
        why.contains("game-center (com.apple.developer.game-center)"),
        "{why}"
    );
    let mac = project("capabilities = [\"sign-in-with-apple\", \"push-notifications\"]\n");
    let granted = profile(
        mac.path(),
        &[(
            "com.apple.developer.aps-environment",
            "<string>production</string>",
        )],
    );
    export_mac(mac.path(), None, Some(granted)).unwrap();
    let entitlements = std::fs::read_to_string(entitlements_in(mac.path())).unwrap();
    assert!(
        entitlements.contains("com.apple.developer.aps-environment")
            && !entitlements.contains("applesignin"),
        "{entitlements}"
    );
}

#[test]
fn a_mac_bundle_embeds_its_profile_and_claims_the_push_environment_it_grants() {
    let dir = project(
        "capabilities = [\"push-notifications\"]\nmacos_provisioning_profile = \"t.provisionprofile\"\n",
    );
    profile(
        dir.path(),
        &[(
            "com.apple.developer.aps-environment",
            "<string>production</string>",
        )],
    );
    // Unsigned, as a build the signer finishes is: the profile still goes in.
    let app = export_mac(dir.path(), None, None).unwrap();
    let embedded = app.join("Contents/embedded.provisionprofile");
    assert_eq!(
        std::fs::read(&embedded).unwrap(),
        std::fs::read(dir.path().join("t.provisionprofile")).unwrap()
    );
    let entitlements = std::fs::read_to_string(entitlements_in(dir.path())).unwrap();
    assert!(
        entitlements.contains(
            "<key>com.apple.developer.aps-environment</key>\n  <string>production</string>"
        ),
        "the profile's environment, not the identity's guess: {entitlements}"
    );
    let beside: Vec<_> = std::fs::read_dir(dir.path().join("out"))
        .unwrap()
        .flatten()
        .collect();
    assert!(
        !beside.iter().any(|entry| entry
            .file_name()
            .to_string_lossy()
            .ends_with(".ad-hoc.entitlements")),
        "the ad-hoc file is the signature's alone"
    );
}

// A dev build with no identity exports without a profile, and the bundle
// still launches: its ad-hoc signature claims no entitlement only a profile
// grants. The file beside it keeps them, for a signer that comes later.
#[test]
fn an_ad_hoc_mac_build_needs_no_profile_and_writes_the_capabilities_beside_it() {
    let dir = project("capabilities = [\"sign-in-with-apple\"]\n");
    let app = export_mac(dir.path(), None, None).unwrap();
    assert!(!app.join("Contents/embedded.provisionprofile").exists());
    let entitlements = std::fs::read_to_string(entitlements_in(dir.path())).unwrap();
    assert!(
        entitlements.contains("com.apple.developer.applesignin"),
        "{entitlements}"
    );
    if cfg!(target_os = "macos") {
        let signed = std::process::Command::new("codesign")
            .args(["-d", "--entitlements", "-", "--xml"])
            .arg(&app)
            .output()
            .unwrap();
        let claimed = String::from_utf8_lossy(&signed.stdout);
        assert!(!claimed.contains("applesignin"), "{claimed}");
    }
}

// `-` is codesign's name for no certificate. Under the hardened runtime macOS
// refuses the libraries of a bundle signed so, and the game dies as it opens.
#[test]
fn a_dash_signs_a_mac_build_as_no_identity_does() {
    if !cfg!(target_os = "macos") {
        return;
    }
    let dir = project("macos_identity = \"Developer ID Application: Studio (AB12CD34EF)\"\n");
    let app = export_mac(dir.path(), Some("-"), None).unwrap();
    let signature = std::process::Command::new("codesign")
        .arg("-dv")
        .arg(&app)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&signature.stderr);
    assert!(said.contains("Signature=adhoc"), "{said}");
    assert!(!said.contains("runtime"), "{said}");
}

#[test]
fn an_ios_bundle_embeds_the_profile_it_is_checked_against() {
    let dir = project("capabilities = [\"sign-in-with-apple\"]\n");
    let granted = profile(
        dir.path(),
        &[(
            "com.apple.developer.applesignin",
            "<array><string>Default</string></array>",
        )],
    );
    let app = export_ios(dir.path(), Some(granted.clone())).unwrap();
    assert_eq!(
        std::fs::read(app.join("embedded.mobileprovision")).unwrap(),
        std::fs::read(granted).unwrap()
    );
}

#[test]
fn an_ios_build_under_the_templates_minimum_is_refused() {
    let dir = project("min_ios = \"14.0\"\n");
    let why = format!("{:#}", export_ios(dir.path(), None).unwrap_err());
    assert!(
        why.contains("min_ios = \"14.0\"") && why.contains("15.0"),
        "{why}"
    );
    export_ios(project("min_ios = \"15.0\"\n").path(), None).expect("the template's own");
}

// A flat runtime carries no plist: the floor is what its binary was built for.
#[cfg(target_os = "macos")]
#[test]
fn a_mac_build_under_its_binarys_minimum_is_refused() {
    let dir = project("min_macos = \"11.0\"\n");
    let why = format!("{:#}", export_mac(dir.path(), None, None).unwrap_err());
    assert!(
        why.contains("min_macos = \"11.0\"") && why.contains("12.0"),
        "{why}"
    );
}

// Associated domains are granted by a profile alone, as a capability is: a
// profile made before the App ID had them fails the export.
#[test]
fn associated_domains_need_a_profile_that_grants_them() {
    let dir = project("associated_domains = [\"applinks:t.studio.com\"]\n");
    let why = format!(
        "{:#}",
        export_mac(dir.path(), Some(IDENTITY), None).unwrap_err()
    );
    assert!(why.contains("associated_domains"), "{why}");
    let granted = profile(dir.path(), &[]);
    let why = format!("{:#}", export_ios(dir.path(), Some(granted)).unwrap_err());
    assert!(
        why.contains("associated_domains (com.apple.developer.associated-domains)"),
        "{why}"
    );
    let granted = profile(
        dir.path(),
        &[(
            "com.apple.developer.associated-domains",
            "<string>*</string>",
        )],
    );
    let app = export_ios(dir.path(), Some(granted)).unwrap();
    assert!(app.join("embedded.mobileprovision").is_file());
}

#[test]
fn a_scheme_reaches_the_bundles_plist() {
    let dir = project("schemes = [\"com.studio.t\"]\n");
    let app = export_ios(dir.path(), None).unwrap();
    let plist = std::fs::read_to_string(app.join("Info.plist")).unwrap();
    assert!(
        plist.contains("<key>CFBundleURLSchemes</key><array><string>com.studio.t</string></array>"),
        "{plist}"
    );
}

const STORE: &str = "category = \"public.app-category.education\"\n";

fn export_store(
    dir: &Path,
    sign: Option<&str>,
    profile: Option<PathBuf>,
) -> anyhow::Result<PathBuf> {
    let app = dir.join("out").join("t.app");
    balaur_export::export(&Options {
        path: dir.to_path_buf(),
        output: Some(app.clone()),
        target: Some("macos-universal".into()),
        runtime: Some(mac_runtime(dir)),
        app_store: true,
        sign: sign.map(str::to_string),
        provisioning_profile: profile,
        ..Options::default()
    })?;
    Ok(app)
}

const DISTRIBUTION: &str = "Apple Distribution: Studio (AB12CD34EF)";

#[test]
fn a_signed_mac_app_store_build_is_refused_without_its_profile_or_its_category() {
    let dir = project(STORE);
    let why = format!(
        "{:#}",
        export_store(dir.path(), Some(DISTRIBUTION), None).unwrap_err()
    );
    assert!(why.contains("Mac App Store provisioning profile"), "{why}");
    let uncategorized = project("");
    let granted = profile(uncategorized.path(), &[]);
    let why = format!(
        "{:#}",
        export_store(uncategorized.path(), None, Some(granted)).unwrap_err()
    );
    assert!(why.contains("[apple] category"), "{why}");
}

// An identity that names no installer of its own (a hash) has nothing to
// sign the .pkg with, and fails before anything is signed.
#[test]
fn a_mac_app_store_build_is_refused_without_an_installer_identity() {
    let dir = project(STORE);
    let granted = profile(dir.path(), &[]);
    let why = format!(
        "{:#}",
        export_store(dir.path(), Some("0123456789ABCDEF"), Some(granted)).unwrap_err()
    );
    assert!(why.contains("--installer-identity"), "{why}");
}

// With no identity on hand the build is still the store's: sandboxed, its
// profile inside, the capabilities the profile grants beside it for a
// signer, and on a Mac an unsigned .pkg beside the .app.
#[test]
fn a_mac_app_store_build_is_sandboxed_and_packaged() {
    let dir = project(&format!(
        "{STORE}capabilities = [\"sign-in-with-apple\", \"in-app-purchase\", \"push-notifications\"]\n"
    ));
    let granted = profile(
        dir.path(),
        &[
            (
                "com.apple.developer.applesignin",
                "<array><string>Default</string></array>",
            ),
            (
                "com.apple.developer.aps-environment",
                "<string>production</string>",
            ),
        ],
    );
    let app = export_store(dir.path(), None, Some(granted)).unwrap();
    assert!(app.join("Contents/embedded.provisionprofile").is_file());
    let entitlements = std::fs::read_to_string(entitlements_in(dir.path())).unwrap();
    for key in [
        "com.apple.security.app-sandbox",
        "com.apple.security.network.client",
        "<string>AB12CD34EF.com.studio.t</string>",
        "com.apple.developer.applesignin",
        "<key>com.apple.developer.aps-environment</key>\n  <string>production</string>",
    ] {
        assert!(entitlements.contains(key), "{key}: {entitlements}");
    }
    assert!(
        !entitlements.contains("com.apple.security.cs."),
        "no hardened-runtime exception: {entitlements}"
    );
    let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
    assert!(
        plist.contains(
            "<key>LSApplicationCategoryType</key><string>public.app-category.education</string>"
        ),
        "{plist}"
    );
    if cfg!(target_os = "macos") {
        assert!(dir.path().join("out/t.pkg").is_file());
    }
}

// Unsigned, the store's build needs no profile: the signer fits the
// entitlements beside it to one, and docker/pkg.py packages the .app.
#[test]
fn an_unsigned_mac_app_store_build_needs_no_profile() {
    let dir = project(&format!(
        "{STORE}capabilities = [\"sign-in-with-apple\", \"game-center\"]\n"
    ));
    let app = export_store(dir.path(), None, None).unwrap();
    assert!(!app.join("Contents/embedded.provisionprofile").exists());
    let entitlements = std::fs::read_to_string(entitlements_in(dir.path())).unwrap();
    for key in [
        "com.apple.security.app-sandbox",
        "<string>AB12CD34EF.com.studio.t</string>",
        "com.apple.developer.applesignin",
        "com.apple.developer.game-center",
    ] {
        assert!(entitlements.contains(key), "{key}: {entitlements}");
    }
    let Ok(python) = which::which("python3") else {
        return;
    };
    let packager = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docker/pkg.py");
    let pkg = dir.path().join("signer.pkg");
    let status = std::process::Command::new(python)
        .arg("-I")
        .arg(&packager)
        .arg(&app)
        .arg(&pkg)
        .status()
        .unwrap();
    assert!(status.success());
    let head = std::fs::read(&pkg).unwrap();
    assert_eq!(&head[..4], b"xar!");
    if let Ok(pkgutil) = which::which("pkgutil") {
        let listed = std::process::Command::new(pkgutil)
            .arg("--payload-files")
            .arg(&pkg)
            .output()
            .unwrap();
        let listed = String::from_utf8_lossy(&listed.stdout);
        assert!(
            listed
                .lines()
                .any(|line| line.starts_with("./t.app/Contents/MacOS/")),
            "{listed}"
        );
    }
}

#[test]
fn a_mac_app_store_build_is_neither_notarized_nor_a_steam_one() {
    let dir = project(&format!("{STORE}notarize = true\n"));
    let granted = profile(dir.path(), &[]);
    let why = format!(
        "{:#}",
        export_store(dir.path(), None, Some(granted)).unwrap_err()
    );
    assert!(why.contains("notarized"), "{why}");
}

// Forge exports to `-o /out/game`; the bundle inside the ipa and its
// executable are still the game's, as Xcode names them, and its plist
// carries what App Store Connect reads. Unix only: Windows has no `zip`.
#[cfg(unix)]
#[test]
fn an_ipa_holds_the_bundle_named_for_the_game_with_its_store_keys() {
    let dir = project("");
    let out = dir.path().join("out").join("game");
    balaur_export::export(&Options {
        path: dir.path().to_path_buf(),
        output: Some(out.clone()),
        target: Some("ios".into()),
        runtime: Some(ios_runtime(dir.path(), TOOLCHAIN)),
        ipa: true,
        ..Options::default()
    })
    .unwrap();
    assert!(out.join("t").is_file() && !out.join("Balaur").exists());
    let plist = std::fs::read_to_string(out.join("Info.plist")).unwrap();
    for line in [
        "<key>CFBundleExecutable</key><string>t</string>",
        "<key>DTSDKName</key><string>iphoneos27.1</string>",
        "<key>UIRequiredDeviceCapabilities</key><array><string>arm64</string></array>",
    ] {
        assert!(plist.contains(line), "{line}: {plist}");
    }
    let listing = std::process::Command::new("unzip")
        .arg("-Z1")
        .arg(dir.path().join("out").join("game.ipa"))
        .output()
        .unwrap();
    let listing = String::from_utf8(listing.stdout).unwrap();
    assert!(
        listing.lines().any(|line| line == "Payload/t.app/t"),
        "{listing}"
    );
}

#[test]
fn a_device_export_from_a_template_without_its_toolchain_keys_is_refused() {
    let dir = project("");
    let why = format!(
        "{:#}",
        balaur_export::export(&Options {
            path: dir.path().to_path_buf(),
            output: Some(dir.path().join("out").join("t.app")),
            target: Some("ios".into()),
            runtime: Some(ios_runtime(dir.path(), "")),
            ..Options::default()
        })
        .unwrap_err()
    );
    assert!(
        why.contains("DTPlatformName") && why.contains("package_runtime.sh"),
        "{why}"
    );
}

/// `[microphone]` as a game writes it.
const MICROPHONE: &str = "\n[microphone]\nusage = \"To hear you say it.\"\n";
const MICROPHONE_KEY: &str =
    "<key>NSMicrophoneUsageDescription</key><string>To hear you say it.</string>";

fn claimed(app: &Path) -> String {
    let signed = std::process::Command::new("codesign")
        .args(["-d", "--entitlements", "-", "--xml"])
        .arg(app)
        .output()
        .unwrap();
    String::from_utf8_lossy(&signed.stdout).into_owned()
}

// An ad-hoc build claims the microphone too: without it the hardened runtime
// or the sandbox answers no for the person.
#[test]
fn a_mac_game_asks_for_the_microphone_only_with_its_table() {
    for (table, asks) in [("", false), (MICROPHONE, true)] {
        let dir = project(table);
        let app = export_mac(dir.path(), None, None).unwrap();
        let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
        assert_eq!(plist.contains(MICROPHONE_KEY), asks, "{plist}");
        let written = std::fs::read_to_string(entitlements_in(dir.path())).unwrap();
        assert_eq!(written.contains("device.audio-input"), asks, "{written}");
        if cfg!(target_os = "macos") {
            let claimed = claimed(&app);
            assert_eq!(claimed.contains("device.audio-input"), asks, "{claimed}");
        }
    }
}

// The App Store refuses a build that holds the call asking for the microphone
// and says no reason for it, so a game without `[microphone]` ships none of it.
#[test]
fn an_ios_game_carries_the_microphones_question_only_with_its_table() {
    for (table, asks) in [("", false), (MICROPHONE, true)] {
        let dir = project(table);
        let template = dir
            .path()
            .join("Balaur.app/Frameworks/BalaurMicrophone.framework");
        std::fs::create_dir_all(&template).unwrap();
        std::fs::write(template.join("BalaurMicrophone"), b"\0library\0").unwrap();
        let app = export_ios(dir.path(), None).unwrap();
        let plist = std::fs::read_to_string(app.join("Info.plist")).unwrap();
        assert_eq!(plist.contains(MICROPHONE_KEY), asks, "{plist}");
        let framework = app.join("Frameworks/BalaurMicrophone.framework");
        assert_eq!(framework.join("BalaurMicrophone").is_file(), asks);
        assert_eq!(app.join("Frameworks").exists(), asks);
        if asks {
            let plist = std::fs::read_to_string(framework.join("Info.plist")).unwrap();
            assert!(plist.contains("com.studio.t.balaurmicrophone"), "{plist}");
        }
    }
}

#[test]
fn an_ios_template_with_no_microphone_framework_is_refused_a_microphone() {
    let dir = project(MICROPHONE);
    let why = format!("{:#}", export_ios(dir.path(), None).unwrap_err());
    assert!(
        why.contains("[microphone]") && why.contains("package_runtime.sh"),
        "{why}"
    );
}

#[test]
fn a_projects_own_words_for_the_microphone_win() {
    let own = "[apple.plist]\nNSMicrophoneUsageDescription = \"Mine.\"\n";
    let dir = project(&format!("{own}{MICROPHONE}"));
    let app = export_mac(dir.path(), None, None).unwrap();
    let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
    assert_eq!(plist.matches("NSMicrophoneUsageDescription").count(), 1);
    assert!(plist.contains("Mine."), "{plist}");
}
