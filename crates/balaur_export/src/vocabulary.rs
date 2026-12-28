//! The words this crate compares and the keys it reads, each spelled once.

#[allow(dead_code, reason = "a word's only reader may sit behind a feature")]
pub(crate) mod words {
    pub(crate) const EXE: &str = "exe";

    pub(crate) mod cloud {
        pub(crate) const OFF: &str = "off";
        pub(crate) const APK: &str = "apk";
        pub(crate) const AAB: &str = "aab";
        pub(crate) const IPA: &str = "ipa";
        pub(crate) const PREPARE: &str = "prepare";
    }

    pub(crate) mod artifacts {
        pub(crate) const BUNDLE: &str = "bundle";
        pub(crate) const DYLIB: &str = "dylib";
        pub(crate) const JSON: &str = "json";
        pub(crate) const SO: &str = "so";
    }

    pub(crate) mod targets {
        pub(crate) const ANDROID: &str = "android";
        pub(crate) const ARM64_V8A: &str = "arm64-v8a";
        pub(crate) const IOS: &str = "ios";
        pub(crate) const IOS_SIM: &str = "ios-sim";
        pub(crate) const LINUX_ARM64: &str = "linux-arm64";
        pub(crate) const LINUX_X64: &str = "linux-x64";
        pub(crate) const MACOS_UNIVERSAL: &str = "macos-universal";
        pub(crate) const WEB: &str = "web";
        pub(crate) const WINDOWS_ARM64: &str = "windows-arm64";
        pub(crate) const WINDOWS_X64: &str = "windows-x64";
        pub(crate) const X86_64: &str = "x86_64";
    }

    pub(crate) mod runtimes {
        pub(crate) const BARE: &str = "bare";
    }

    pub(crate) mod android {
        pub(crate) const LIB: &str = "lib";
        pub(crate) const RES: &str = "res";
        /// The resource directory a string or a colour is declared in.
        pub(crate) const VALUES: &str = "values";
    }

    pub(crate) mod bundle {
        pub(crate) const ASSETS: &str = "assets";
        /// A game's file name where nothing else names one.
        pub(crate) const GAME: &str = "game";
        /// The iOS framework that asks for the microphone
        /// (`scripts/ios/microphone.m`), which `balaur_audio` opens by name.
        pub(crate) const MICROPHONE: &str = "BalaurMicrophone";
    }

    pub(crate) mod config {
        pub(crate) const EXPORT: &str = "export";
    }

    pub(crate) mod extensions {
        pub(crate) const DLL: &str = "dll";
    }

    pub(crate) mod native {
        pub(crate) const LINUX: &str = "linux";
        pub(crate) const MACOS: &str = "macos";
        pub(crate) const WINDOWS: &str = "windows";
        pub(crate) const XCRUN: &str = "xcrun";
    }

    pub(crate) mod sign {
        pub(crate) const SIGN: &str = "sign";
    }

    pub(crate) mod steam {
        pub(crate) const APP_ID_FILE: &str = "steam_appid.txt";
        pub(crate) const STEAM: &str = "steam";
    }
}

#[allow(dead_code, reason = "a word's only reader may sit behind a feature")]
pub(crate) mod keys {
    /// The `[application]` table.
    pub(crate) const APPLICATION: &str = "application";
    pub(crate) const NAME: &str = "name";
    pub(crate) const VERSION: &str = "version";
    /// The `[voice]` table.
    pub(crate) const VOICE: &str = "voice";
    pub(crate) const MICROPHONE_USAGE: &str = "microphone_usage";
    /// The setting `--scene` writes.
    pub(crate) const MAIN_SCENE: &str = "application/main_scene";
}
