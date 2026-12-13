//! App icons: the picture `[application] icon` names, written the way each
//! platform reads one. `icon_dark` and `icon_monochrome` add the forms iOS,
//! macOS, Android and a browser show in a dark or a tinted theme.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::launch::Launch;
use crate::vocabulary::keys;
use crate::vocabulary::words;
use anyhow::{Context, Result, bail};
use image::imageops::FilterType;
use image::{ImageEncoder, RgbaImage};

/// The size every icon is prepared at: what an App Store and a Play listing
/// ask for, and a whole multiple of every size written from it.
pub(crate) const SIDE: u32 = 1024;

/// The keys, in `[application]`.
pub(crate) const ICON: &str = "icon";
pub(crate) const ICON_DARK: &str = "icon_dark";
pub(crate) const ICON_MONOCHROME: &str = "icon_monochrome";

/// An adaptive icon's layers are 108 dp across, and a launcher's mask keeps
/// the middle 66: the picture is inset to that, so no shape crops it.
const SAFE_ZONE: f32 = 66.0 / 108.0;

/// A Mac icon on Apple's grid: the 1024 canvas holds an 824 body, a rounded
/// square 100 in from each side, and transparency around it. macOS draws a
/// picture of any other shape shrunk onto a grey tile of its own.
const MAC_BODY: u32 = 824;
/// Samples a side of each pixel on the body's edge, so the edge is smooth.
const MAC_EDGE_SAMPLES: u32 = 4;
/// The ground under a Mac icon's dark form, the system's dark tile, and
/// under its tinted form, black, which the system tints over.
const MAC_DARK_GROUND: [u8; 4] = [30, 30, 30, 255];
const MAC_TINTED_GROUND: [u8; 4] = [0, 0, 0, 255];

/// Balaur's own app icon, the editor's: what a bundle shows for a project
/// that names none.
const MARK: &[u8] = include_bytes!("../../../editor/assets/balaur-app-icon.png");

/// The project's icon, and the forms beside it, each square at [`SIDE`].
#[derive(Clone)]
pub(crate) struct Icons {
    plain: RgbaImage,
    dark: Option<RgbaImage>,
    monochrome: Option<RgbaImage>,
    /// `[application] name`, which a desktop entry and a web manifest show.
    title: Option<String>,
    /// `[application] splash` as a phone's launch screen, which shows the
    /// icon's tap through to the game's first frame.
    launch: Option<Launch>,
}

impl Icons {
    /// The icons `[application]` names, or `None` for a project with none.
    ///
    /// # Errors
    /// A file that will not read, or a picture that is not square.
    pub(crate) fn load(project: &Path, manifest: &toml::Table) -> Result<Option<Self>> {
        let named = |key: &str| {
            manifest
                .get(keys::APPLICATION)
                .and_then(|a| a.get(key))
                .and_then(toml::Value::as_str)
                .filter(|path| !path.trim().is_empty())
                .map(str::to_string)
        };
        let Some(plain) = named(ICON) else {
            if named(crate::launch::SPLASH).is_some() {
                tracing::warn!(
                    "[application] splash is set and icon is not: an export writes the launch \
                     screen with the game's icon, so the phones show the system's plain one"
                );
            }
            return Ok(None);
        };
        let title = named(keys::NAME);
        let read = |key: &str, path: &str| {
            picture(project, path).with_context(|| format!("[application] {key} = \"{path}\""))
        };
        Ok(Some(Self {
            plain: read(ICON, &plain)?,
            dark: named(ICON_DARK).map(|p| read(ICON_DARK, &p)).transpose()?,
            monochrome: named(ICON_MONOCHROME)
                .map(|p| read(ICON_MONOCHROME, &p))
                .transpose()?,
            title,
            launch: Launch::load(project, manifest)?,
        }))
    }

    /// The launch screen `[application] splash` names, if it names one.
    pub(crate) const fn launch(&self) -> Option<&Launch> {
        self.launch.as_ref()
    }

    /// Balaur's mark alone, for a project whose `[application]` names no icon.
    ///
    /// # Errors
    /// Never for the mark this crate embeds; a decode error otherwise.
    pub(crate) fn mark() -> Result<Self> {
        let plain = image::load_from_memory(MARK)?.to_rgba8();
        Ok(Self {
            plain: if plain.width() == SIDE {
                plain
            } else {
                resized(&plain, SIDE)
            },
            dark: None,
            monochrome: None,
            title: None,
            launch: None,
        })
    }

    /// A set from pictures already in hand, for a test.
    #[cfg(test)]
    pub(crate) fn of(
        plain: RgbaImage,
        dark: Option<RgbaImage>,
        monochrome: Option<RgbaImage>,
    ) -> Self {
        Self {
            plain,
            dark,
            monochrome,
            title: None,
            launch: None,
        }
    }

    /// The game's name as a launcher shows it: `[application] name`, or the
    /// exporter's own when the project names none.
    fn title<'a>(&'a self, fallback: &'a str) -> &'a str {
        self.title.as_deref().unwrap_or(fallback)
    }

    /// The Linux pair beside the executable: the picture, and the desktop entry
    /// a packager installs with it into `share/applications`.
    pub(crate) fn write_linux(&self, executable: &Path, fallback: &str) -> Result<()> {
        let display = self.title(fallback);
        let stem = executable.file_name().map_or_else(
            || words::bundle::GAME.into(),
            |n| n.to_string_lossy().into_owned(),
        );
        let dir = executable.parent().unwrap_or_else(|| Path::new("."));
        write(&dir.join(format!("{stem}.png")), &png(&self.plain, 512))?;
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName={display}\nExec={stem}\nIcon={stem}\nTerminal=false\nCategories=Game;\n"
        );
        write(&dir.join(format!("{stem}.desktop")), entry.as_bytes())
    }

    /// A Windows executable with the icon in its resources, where Explorer and
    /// the taskbar read it. Written before the pack is fused and the file is
    /// signed, since both come after the image this rewrites.
    pub(crate) fn exe_with_icon(&self, runtime: &[u8]) -> Result<Vec<u8>> {
        Self::apply_icon(runtime, self.ico())
    }

    pub(crate) fn apply_icon(runtime: &[u8], ico: Vec<u8>) -> Result<Vec<u8>> {
        let mut image =
            editpe::Image::parse(runtime).context("reading the runtime as a PE image")?;
        let mut resources = image.resource_directory().cloned().unwrap_or_default();
        resources
            .set_main_icon(ico)
            .context("writing the icon into the runtime's resources")?;
        image
            .set_resource_directory(resources)
            .context("writing the runtime's resources back")?;
        let mut out = Vec::with_capacity(runtime.len() + 256 * 1024);
        image
            .write_writer(&mut out)
            .context("writing the runtime with its icon")?;
        Ok(out)
    }

    /// An `.ico` of the sizes Windows asks for, each a PNG.
    pub(crate) fn ico(&self) -> Vec<u8> {
        const SIZES: [u32; 6] = [256, 128, 48, 32, 24, 16];
        let pictures: Vec<Vec<u8>> = SIZES.iter().map(|s| png(&self.plain, *s)).collect();
        let mut out = Vec::new();
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
        let mut offset = 6 + 16 * SIZES.len() as u32;
        for (size, picture) in SIZES.iter().zip(&pictures) {
            // 256 is written as 0: the byte cannot hold it.
            let side = if *size >= 256 { 0 } else { *size as u8 };
            out.extend_from_slice(&[side, side, 0, 0]);
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&32u16.to_le_bytes());
            out.extend_from_slice(&(picture.len() as u32).to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            offset += picture.len() as u32;
        }
        for picture in &pictures {
            out.extend_from_slice(picture);
        }
        out
    }

    /// An `.icns` of the sizes a Mac draws, each a PNG under its OSType, the
    /// picture on Apple's grid ([`mac_tile`]).
    pub(crate) fn icns(&self) -> Vec<u8> {
        const ENTRIES: [(&[u8; 4], u32); 8] = [
            (b"ic11", 32),
            (b"ic12", 64),
            (b"ic07", 128),
            (b"ic13", 256),
            (b"ic08", 256),
            (b"ic14", 512),
            (b"ic09", 512),
            (b"ic10", 1024),
        ];
        let mut body = Vec::new();
        let tile = mac_tile(&self.plain, ground(&self.plain));
        for (kind, size) in ENTRIES {
            let picture = png(&tile, size);
            body.extend_from_slice(kind);
            body.extend_from_slice(&(picture.len() as u32 + 8).to_be_bytes());
            body.extend_from_slice(&picture);
        }
        let mut out = Vec::with_capacity(body.len() + 8);
        out.extend_from_slice(b"icns");
        out.extend_from_slice(&(body.len() as u32 + 8).to_be_bytes());
        out.extend_from_slice(&body);
        out
    }

    /// The files a web export writes beside its page: the favicons, and the
    /// manifest an installed page reads its icons and its name from.
    pub(crate) fn web_files(&self, fallback: &str) -> Vec<(String, Vec<u8>)> {
        let name = self.title(fallback);
        let mut out = vec![
            ("icon.png".to_string(), png(&self.plain, 512)),
            ("icon-192.png".to_string(), png(&self.plain, 192)),
            ("apple-touch-icon.png".to_string(), png(&self.plain, 180)),
        ];
        let mut icons = vec![
            r#"{ "src": "icon-192.png", "sizes": "192x192", "type": "image/png" }"#.to_string(),
            r#"{ "src": "icon.png", "sizes": "512x512", "type": "image/png" }"#.to_string(),
        ];
        if let Some(dark) = &self.dark {
            out.push(("icon-dark.png".to_string(), png(dark, 512)));
        }
        if let Some(monochrome) = &self.monochrome {
            out.push(("icon-monochrome.png".to_string(), png(monochrome, 512)));
            icons.push(
                r#"{ "src": "icon-monochrome.png", "sizes": "512x512", "type": "image/png", "purpose": "monochrome" }"#
                    .to_string(),
            );
        }
        let manifest = format!(
            "{{\n  \"name\": {},\n  \"display\": \"fullscreen\",\n  \"icons\": [\n    {}\n  ]\n}}\n",
            json_string(name),
            icons.join(",\n    ")
        );
        out.push((WEB_MANIFEST.to_string(), manifest.into_bytes()));
        out
    }

    /// The `<link>` lines naming [`Self::web_files`], for the page's head.
    pub(crate) fn web_links(&self) -> String {
        let mut out = format!(
            "<link rel=\"icon\" href=\"icon.png\">\n<link rel=\"apple-touch-icon\" href=\"apple-touch-icon.png\">\n<link rel=\"manifest\" href=\"{WEB_MANIFEST}\">\n"
        );
        if self.dark.is_some() {
            out.push_str(
                "<link rel=\"icon\" href=\"icon-dark.png\" media=\"(prefers-color-scheme: dark)\">\n",
            );
        }
        out
    }

    /// The icon inside a macOS `.app`: an `.icns` every macOS reads, and on a
    /// Mac with Xcode an asset catalog carrying the dark and tinted forms.
    /// Answers the `Info.plist` keys that name them.
    pub(crate) fn write_macos(&self, app: &Path, minimum: &str) -> Result<String> {
        let resources = app.join("Contents").join("Resources");
        write(&resources.join("AppIcon.icns"), &self.icns())?;
        let catalog = self
            .compile_catalog(&resources, app, Catalog::Mac, minimum)
            .unwrap_or_default();
        // actool writes its own AppIcon.icns and names it; a key twice is a
        // plist codesign may reject.
        let mut keys = String::new();
        if !catalog.contains("CFBundleIconFile") {
            plist_string(&mut keys, "CFBundleIconFile", "AppIcon");
        }
        keys.push_str(&catalog);
        Ok(keys)
    }

    /// The icon inside an iOS `.app`. Where an actool runs ([`actool`]) it is
    /// an asset catalog with the dark and tinted forms, which is what the App
    /// Store takes; else it is the loose files a device install reads.
    /// Answers the `Info.plist` keys that name them.
    pub(crate) fn write_ios(&self, app: &Path, minimum: &str, simulator: bool) -> Result<String> {
        let platform = if simulator {
            Catalog::IosSimulator
        } else {
            Catalog::Ios
        };
        if let Some(mut catalog) = self.compile_catalog(app, app, platform, minimum) {
            if self.launch.is_some() {
                catalog.push_str(&Launch::plist_keys());
            }
            return Ok(catalog);
        }
        if self.launch.is_some() {
            tracing::warn!(
                "[application] splash: no launch screen, which iOS reads only from an asset \
                 catalog, and no actool ran to compile one"
            );
        }
        for (file, size) in [
            ("AppIcon60x60@2x.png", 120),
            ("AppIcon60x60@3x.png", 180),
            ("AppIcon76x76@2x~ipad.png", 152),
            ("AppIcon83.5x83.5@2x~ipad.png", 167),
        ] {
            write(&app.join(file), &png(&self.plain, size))?;
        }
        tracing::info!(
            "iOS icon written as loose files, which a device install shows; the App Store takes one \
             only from an asset catalog, which an actool compiles: Xcode's on a Mac, elsewhere one \
             taking its arguments on PATH (accord) or named by {ACTOOL_VAR}"
        );
        Ok(concat!(
            "  <key>CFBundleIcons</key><dict><key>CFBundlePrimaryIcon</key><dict>",
            "<key>CFBundleIconFiles</key><array><string>AppIcon60x60</string></array></dict></dict>\n",
            "  <key>CFBundleIcons~ipad</key><dict><key>CFBundlePrimaryIcon</key><dict>",
            "<key>CFBundleIconFiles</key><array><string>AppIcon60x60</string>",
            "<string>AppIcon76x76</string><string>AppIcon83.5x83.5</string></array></dict></dict>\n",
        )
        .to_string())
    }

    /// Compile an `AppIcon` asset catalog into `into` with an `actool`
    /// ([`actool`]), and answer the plist keys it asks for. `None` where there
    /// is none, or it refused the catalog: the loose files stand in. The
    /// catalog is staged beside `bundle`, outside what codesign seals.
    fn compile_catalog(
        &self,
        into: &Path,
        bundle: &Path,
        catalog: Catalog,
        minimum: &str,
    ) -> Option<String> {
        let mut command = actool()?;
        let work = tempdir_in(bundle)?;
        let written = self.write_catalog(&work, catalog);
        let answer = written.and_then(|assets| {
            let partial = work.join("partial.plist");
            command
                .arg(&assets)
                .arg("--compile")
                .arg(into)
                .args(["--platform", catalog.platform()])
                .args(["--minimum-deployment-target", minimum])
                .args(["--app-icon", "AppIcon"])
                .arg("--output-partial-info-plist")
                .arg(&partial)
                .args(["--output-format", "human-readable-text"]);
            for device in catalog.devices() {
                command.args(["--target-device", device]);
            }
            let ran = command.output().context("running actool")?;
            if !ran.status.success() {
                bail!("actool: {}", String::from_utf8_lossy(&ran.stdout).trim());
            }
            let text =
                std::fs::read_to_string(&partial).context("reading actool's partial plist")?;
            Ok(plist_body(&text))
        });
        let _ = std::fs::remove_dir_all(&work);
        match answer {
            Ok(keys) => Some(keys),
            Err(why) => {
                tracing::info!("no asset catalog, so no dark or tinted icon: {why:#}");
                None
            }
        }
    }

    /// `Assets.xcassets/AppIcon.appiconset`, with the dark and tinted
    /// appearances the set carries. A Mac's are on Apple's grid
    /// ([`mac_tile`]): the dark form on the system's dark ground, the tinted
    /// on black.
    fn write_catalog(&self, work: &Path, catalog: Catalog) -> Result<PathBuf> {
        let assets = work.join("Assets.xcassets");
        let set = assets.join("AppIcon.appiconset");
        std::fs::create_dir_all(&set)?;
        write(
            &assets.join("Contents.json"),
            br#"{ "info" : { "author" : "balaur", "version" : 1 } }"#,
        )?;
        // Each form, with the ground its Mac tile is laid on.
        let forms: Vec<(&str, &RgbaImage, &str, [u8; 4])> = [
            Some(("", &self.plain, "", ground(&self.plain))),
            self.dark
                .as_ref()
                .map(|d| ("-dark", d, "dark", MAC_DARK_GROUND)),
            self.monochrome
                .as_ref()
                .map(|m| ("-tinted", m, "tinted", MAC_TINTED_GROUND)),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let (Some(launch), Catalog::Ios | Catalog::IosSimulator) = (&self.launch, catalog) {
            launch.write_catalog(&assets)?;
        }
        let mut images = Vec::new();
        for (suffix, picture, appearance, under) in forms {
            let look = if appearance.is_empty() {
                String::new()
            } else {
                format!(
                    r#""appearances" : [ {{ "appearance" : "luminosity", "value" : "{appearance}" }} ], "#
                )
            };
            match catalog {
                Catalog::Ios | Catalog::IosSimulator => {
                    let file = format!("icon{suffix}.png");
                    write(&set.join(&file), &png(picture, SIDE))?;
                    images.push(format!(
                        r#"{{ {look}"filename" : "{file}", "idiom" : "universal", "platform" : "ios", "size" : "1024x1024" }}"#
                    ));
                }
                Catalog::Mac => {
                    let tile = mac_tile(picture, under);
                    for (points, scale) in [
                        (16, 1),
                        (16, 2),
                        (32, 1),
                        (32, 2),
                        (128, 1),
                        (128, 2),
                        (256, 1),
                        (256, 2),
                        (512, 1),
                        (512, 2),
                    ] {
                        let file = format!("icon{suffix}-{points}@{scale}x.png");
                        write(&set.join(&file), &png(&tile, points * scale))?;
                        images.push(format!(
                            r#"{{ {look}"filename" : "{file}", "idiom" : "mac", "scale" : "{scale}x", "size" : "{points}x{points}" }}"#
                        ));
                    }
                }
            }
        }
        let contents = format!(
            "{{\n  \"images\" : [\n    {}\n  ],\n  \"info\" : {{ \"author\" : \"balaur\", \"version\" : 1 }}\n}}\n",
            images.join(",\n    ")
        );
        write(&set.join("Contents.json"), contents.as_bytes())?;
        Ok(assets)
    }

    /// The resources an Android layout gains: the icon at each density, and
    /// the adaptive icon over it that Android 8 and on draws, with the
    /// monochrome layer Android 13 tints when a project names one. The
    /// adaptive background is the picture's corner when that is opaque, so a
    /// square icon's own ground fills the mask, and white otherwise.
    pub(crate) fn write_android(&self, layout: &Path) -> Result<()> {
        let res = layout.join(crate::vocabulary::words::android::RES);
        for (density, legacy) in DENSITIES {
            let dir = res.join(format!("mipmap-{density}"));
            write(&dir.join("icon.png"), &png(&self.plain, legacy))?;
            let layer = legacy * 9 / 4;
            write(
                &dir.join("icon_foreground.png"),
                &inset_png(&self.plain, layer),
            )?;
            if let Some(monochrome) = &self.monochrome {
                write(
                    &dir.join("icon_monochrome.png"),
                    &inset_png(monochrome, layer),
                )?;
            }
        }
        let [r, g, b, _] = ground(&self.plain);
        let ground = format!("#{r:02x}{g:02x}{b:02x}");
        let colors = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n    <color name=\"icon_background\">{ground}</color>\n</resources>\n"
        );
        write(
            &res.join(crate::vocabulary::words::android::VALUES)
                .join("icon_background.xml"),
            colors.as_bytes(),
        )?;
        let mut xml = String::from(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<adaptive-icon xmlns:android=\"http://schemas.android.com/apk/res/android\">\n    <background android:drawable=\"@color/icon_background\"/>\n    <foreground android:drawable=\"@mipmap/icon_foreground\"/>\n",
        );
        if self.monochrome.is_some() {
            xml.push_str("    <monochrome android:drawable=\"@mipmap/icon_monochrome\"/>\n");
        }
        xml.push_str("</adaptive-icon>\n");
        write(
            &res.join("mipmap-anydpi-v26").join("icon.xml"),
            xml.as_bytes(),
        )
    }
}

/// Android's screen densities, each with a legacy launcher icon's side there.
const DENSITIES: [(&str, u32); 5] = [
    ("mdpi", 48),
    ("hdpi", 72),
    ("xhdpi", 96),
    ("xxhdpi", 144),
    ("xxxhdpi", 192),
];

/// The resource an Android manifest names its icon by.
pub(crate) const ANDROID_ICON: &str = "@mipmap/icon";

/// `[android] notification_icon`, the status bar's small icon: the picture's
/// alpha in white at each density Android draws a 24 dp icon at. Android
/// reads nothing else of a small icon, so the white is what a player sees.
///
/// # Errors
/// A file that will not read, a picture that is not square, or one with no
/// transparent pixel or no visible one, which would draw a square or nothing.
pub(crate) fn write_notification_icon(project: &Path, path: &str, layout: &Path) -> Result<()> {
    let named = || format!("[android] notification_icon = \"{path}\"");
    let picture = picture(project, path).with_context(named)?;
    let alpha = |pixel: &image::Rgba<u8>| pixel.0[3];
    if picture.pixels().all(|p| alpha(p) == u8::MAX) {
        bail!(
            "{}: the picture has no transparency, and Android draws a small icon from its \
             alpha alone, so it would show a white square",
            named()
        );
    }
    if picture.pixels().all(|p| alpha(p) == 0) {
        bail!("{}: the picture is wholly transparent", named());
    }
    let silhouette = RgbaImage::from_fn(picture.width(), picture.height(), |x, y| {
        image::Rgba([u8::MAX, u8::MAX, u8::MAX, alpha(picture.get_pixel(x, y))])
    });
    let res = layout.join(words::android::RES);
    for (density, legacy) in DENSITIES {
        // A status-bar icon is 24 dp, half a launcher icon's 48.
        write(
            &res.join(format!("drawable-{density}"))
                .join(format!("{}.png", crate::android::NOTIFICATION_DRAWABLE)),
            &png(&silhouette, legacy / 2),
        )?;
    }
    Ok(())
}

/// The web app manifest a web export writes beside its page.
const WEB_MANIFEST: &str = "manifest.webmanifest";

/// Where a page's icon links go when its shell names no `{{icons}}`.
const HEAD_END: &str = "</head>";

/// A web shell with its placeholders filled: `{{title}}`, `{{pack}}`, and
/// `{{icons}}`, which a project's own page may leave out, in which case the
/// links go before its `</head>`.
pub(crate) fn web_page(shell: &str, title: &str, pack: &str, icons: Option<&Icons>) -> String {
    let links = icons.map(Icons::web_links).unwrap_or_default();
    let page = shell.replace("{{title}}", title).replace("{{pack}}", pack);
    if page.contains("{{icons}}") {
        return page.replace("{{icons}}", links.trim_end());
    }
    match page.find(HEAD_END) {
        Some(at) if !links.is_empty() => format!("{}{links}{}", &page[..at], &page[at..]),
        _ => page,
    }
}

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[derive(Clone, Copy)]
enum Catalog {
    Ios,
    /// The same catalog compiled for the simulator, whose home screen draws
    /// no icon from a device's `Assets.car`.
    IosSimulator,
    Mac,
}

impl Catalog {
    const fn platform(self) -> &'static str {
        match self {
            Self::Ios => "iphoneos",
            Self::IosSimulator => "iphonesimulator",
            Self::Mac => "macosx",
        }
    }

    const fn devices(self) -> &'static [&'static str] {
        match self {
            Self::Ios | Self::IosSimulator => &["iphone", "ipad"],
            Self::Mac => &["mac"],
        }
    }
}

/// What names an asset catalog compiler to use in place of the one found.
pub(crate) const ACTOOL_VAR: &str = "BALAUR_ACTOOL";
/// The programs on `PATH` taken for one off a Mac, each taking `actool`'s
/// arguments: Apple's, and accord (github.com/MiloLug/dine-accord), which
/// writes the same `Assets.car` on Linux.
const ACTOOLS: [&str; 2] = [ACTOOL, "accord"];
const ACTOOL: &str = "actool";

/// The asset catalog compiler: the one `BALAUR_ACTOOL` names, else Xcode's
/// on a Mac (`xcrun actool`), else the first of [`ACTOOLS`] on `PATH`; `None`
/// where there is none.
fn actool() -> Option<Command> {
    if let Some(named) = std::env::var_os(ACTOOL_VAR).filter(|named| !named.is_empty()) {
        return Some(Command::new(named));
    }
    if cfg!(target_os = "macos") {
        let mut command = Command::new(words::native::XCRUN);
        command.arg(ACTOOL);
        return Some(command);
    }
    ACTOOLS
        .iter()
        .find_map(|name| which::which(name).ok())
        .map(Command::new)
}

/// A picture from the project, square, at [`SIDE`]. An SVG is drawn at that
/// size rather than scaled from a smaller one.
fn picture(project: &Path, path: &str) -> Result<RgbaImage> {
    let bytes = balaur::files::default_backend()
        .read(&project.join(path))
        .with_context(|| format!("reading {path}"))?;
    let (width, height) = balaur::pixels::size(&bytes, &toml::Table::new())?;
    if width != height {
        bail!("an icon is square, and {path} is {width} by {height}");
    }
    let image = if balaur::pixels::is_svg(&bytes) {
        balaur::pixels::rasterize_svg(&bytes, SIDE as f32 / width.max(1) as f32)?
    } else {
        image::load_from_memory(&bytes)?.to_rgba8()
    };
    Ok(if image.width() == SIDE {
        image
    } else {
        resized(&image, SIDE)
    })
}

fn png(picture: &RgbaImage, size: u32) -> Vec<u8> {
    let scaled;
    let at = if picture.width() == size {
        picture
    } else {
        scaled = resized(picture, size);
        &scaled
    };
    encode(at)
}

/// What fills a tile under the picture: its corner when that is opaque, so
/// a square icon's own ground fills the shape, and white otherwise.
fn ground(picture: &RgbaImage) -> [u8; 4] {
    let corner = picture.get_pixel(0, 0).0;
    if corner[3] == u8::MAX {
        corner
    } else {
        [u8::MAX; 4]
    }
}

/// The picture as a Mac icon on Apple's grid: scaled to the [`MAC_BODY`]
/// rounded square, laid on `ground` there, centred on a transparent canvas
/// [`SIDE`] across.
fn mac_tile(picture: &RgbaImage, ground: [u8; 4]) -> RgbaImage {
    let body = resized(picture, MAC_BODY);
    let margin = (SIDE - MAC_BODY) / 2;
    let half = MAC_BODY as f32 / 2.0;
    let step = 1.0 / MAC_EDGE_SAMPLES as f32;
    let inside = |x: f32, y: f32| {
        let (u, v) = (((x - half) / half).abs(), ((y - half) / half).abs());
        fifth(u) + fifth(v) <= 1.0
    };
    let mut tile = RgbaImage::new(SIDE, SIDE);
    for (x, y, pixel) in body.enumerate_pixels() {
        let mut covered = 0;
        for sy in 0..MAC_EDGE_SAMPLES {
            for sx in 0..MAC_EDGE_SAMPLES {
                let at_x = x as f32 + (sx as f32 + 0.5) * step;
                let at_y = y as f32 + (sy as f32 + 0.5) * step;
                covered += u32::from(inside(at_x, at_y));
            }
        }
        if covered == 0 {
            continue;
        }
        let [r, g, b, a] = pixel.0;
        let over = f32::from(a) / 255.0;
        let mix = |top: u8, under: u8| {
            (f32::from(top) * over + f32::from(under) * (1.0 - over)).round() as u8
        };
        let coverage = covered as f32 / (MAC_EDGE_SAMPLES * MAC_EDGE_SAMPLES) as f32;
        tile.put_pixel(
            x + margin,
            y + margin,
            image::Rgba([
                mix(r, ground[0]),
                mix(g, ground[1]),
                mix(b, ground[2]),
                (f32::from(ground[3]) * coverage).round() as u8,
            ]),
        );
    }
    tile
}

/// `v` to the fifth: the power of the superellipse that draws a Mac body's
/// continuous corners, multiplied out so it is the same on every system.
fn fifth(v: f32) -> f32 {
    let square = v * v;
    square * square * v
}

/// The picture inset to an adaptive layer's safe zone, on transparency.
fn inset_png(picture: &RgbaImage, size: u32) -> Vec<u8> {
    let inner = (size as f32 * SAFE_ZONE).round() as u32;
    let scaled = resized(picture, inner);
    let mut canvas = RgbaImage::new(size, size);
    let at = i64::from((size - inner) / 2);
    image::imageops::overlay(&mut canvas, &scaled, at, at);
    encode(&canvas)
}

/// `picture` at `side` by `side`, through `DynamicImage`, whose methods the
/// image crate compiles itself at its own optimisation: the generic
/// `imageops::resize` instantiated here ran at opt 0 in a dev build, seconds a
/// size, and the same filter gives the same pixels either way.
fn resized(picture: &RgbaImage, side: u32) -> RgbaImage {
    image::DynamicImage::ImageRgba8(picture.clone())
        .resize_exact(side, side, FilterType::Lanczos3)
        .into_rgba8()
}

pub(crate) fn encode(picture: &RgbaImage) -> Vec<u8> {
    let mut out = Vec::new();
    // Writing to a Vec fails only if the image and its size disagree, which
    // they cannot: both come from the same buffer.
    let _ = image::codecs::png::PngEncoder::new(&mut out).write_image(
        picture,
        picture.width(),
        picture.height(),
        image::ExtendedColorType::Rgba8,
    );
    out
}

pub(crate) fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    balaur::whole::write_cached(path, bytes).with_context(|| format!("writing {}", path.display()))
}

fn plist_string(keys: &mut String, key: &str, value: &str) {
    let _ = writeln!(keys, "  <key>{key}</key><string>{value}</string>");
}

/// What sits inside a plist's top-level `<dict>`: `actool` writes a whole
/// document, and the keys join the one the exporter writes.
fn plist_body(text: &str) -> String {
    let start = text.find("<dict>").map_or(0, |at| at + "<dict>".len());
    let end = text.rfind("</dict>").unwrap_or(text.len());
    text.get(start..end).unwrap_or_default().to_string()
}

/// A scratch directory beside the bundle, so `actool` writes on the same disk.
fn tempdir_in(beside: &Path) -> Option<PathBuf> {
    let dir = beside.with_extension("icon-staging");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(rgba: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(SIDE, SIDE, image::Rgba(rgba))
    }

    fn icons() -> Icons {
        Icons::of(
            square([200, 40, 40, 255]),
            Some(square([20, 20, 60, 255])),
            Some(square([255, 255, 255, 255])),
        )
    }

    #[test]
    fn a_project_with_no_icon_gets_balaurs_mark_at_full_size() {
        let mark = crate::icon_or_mark(None, "ios").unwrap();
        assert_eq!(mark.plain.dimensions(), (SIDE, SIDE));
        let own = icons();
        let kept = crate::icon_or_mark(Some(&own), "ios").unwrap();
        assert!(matches!(kept, std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn an_ico_lists_six_sizes_each_a_png_of_its_size() {
        let ico = icons().ico();
        assert_eq!(&ico[..4], &[0, 0, 1, 0]);
        let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
        assert_eq!(count, 6);
        for i in 0..count {
            let entry = &ico[6 + i * 16..6 + i * 16 + 16];
            let side = if entry[0] == 0 {
                256
            } else {
                u32::from(entry[0])
            };
            let len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let at = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
            let picture = image::load_from_memory(&ico[at..at + len]).unwrap();
            assert_eq!((picture.width(), picture.height()), (side, side));
        }
    }

    // An `.icns` is its length, then one PNG per OSType, each as long as it says.
    #[test]
    fn an_icns_carries_every_size_a_mac_draws() {
        let icns = icons().icns();
        assert_eq!(&icns[..4], b"icns");
        assert_eq!(
            u32::from_be_bytes(icns[4..8].try_into().unwrap()) as usize,
            icns.len()
        );
        let mut at = 8;
        let mut kinds = Vec::new();
        while at < icns.len() {
            let len = u32::from_be_bytes(icns[at + 4..at + 8].try_into().unwrap()) as usize;
            let picture = image::load_from_memory(&icns[at + 8..at + len]).unwrap();
            kinds.push((
                String::from_utf8_lossy(&icns[at..at + 4]).into_owned(),
                picture.width(),
            ));
            at += len;
        }
        assert!(kinds.contains(&("ic10".into(), 1024)));
        assert!(kinds.contains(&("ic11".into(), 32)));
        assert_eq!(kinds.len(), 8);
    }

    // A Mac icon is Apple's 824 rounded square on a 1024 canvas: the margin
    // and the body's corner are empty, the body's middle and the middle of
    // each side are the picture.
    #[test]
    fn a_mac_icon_is_the_picture_on_apples_grid() {
        let tile = mac_tile(&square([200, 40, 40, 255]), [9, 9, 9, 255]);
        assert_eq!(tile.dimensions(), (SIDE, SIDE));
        assert_eq!(tile.get_pixel(50, 512).0[3], 0, "the margin");
        assert_eq!(tile.get_pixel(102, 102).0[3], 0, "the body's corner");
        assert_eq!(tile.get_pixel(512, 512).0, [200, 40, 40, 255]);
        assert_eq!(tile.get_pixel(101, 512).0, [200, 40, 40, 255]);
        assert_eq!(tile.get_pixel(512, 922).0, [200, 40, 40, 255]);
    }

    // A form with no ground of its own, as a dark one is, is laid on the
    // ground given, so macOS still sees the rounded square.
    #[test]
    fn a_transparent_form_is_laid_on_the_ground_given() {
        let tile = mac_tile(&square([0, 0, 0, 0]), MAC_DARK_GROUND);
        assert_eq!(tile.get_pixel(512, 512).0, MAC_DARK_GROUND);
        assert_eq!(ground(&square([0, 0, 0, 0])), [u8::MAX; 4]);
        assert_eq!(ground(&square([200, 40, 40, 255])), [200, 40, 40, 255]);
    }

    #[test]
    fn a_web_export_links_a_dark_favicon_only_when_there_is_one() {
        let both = icons();
        assert!(both.web_links().contains("prefers-color-scheme: dark"));
        assert!(
            both.web_files("Tide")
                .iter()
                .any(|(name, _)| name == "icon-dark.png")
        );
        let plain = Icons::of(square([0, 0, 0, 255]), None, None);
        assert!(!plain.web_links().contains("dark"));
        let names: Vec<String> = plain
            .web_files("Tide")
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(
            names,
            [
                "icon.png",
                "icon-192.png",
                "apple-touch-icon.png",
                "manifest.webmanifest"
            ]
        );
    }

    // The manifest is what an installed page reads its name and icons from,
    // and the monochrome form is listed under its own purpose.
    #[test]
    fn the_web_manifest_names_the_game_and_its_monochrome_icon() {
        let files = icons().web_files("Say \"hi\"");
        let (_, manifest) = files.iter().find(|(n, _)| n == WEB_MANIFEST).unwrap();
        let text = std::str::from_utf8(manifest).unwrap();
        assert!(text.contains(r#""name": "Say \"hi\"""#), "{text}");
        assert!(text.contains(r#""purpose": "monochrome""#), "{text}");
    }

    #[test]
    fn a_page_without_an_icons_placeholder_gets_the_links_before_its_head_closes() {
        let own = "<html><head><title>{{title}}</title></head><body>{{pack}}</body></html>";
        let page = web_page(own, "Tide", "game.bpak", Some(&icons()));
        let links = page.find("rel=\"icon\"").unwrap();
        assert!(links < page.find("</head>").unwrap(), "{page}");
        assert!(page.contains("<title>Tide</title>") && page.contains("game.bpak"));
        let bare = web_page(own, "Tide", "game.bpak", None);
        assert!(!bare.contains("rel=\"icon\""));
    }

    #[test]
    fn an_opaque_icon_fills_the_adaptive_background_with_its_own_corner() {
        let dir = tempfile::tempdir().unwrap();
        icons().write_android(dir.path()).unwrap();
        let colors =
            std::fs::read_to_string(dir.path().join("res/values/icon_background.xml")).unwrap();
        assert!(colors.contains("#c82828"), "{colors}");
    }

    // The adaptive layers are 108 dp and the picture sits inside the 66 in
    // their middle: a corner of the layer is empty, its centre is not.
    #[test]
    fn an_android_layout_gets_every_density_and_an_adaptive_icon() {
        let dir = tempfile::tempdir().unwrap();
        icons().write_android(dir.path()).unwrap();
        let res = dir.path().join("res");
        let legacy = image::open(res.join("mipmap-xxxhdpi/icon.png")).unwrap();
        assert_eq!(legacy.width(), 192);
        let layer = image::open(res.join("mipmap-xxxhdpi/icon_foreground.png"))
            .unwrap()
            .to_rgba8();
        assert_eq!(layer.width(), 432);
        assert_eq!(
            layer.get_pixel(0, 0).0[3],
            0,
            "the corner is outside the safe zone"
        );
        assert_eq!(layer.get_pixel(216, 216).0[3], 255);
        let xml = std::fs::read_to_string(res.join("mipmap-anydpi-v26/icon.xml")).unwrap();
        assert!(xml.contains("@mipmap/icon_foreground") && xml.contains("<monochrome"));
    }

    #[test]
    fn a_linux_export_writes_the_picture_and_a_desktop_entry_beside_the_game() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("pirates");
        icons().write_linux(&game, "Polyglot Pirates").unwrap();
        let entry = std::fs::read_to_string(dir.path().join("pirates.desktop")).unwrap();
        assert!(entry.contains("Name=Polyglot Pirates") && entry.contains("Icon=pirates"));
        assert_eq!(
            image::open(dir.path().join("pirates.png")).unwrap().width(),
            512
        );
    }

    // A compiler `BALAUR_ACTOOL` names is the one run, with actool's
    // arguments, and its partial plist is the bundle's keys.
    #[cfg(unix)]
    #[test]
    fn an_ios_bundle_takes_its_icon_from_the_actool_named() {
        use std::os::unix::fs::PermissionsExt;
        let tools = tempfile::tempdir().unwrap();
        let tool = tools.path().join("actool");
        std::fs::write(
            &tool,
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do case $1 in --compile) out=$2;; --output-partial-info-plist) plist=$2;; esac; shift; done\n\
             touch \"$out/Assets.car\"\n\
             printf '<plist><dict><key>CFBundleIcons</key><dict><key>CFBundleIconName</key><string>AppIcon</string></dict></dict></plist>' > \"$plist\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        // SAFETY: nextest runs each test in a process of its own.
        unsafe { std::env::set_var(ACTOOL_VAR, &tool) };
        let dir = tempfile::tempdir().unwrap();
        let keys = icons().write_ios(dir.path(), "15.0", false).unwrap();
        unsafe { std::env::remove_var(ACTOOL_VAR) };
        assert!(keys.contains("CFBundleIconName"), "{keys}");
        assert!(dir.path().join("Assets.car").exists());
    }

    // Where no actool runs, an iOS bundle gets the loose files and the plist
    // keys that name them.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn an_ios_bundle_off_a_mac_gets_loose_icons_and_their_keys() {
        let dir = tempfile::tempdir().unwrap();
        let keys = icons().write_ios(dir.path(), "15.0", false).unwrap();
        assert!(keys.contains("CFBundleIconFiles") && keys.contains("AppIcon60x60"));
        assert_eq!(
            image::open(dir.path().join("AppIcon60x60@3x.png"))
                .unwrap()
                .width(),
            180
        );
    }

    #[test]
    fn a_catalog_carries_the_dark_and_tinted_appearances() {
        let dir = tempfile::tempdir().unwrap();
        let assets = icons().write_catalog(dir.path(), Catalog::Ios).unwrap();
        let contents =
            std::fs::read_to_string(assets.join("AppIcon.appiconset/Contents.json")).unwrap();
        assert!(
            contents.contains(r#""value" : "dark""#) && contents.contains(r#""value" : "tinted""#)
        );
        assert!(assets.join("AppIcon.appiconset/icon-dark.png").exists());
    }

    /// The smallest PE32+ a loader takes: headers and one `.text` section
    /// holding a `ret`, and no resources, as a Rust runtime is linked.
    fn bare_exe() -> Vec<u8> {
        let mut pe = vec![0u8; 0x400];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3c..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        let mut at = 0x40;
        let mut put = |bytes: &[u8]| {
            pe[at..at + bytes.len()].copy_from_slice(bytes);
            at += bytes.len();
        };
        put(b"PE\0\0");
        // COFF: x86-64, one section, a PE32+ optional header, an executable image.
        put(&0x8664u16.to_le_bytes());
        put(&1u16.to_le_bytes());
        put(&[0; 12]);
        put(&240u16.to_le_bytes());
        put(&0x22u16.to_le_bytes());
        put(&0x20bu16.to_le_bytes());
        put(&[0; 2]);
        for field in [0x200u32, 0, 0, 0x1000, 0x1000] {
            put(&field.to_le_bytes());
        }
        put(&0x1_4000_0000u64.to_le_bytes());
        put(&0x1000u32.to_le_bytes());
        put(&0x200u32.to_le_bytes());
        for field in [6u16, 0, 0, 0, 6, 0] {
            put(&field.to_le_bytes());
        }
        for field in [0u32, 0x2000, 0x200, 0] {
            put(&field.to_le_bytes());
        }
        put(&3u16.to_le_bytes());
        put(&0x8160u16.to_le_bytes());
        for field in [0x10_0000u64, 0x1000, 0x10_0000, 0x1000] {
            put(&field.to_le_bytes());
        }
        put(&0u32.to_le_bytes());
        put(&16u32.to_le_bytes());
        put(&[0; 128]);
        put(b".text\0\0\0");
        for field in [0x10u32, 0x1000, 0x200, 0x200, 0, 0] {
            put(&field.to_le_bytes());
        }
        put(&[0; 4]);
        put(&0x6000_0020u32.to_le_bytes());
        pe[0x200] = 0xc3;
        pe
    }

    #[test]
    fn a_windows_runtime_gains_the_icon_in_its_resources() {
        let exe = icons().exe_with_icon(&bare_exe()).unwrap();
        let image = editpe::Image::parse(exe.as_slice()).unwrap();
        let first = image
            .resource_directory()
            .and_then(|r| r.get_main_icon().ok().flatten())
            .expect("an icon group in the resources");
        assert_eq!(image::load_from_memory(first).unwrap().width(), 256);
    }

    #[test]
    fn a_picture_that_is_not_square_is_refused_with_its_size() {
        let dir = tempfile::tempdir().unwrap();
        RgbaImage::new(300, 200)
            .save(dir.path().join("wide.png"))
            .unwrap();
        let manifest: toml::Table = toml::from_str("[application]\nicon = \"wide.png\"").unwrap();
        let why = Icons::load(dir.path(), &manifest).err().unwrap();
        assert!(format!("{why:#}").contains("300 by 200"), "{why:#}");
    }
}
