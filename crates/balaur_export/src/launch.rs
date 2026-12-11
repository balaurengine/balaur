//! Launch screens: `[application] splash` written as each phone's own, the
//! screen the system shows from the tap on the icon until the game draws.
//! The picture sits centred on the theme's `bg_app`, at `splash_size`, as the
//! engine's splash draws it on the first frames, so one gives way to the
//! other with nothing seen between.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use image::RgbaImage;
use image::imageops::FilterType;

use crate::icon::{encode, write};
use crate::vocabulary::keys;
use crate::vocabulary::words::android::{RES, VALUES};

/// The keys, in `[application]` and `[ui]`.
pub(crate) const SPLASH: &str = "splash";
const SPLASH_SIZE: &str = "splash_size";
const UI: &str = "ui";
const THEME: &str = "theme";
const THEME_DARK: &str = "theme_dark";
const BG_APP: &str = "bg_app";

/// The names an asset catalog and an `Info.plist` know the screen by.
const IOS_GROUND: &str = "LaunchGround";
const IOS_PICTURE: &str = "LaunchPicture";

/// What Android names the screen's resources by.
const ANDROID_STYLE: &str = "balaur_launch";
/// The style the game wears once it runs; `Game.java` names it too.
const ANDROID_GAME_STYLE: &str = "balaur_game";
const ANDROID_GROUND: &str = "balaur_launch_ground";
const ANDROID_BACKGROUND: &str = "balaur_launch";
const ANDROID_PICTURE: &str = "balaur_launch_picture";
const ANDROID_ICON: &str = "balaur_launch_icon";

/// The template's game activity, as its manifest names it.
const GAME_ACTIVITY: &str = "android:name=\"org.balaur.platform.Game\"";

/// Android 12's splash draws its icon 288 dp across and shows the circle 192
/// dp across in its middle: a picture wider than that circle is cut.
const ANDROID_ICON_DP: f32 = 288.0;
const ANDROID_CIRCLE_DP: f32 = 192.0;

/// Android's screen densities, each with its pixels to a dp.
const DENSITIES: [(&str, f32); 5] = [
    ("mdpi", 1.0),
    ("hdpi", 1.5),
    ("xhdpi", 2.0),
    ("xxhdpi", 3.0),
    ("xxxhdpi", 4.0),
];

/// The picture and its grounds, as every launch screen draws them.
#[derive(Clone)]
pub(crate) struct Launch {
    picture: RgbaImage,
    /// The picture's longer side, in points (dp on Android).
    across: f32,
    /// `bg_app` of `[ui] theme`, and of `theme_dark` on a dark system.
    light: [u8; 3],
    dark: [u8; 3],
}

impl Launch {
    /// The launch screen `[application] splash` names, or `None` for a
    /// project with none.
    ///
    /// # Errors
    /// A picture that will not read, or a theme that will not.
    pub(crate) fn load(project: &Path, manifest: &toml::Table) -> Result<Option<Self>> {
        let application = manifest.get(keys::APPLICATION);
        let Some(path) = application
            .and_then(|a| a.get(SPLASH))
            .and_then(toml::Value::as_str)
            .filter(|path| !path.trim().is_empty())
        else {
            return Ok(None);
        };
        let named = || format!("[application] splash = \"{path}\"");
        let bytes = balaur::files::default_backend()
            .read(&project.join(path))
            .with_context(named)?;
        let picture = image::load_from_memory(&bytes)
            .with_context(named)?
            .to_rgba8();
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a picture's size in points, which an f32 holds"
        )]
        let stated = application
            .and_then(|a| a.get(SPLASH_SIZE))
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
            .unwrap_or_default() as f32;
        #[allow(
            clippy::cast_precision_loss,
            reason = "a picture's pixels, far under f32's whole numbers"
        )]
        let across = if stated > 0.0 {
            stated
        } else {
            picture.width().max(picture.height()) as f32
        };
        let theme = |key: &str| {
            manifest
                .get(UI)
                .and_then(|ui| ui.get(key))
                .and_then(toml::Value::as_str)
                .filter(|path| !path.trim().is_empty())
        };
        let light = ground(project, theme(THEME))?;
        let dark = match theme(THEME_DARK) {
            Some(path) => ground(project, Some(path))?,
            None => light,
        };
        Ok(Some(Self {
            picture,
            across,
            light,
            dark,
        }))
    }

    /// The picture's pixels with its longer side `side` across.
    fn sized(&self, side: f32) -> RgbaImage {
        let (width, height) = (self.picture.width(), self.picture.height());
        let longer = width.max(height).max(1);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "a launch picture's pixels, a few thousand at most"
        )]
        let scaled = |n: u32| ((n as f32 * side / longer as f32).round() as u32).max(1);
        image::DynamicImage::ImageRgba8(self.picture.clone())
            .resize_exact(scaled(width), scaled(height), FilterType::Lanczos3)
            .into_rgba8()
    }

    /// The sets an iOS asset catalog gains: the picture at each scale and
    /// the ground in both appearances.
    pub(crate) fn write_catalog(&self, assets: &Path) -> Result<()> {
        let set = assets.join(format!("{IOS_PICTURE}.imageset"));
        let mut images = Vec::new();
        for scale in [1_u8, 2, 3] {
            let file = format!("launch@{scale}x.png");
            write(
                &set.join(&file),
                &encode(&self.sized(self.across * f32::from(scale))),
            )?;
            images.push(format!(
                r#"{{ "filename" : "{file}", "idiom" : "universal", "scale" : "{scale}x" }}"#
            ));
        }
        write(
            &set.join("Contents.json"),
            catalog_contents("images", &images).as_bytes(),
        )?;
        let color = |rgb: [u8; 3]| {
            format!(
                r#""color" : {{ "color-space" : "srgb", "components" : {{ "alpha" : "1.000", "red" : "0x{:02X}", "green" : "0x{:02X}", "blue" : "0x{:02X}" }} }}"#,
                rgb[0], rgb[1], rgb[2]
            )
        };
        let colors = [
            format!(r#"{{ {}, "idiom" : "universal" }}"#, color(self.light)),
            format!(
                r#"{{ "appearances" : [ {{ "appearance" : "luminosity", "value" : "dark" }} ], {}, "idiom" : "universal" }}"#,
                color(self.dark)
            ),
        ];
        write(
            &assets
                .join(format!("{IOS_GROUND}.colorset"))
                .join("Contents.json"),
            catalog_contents("colors", &colors).as_bytes(),
        )
    }

    /// The `Info.plist` key naming the catalog's sets as the launch screen:
    /// the picture centred on the whole screen, as the engine draws it.
    pub(crate) fn plist_keys() -> String {
        format!(
            "  <key>UILaunchScreen</key><dict><key>UIColorName</key><string>{IOS_GROUND}</string>\
             <key>UIImageName</key><string>{IOS_PICTURE}</string>\
             <key>UIImageRespectsSafeAreaInsets</key><false/></dict>\n"
        )
    }

    /// The resources an Android layout gains: the picture at each density,
    /// alone and as Android 12's splash icon, the ground in both themes, the
    /// style the game's activity starts in and the one it runs in. Before
    /// Android 12 the system draws the style's `windowBackground`; from 12
    /// its splash keys.
    pub(crate) fn write_android(&self, layout: &Path) -> Result<()> {
        let res = layout.join(RES);
        // Inside the circle Android 12 shows, so nothing of it is cut there.
        let (width, height) = (self.picture.width(), self.picture.height());
        #[allow(
            clippy::cast_precision_loss,
            reason = "a picture's pixels, far under f32's whole numbers"
        )]
        let ratio = width.min(height) as f32 / width.max(height).max(1) as f32;
        let icon_across = self
            .across
            .min(ANDROID_CIRCLE_DP / ratio.mul_add(ratio, 1.0).sqrt());
        for (density, scale) in DENSITIES {
            let dir = res.join(format!("drawable-{density}"));
            write(
                &dir.join(format!("{ANDROID_PICTURE}.png")),
                &encode(&self.sized(self.across * scale)),
            )?;
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "an icon's pixels, at most 1,152"
            )]
            let side = (ANDROID_ICON_DP * scale).round() as u32;
            let inner = self.sized(icon_across * scale);
            let mut canvas = RgbaImage::new(side, side);
            let at = |n: u32| i64::from(side.saturating_sub(n) / 2);
            image::imageops::overlay(&mut canvas, &inner, at(inner.width()), at(inner.height()));
            write(&dir.join(format!("{ANDROID_ICON}.png")), &encode(&canvas))?;
        }
        write(
            &res.join("drawable").join(format!("{ANDROID_BACKGROUND}.xml")),
            format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
                 <layer-list xmlns:android=\"http://schemas.android.com/apk/res/android\">\n    \
                 <item android:drawable=\"@color/{ANDROID_GROUND}\"/>\n    \
                 <item><bitmap android:gravity=\"center\" android:src=\"@drawable/{ANDROID_PICTURE}\"/></item>\n\
                 </layer-list>\n"
            )
            .as_bytes(),
        )?;
        // What the system draws before the game wears no action bar. The game
        // itself wears the theme an activity naming none has, so the content
        // rect it reports keeps its place (`Game.onCreate` sets it).
        let background = format!(
            "        <item name=\"android:windowBackground\">@drawable/{ANDROID_BACKGROUND}</item>\n"
        );
        for (night, rgb, parent) in [
            ("", self.light, "Theme.DeviceDefault.Light.NoActionBar"),
            ("-night", self.dark, "Theme.DeviceDefault.NoActionBar"),
        ] {
            let ground = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
            for (version, splash) in [("", false), ("-v31", true)] {
                let mut items = background.clone();
                if splash {
                    let _ = write!(
                        items,
                        "        <item name=\"android:windowSplashScreenBackground\">@color/{ANDROID_GROUND}</item>\n        \
                         <item name=\"android:windowSplashScreenAnimatedIcon\">@drawable/{ANDROID_ICON}</item>\n"
                    );
                }
                let shared = if version.is_empty() {
                    format!(
                        "    <color name=\"{ANDROID_GROUND}\">{ground}</color>\n    \
                         <style name=\"{ANDROID_GAME_STYLE}\" parent=\"@android:style/Theme.DeviceDefault.Light.DarkActionBar\">\n\
                         {background}    </style>\n"
                    )
                } else {
                    String::new()
                };
                write(
                    &res.join(format!("{VALUES}{night}{version}"))
                        .join(format!("{ANDROID_STYLE}.xml")),
                    format!(
                        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n{shared}    \
                         <style name=\"{ANDROID_STYLE}\" parent=\"@android:style/{parent}\">\n{items}    \
                         </style>\n</resources>\n"
                    )
                    .as_bytes(),
                )?;
            }
        }
        Ok(())
    }
}

/// The game's activity starting in the launch style [`Launch::write_android`]
/// declares. Its own, by name: the template's other activities each wear a
/// theme of their own.
pub(crate) fn name_style(xml: &str) -> Result<String> {
    let at = xml.find(GAME_ACTIVITY).context(
        "the template's manifest declares no game activity to start in the launch screen",
    )? + GAME_ACTIVITY.len();
    Ok(format!(
        "{}\n        android:theme=\"@style/{ANDROID_STYLE}\"{}",
        &xml[..at],
        &xml[at..]
    ))
}

/// A catalog set's `Contents.json`, its entries under `list`.
fn catalog_contents(list: &str, entries: &[String]) -> String {
    format!(
        "{{\n  \"{list}\" : [\n    {}\n  ],\n  \"info\" : {{ \"author\" : \"balaur\", \"version\" : 1 }}\n}}\n",
        entries.join(",\n    ")
    )
}

/// `bg_app` of the theme at `path`, completed from its sources as the
/// engine wears it; the engine's own theme's for none.
fn ground(project: &Path, path: Option<&str>) -> Result<[u8; 3]> {
    let doc = match path {
        Some(path) => {
            let named = || format!("reading the theme {path} for the launch screen's ground");
            let bytes = balaur::files::default_backend()
                .read(&project.join(path))
                .with_context(named)?;
            let text = String::from_utf8(bytes).with_context(named)?;
            toml::Value::Table(text.parse::<toml::Table>().with_context(named)?)
        }
        None => toml::Value::Table(toml::Table::new()),
    };
    let tokens = balaur::ui::ThemeTokens::from_doc(&doc);
    let color = tokens
        .colors
        .get(BG_APP)
        .context("a completed theme names bg_app")?;
    Ok([color.r(), color.g(), color.b()])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch() -> Launch {
        let mut picture = RgbaImage::new(40, 20);
        for pixel in picture.pixels_mut() {
            *pixel = image::Rgba([200, 0, 0, 255]);
        }
        Launch {
            picture,
            across: 96.0,
            light: [0xf8, 0xf8, 0xf8],
            dark: [0x20, 0x20, 0x20],
        }
    }

    #[test]
    fn the_ios_catalog_has_the_picture_at_each_scale_and_both_grounds() {
        let dir = tempfile::tempdir().unwrap();
        launch().write_catalog(dir.path()).unwrap();
        let set = dir.path().join("LaunchPicture.imageset");
        let at3 = image::open(set.join("launch@3x.png")).unwrap();
        assert_eq!((at3.width(), at3.height()), (288, 144));
        let colors =
            std::fs::read_to_string(dir.path().join("LaunchGround.colorset/Contents.json"))
                .unwrap();
        assert!(colors.contains("\"0xF8\"") && colors.contains("\"0x20\""));
        assert!(colors.contains("\"dark\""));
        assert!(Launch::plist_keys().contains("LaunchPicture"));
    }

    #[test]
    fn android_has_a_style_per_theme_and_the_splash_keys_from_12() {
        let dir = tempfile::tempdir().unwrap();
        launch().write_android(dir.path()).unwrap();
        let res = dir.path().join("res");
        let picture = image::open(res.join("drawable-xxhdpi/balaur_launch_picture.png")).unwrap();
        assert_eq!((picture.width(), picture.height()), (288, 144));
        let icon = image::open(res.join("drawable-xxhdpi/balaur_launch_icon.png")).unwrap();
        assert_eq!(icon.width(), 864, "288 dp at three pixels a dp");
        let light = std::fs::read_to_string(res.join("values/balaur_launch.xml")).unwrap();
        assert!(light.contains("#f8f8f8"));
        assert!(light.contains(
            "\"balaur_launch\" parent=\"@android:style/Theme.DeviceDefault.Light.NoActionBar\""
        ));
        assert!(light.contains(
            "\"balaur_game\" parent=\"@android:style/Theme.DeviceDefault.Light.DarkActionBar\""
        ));
        let dark = std::fs::read_to_string(res.join("values-night/balaur_launch.xml")).unwrap();
        assert!(dark.contains("#202020") && dark.contains("Theme.DeviceDefault.NoActionBar"));
        let v31 = std::fs::read_to_string(res.join("values-night-v31/balaur_launch.xml")).unwrap();
        assert!(v31.contains("windowSplashScreenAnimatedIcon"));
        assert!(
            !v31.contains("<color"),
            "the ground is declared once per theme"
        );
    }

    #[test]
    fn a_picture_too_wide_for_androids_circle_is_shrunk_there_alone() {
        let mut wide = launch();
        wide.across = 300.0;
        let dir = tempfile::tempdir().unwrap();
        wide.write_android(dir.path()).unwrap();
        let res = dir.path().join("res");
        let icon = image::open(res.join("drawable-mdpi/balaur_launch_icon.png"))
            .unwrap()
            .to_rgba8();
        let drawn = icon.pixels().filter(|p| p.0[3] > 0).count();
        assert!(drawn > 0, "the picture is on the icon");
        let corner = icon.get_pixel(0, 0).0[3];
        assert_eq!(corner, 0, "nothing reaches the icon's corner");
        let picture = image::open(res.join("drawable-mdpi/balaur_launch_picture.png")).unwrap();
        assert_eq!(
            picture.width(),
            300,
            "the background's picture keeps its size"
        );
    }

    #[test]
    fn only_the_game_activity_starts_in_the_launch_style() {
        let xml = "<activity\n        android:name=\"org.balaur.platform.Game\"\n        android:exported=\"true\">\n</activity>\n<activity\n        android:name=\"org.balaur.platform.Share\"\n        android:theme=\"@android:style/Theme.Translucent.NoTitleBar\" />";
        let named = name_style(xml).unwrap();
        assert!(named.contains("Game\"\n        android:theme=\"@style/balaur_launch\""));
        assert!(named.contains("Theme.Translucent.NoTitleBar"));
    }

    #[test]
    fn the_ground_is_the_themes_bg_app() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("light.toml"),
            "[colors]\nbackground = \"#F8F8F8\"\n",
        )
        .unwrap();
        let rgb = ground(dir.path(), Some("light.toml")).unwrap();
        let tokens = balaur::ui::ThemeTokens::from_doc(&toml::Value::Table(
            "[colors]\nbackground = \"#F8F8F8\"\n".parse().unwrap(),
        ));
        let derived = tokens.colors[BG_APP];
        assert_eq!(rgb, [derived.r(), derived.g(), derived.b()]);
    }
}
