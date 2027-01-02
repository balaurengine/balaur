//! `PrivacyInfo.xcprivacy`, the privacy manifest App Store Connect requires
//! in a bundle: why the engine calls what Apple wants a reason for, which is
//! the same for every game, and what the game collects about its players,
//! which `[apple] collected_data` and `tracking_domains` say.
//!
//! The reasons and their codes are Apple's: "Describing use of required
//! reason API" and "Describing data use in privacy manifests" in its Bundle
//! Resources documentation.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};

use super::markup::{array_key, plist_document, string_key};
use super::{AppleConfig, Platform};

/// The file's name, which Apple reads it by.
const FILE: &str = "PrivacyInfo.xcprivacy";

/// A kind of data about the player, as App Store Connect's App Privacy page
/// lists them. Each variant is how Apple's constant ends, which is what the
/// manifest writes ([`constant`]).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum DataType {
    Name,
    EmailAddress,
    PhoneNumber,
    PhysicalAddress,
    OtherUserContactInfo,
    Health,
    Fitness,
    PaymentInfo,
    CreditInfo,
    OtherFinancialInfo,
    PreciseLocation,
    CoarseLocation,
    SensitiveInfo,
    Contacts,
    EmailsOrTextMessages,
    #[serde(rename = "photos-or-videos")]
    PhotosorVideos,
    AudioData,
    GameplayContent,
    CustomerSupport,
    OtherUserContent,
    BrowsingHistory,
    SearchHistory,
    #[serde(rename = "user-id")]
    UserID,
    #[serde(rename = "device-id")]
    DeviceID,
    PurchaseHistory,
    ProductInteraction,
    AdvertisingData,
    OtherUsageData,
    CrashData,
    PerformanceData,
    OtherDiagnosticData,
    EnvironmentScanning,
    Hands,
    Head,
    OtherDataTypes,
}

/// What a kind of data is collected for, named as [`DataType`] is.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Purpose {
    ThirdPartyAdvertising,
    DeveloperAdvertising,
    Analytics,
    ProductPersonalization,
    AppFunctionality,
    Other,
}

/// One `[apple.collected_data]` entry.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Collected {
    pub purposes: Vec<Purpose>,
    /// Kept with the player's identity, an account or a device. True unless
    /// said otherwise: the answer that claims less has to be written.
    #[serde(default = "yes")]
    pub linked: bool,
    /// Used to follow the player across other companies' apps and sites.
    #[serde(default)]
    pub tracking: bool,
}

const fn yes() -> bool {
    true
}

/// A kind of call Apple wants a reason for, `NSPrivacyAccessedAPICategory…`.
struct Access {
    category: &'static str,
    /// The symbols, classes and selectors a binary names to make one.
    names: &'static [&'static str],
    /// Why the engine makes it; empty for a kind it never does.
    reasons: &'static [&'static str],
}

const ACCESS: [Access; 5] = [
    Access {
        category: "FileTimestamp",
        names: &[
            "_stat",
            "_fstat",
            "_lstat",
            "_fstatat",
            "_getattrlist",
            "_getattrlistat",
            "_getattrlistbulk",
            "_fgetattrlist",
            "_NSFileCreationDate",
            "_NSFileModificationDate",
            "_NSURLCreationDateKey",
            "_NSURLContentModificationDateKey",
            "fileModificationDate",
        ],
        // A file's size and age, in the bundle and the game's own folders:
        // packs, saves, the disk cache.
        reasons: &["C617.1"],
    },
    Access {
        category: "SystemBootTime",
        names: &["_mach_absolute_time", "systemUptime"],
        // The time between two frames, a timer, how long a call took.
        reasons: &["35F9.1"],
    },
    Access {
        category: "DiskSpace",
        names: &[
            "_statfs",
            "_fstatfs",
            "_statvfs",
            "_fstatvfs",
            "_NSFileSystemSize",
            "_NSFileSystemFreeSize",
            "_NSURLVolumeTotalCapacityKey",
            "_NSURLVolumeAvailableCapacityKey",
            "_NSURLVolumeAvailableCapacityForImportantUsageKey",
            "_NSURLVolumeAvailableCapacityForOpportunisticUsageKey",
        ],
        reasons: &[],
    },
    Access {
        category: "ActiveKeyboards",
        names: &["activeInputModes"],
        reasons: &[],
    },
    // A Mac build asks it for the system's appearance, which none of Apple's
    // reasons names; Apple asks a Mac app for none.
    Access {
        category: "UserDefaults",
        names: &["_OBJC_CLASS_$_NSUserDefaults", "NSUserDefaults"],
        reasons: &[],
    },
];

/// Refuse a `collected_data` and a `tracking_domains` that contradict each
/// other: Apple takes neither half of tracking without the other.
pub(crate) fn check(apple: &AppleConfig) -> Result<()> {
    for (kind, data) in &apple.collected_data {
        anyhow::ensure!(
            !data.purposes.is_empty(),
            "[apple.collected_data] {kind:?} names no purposes: what it is collected for, \
             e.g. purposes = [\"app-functionality\"]"
        );
    }
    let tracks = apple.collected_data.values().any(|data| data.tracking);
    anyhow::ensure!(
        tracks != apple.tracking_domains.is_empty(),
        "[apple] tracking_domains and the collected_data marked tracking = true go together: \
         the data that follows a player elsewhere, and the domains it is sent to"
    );
    Ok(())
}

/// Write the manifest of `bundle`, where Apple looks for it on `platform`.
/// `binary` is the iOS executable, whose calls the reasons must cover.
pub(crate) fn write(
    bundle: &Path,
    platform: Platform,
    apple: &AppleConfig,
    binary: &[u8],
) -> Result<()> {
    let dir = match platform {
        Platform::Ios => {
            let unexplained = unexplained(binary);
            anyhow::ensure!(
                unexplained.is_empty(),
                "App Store Connect would refuse this bundle: its executable calls {}, and the \
                 engine gives no reason for it (crates/balaur_export/src/apple/privacy.rs)",
                unexplained.join(", ")
            );
            bundle.to_path_buf()
        }
        Platform::Macos => bundle.join("Contents").join("Resources"),
    };
    let path = dir.join(FILE);
    balaur::whole::write_cached(&path, manifest(apple))
        .with_context(|| format!("writing {}", path.display()))
}

/// The manifest's text.
pub(crate) fn manifest(apple: &AppleConfig) -> String {
    let mut body = String::new();
    bool_key(
        &mut body,
        "NSPrivacyTracking",
        !apple.tracking_domains.is_empty(),
    );
    array_key(
        &mut body,
        "NSPrivacyTrackingDomains",
        &apple.tracking_domains,
    );
    dicts_key(
        &mut body,
        "NSPrivacyCollectedDataTypes",
        apple.collected_data.iter().map(|(kind, data)| {
            let mut entry = String::new();
            string_key(&mut entry, DATA_TYPE, &constant(DATA_TYPE, kind));
            bool_key(&mut entry, "NSPrivacyCollectedDataTypeLinked", data.linked);
            bool_key(
                &mut entry,
                "NSPrivacyCollectedDataTypeTracking",
                data.tracking,
            );
            let purposes: Vec<String> = data
                .purposes
                .iter()
                .map(|purpose| constant("NSPrivacyCollectedDataTypePurpose", purpose))
                .collect();
            array_key(&mut entry, "NSPrivacyCollectedDataTypePurposes", &purposes);
            entry
        }),
    );
    dicts_key(
        &mut body,
        "NSPrivacyAccessedAPITypes",
        ACCESS
            .iter()
            .filter(|access| !access.reasons.is_empty())
            .map(|access| {
                let mut entry = String::new();
                string_key(
                    &mut entry,
                    "NSPrivacyAccessedAPIType",
                    &format!("NSPrivacyAccessedAPICategory{}", access.category),
                );
                array_key(
                    &mut entry,
                    "NSPrivacyAccessedAPITypeReasons",
                    access.reasons,
                );
                entry
            }),
    );
    plist_document(&body)
}

const DATA_TYPE: &str = "NSPrivacyCollectedDataType";

/// Apple's constant for a [`DataType`] or a [`Purpose`], whose variants are
/// spelled as it ends.
fn constant(prefix: &str, word: &impl std::fmt::Debug) -> String {
    format!("{prefix}{word:?}")
}

/// The listed calls `binary` names and [`ACCESS`] has no reason for. A
/// Mach-O's names stand between zero bytes, imported symbols and selectors
/// alike, so no symbol table is read.
fn unexplained(binary: &[u8]) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = Vec::new();
    for word in binary.split(|byte| *byte == 0) {
        for access in ACCESS.iter().filter(|access| access.reasons.is_empty()) {
            if let Some(name) = access.names.iter().find(|name| name.as_bytes() == word)
                && !found.contains(name)
            {
                found.push(name);
            }
        }
    }
    found
}

fn bool_key(body: &mut String, key: &str, value: bool) {
    let _ = writeln!(body, "  <key>{key}</key><{value}/>");
}

/// `key` and an array of dictionaries, each the text of its own keys.
fn dicts_key(body: &mut String, key: &str, entries: impl Iterator<Item = String>) {
    let _ = writeln!(body, "  <key>{key}</key>\n  <array>");
    for entry in entries {
        let _ = writeln!(body, "  <dict>\n{entry}  </dict>");
    }
    body.push_str("  </array>\n");
}

#[cfg(test)]
mod tests {
    use super::super::AppleConfig;
    use super::{Platform, check, manifest, unexplained, write};

    fn config(table: &str) -> AppleConfig {
        toml::from_str(table).expect("the table parses")
    }

    #[test]
    fn a_game_that_says_nothing_collects_nothing_and_still_gives_the_engines_reasons() {
        let apple = config("");
        check(&apple).unwrap();
        let text = manifest(&apple);
        crate::plist::parse(&text).unwrap();
        assert!(
            text.contains("<key>NSPrivacyTracking</key><false/>"),
            "{text}"
        );
        assert!(!text.contains("NSPrivacyCollectedDataTypeLinked"), "{text}");
        for said in [
            "NSPrivacyAccessedAPICategoryFileTimestamp",
            "C617.1",
            "NSPrivacyAccessedAPICategorySystemBootTime",
            "35F9.1",
        ] {
            assert!(text.contains(&format!("<string>{said}</string>")), "{text}");
        }
        assert!(!text.contains("DiskSpace"), "{text}");
    }

    #[test]
    fn what_a_game_collects_is_written_by_apples_names() {
        let apple = config(
            "[collected_data]\n\
             user-id = { purposes = [\"app-functionality\", \"analytics\"] }\n\
             photos-or-videos = { purposes = [\"app-functionality\"] }\n\
             crash-data = { purposes = [\"analytics\"], linked = false }\n",
        );
        check(&apple).unwrap();
        let text = manifest(&apple);
        crate::plist::parse(&text).unwrap();
        for said in [
            "NSPrivacyCollectedDataTypeUserID",
            "NSPrivacyCollectedDataTypePhotosorVideos",
            "NSPrivacyCollectedDataTypeCrashData",
            "NSPrivacyCollectedDataTypePurposeAppFunctionality",
            "NSPrivacyCollectedDataTypePurposeAnalytics",
        ] {
            assert!(text.contains(&format!("<string>{said}</string>")), "{text}");
        }
        let linked = text.matches("DataTypeLinked</key><true/>").count();
        let not = text.matches("DataTypeLinked</key><false/>").count();
        assert_eq!((linked, not), (2, 1), "{text}");
    }

    #[test]
    fn a_misspelled_kind_of_data_names_the_ones_that_exist() {
        let err = toml::from_str::<AppleConfig>(
            "[collected_data]\nemail = { purposes = [\"app-functionality\"] }\n",
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("email-address"), "{err}");
    }

    #[test]
    fn tracking_needs_its_data_and_its_domains() {
        let data = "[collected_data]\n\
                    device-id = { purposes = [\"third-party-advertising\"], tracking = true }\n";
        let domains = "tracking_domains = [\"ads.studio.com\"]\n";
        assert!(check(&config(data)).is_err());
        assert!(check(&config(domains)).is_err());
        let both = config(&format!("{domains}{data}"));
        check(&both).unwrap();
        let text = manifest(&both);
        assert!(
            text.contains("<key>NSPrivacyTracking</key><true/>"),
            "{text}"
        );
        assert!(text.contains("<string>ads.studio.com</string>"), "{text}");
        assert!(check(&config("[collected_data]\nname = { purposes = [] }\n")).is_err());
    }

    // The file Apple reads is in another place on each, and only an iOS
    // binary answers for what it calls.
    #[test]
    fn a_call_the_engine_gives_no_reason_for_is_refused_on_ios() {
        let silent = b"\xcf\xfa\0_fstat\0_mach_absolute_time\0_statfs_of_ours\0";
        let asks = b"\xcf\xfa\0_fstat\0_statfs\0NSUserDefaults\0_statfs\0";
        assert!(unexplained(silent).is_empty());
        assert_eq!(unexplained(asks), ["_statfs", "NSUserDefaults"]);

        let dir = tempfile::tempdir().unwrap();
        let apple = config("");
        write(dir.path(), Platform::Ios, &apple, silent).unwrap();
        assert!(dir.path().join("PrivacyInfo.xcprivacy").is_file());
        let err = write(dir.path(), Platform::Ios, &apple, asks)
            .unwrap_err()
            .to_string();
        assert!(err.contains("_statfs"), "{err}");

        let resources = dir.path().join("Contents/Resources");
        std::fs::create_dir_all(&resources).unwrap();
        write(dir.path(), Platform::Macos, &apple, asks).unwrap();
        assert!(resources.join("PrivacyInfo.xcprivacy").is_file());
    }
}
