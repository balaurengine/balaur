//! The words this crate compares and the keys it reads, each spelled once.

#[allow(dead_code, reason = "a word's only reader may sit behind a feature")]
pub(crate) mod words {
    /// The forms `strings::date` writes a date in.
    pub(crate) mod date_styles {
        pub(crate) const SHORT: &str = "short";
        pub(crate) const LONG: &str = "long";
    }
    pub(crate) const ADDONS: &str = "addons";
    pub(crate) const CURRENT: &str = "current";
    pub(crate) const EDITOR: &str = "editor";
    pub(crate) const FADE: &str = "fade";
    pub(crate) const FALSE: &str = "false";
    pub(crate) const MESSAGE: &str = "message";
    pub(crate) const NOW: &str = "now";
    pub(crate) const PROPERTIES: &str = "properties";
    pub(crate) const PROPS: &str = "props";
    pub(crate) const SCRIPT: &str = "script";
    pub(crate) const TARGET: &str = "target";
    pub(crate) const TEXT: &str = "text";
    pub(crate) const TRUE: &str = "true";
    pub(crate) const UNDER: &str = "under";
    pub(crate) const VISIBLE: &str = "visible";
    pub(crate) const KIND: &str = "kind";
    /// What a wait raced against a deadline answers when the deadline wins.
    pub(crate) const TIMEOUT: &str = "timeout";

    pub(crate) mod datatypes {
        pub(crate) const ASSET: &str = "asset";
        pub(crate) const BOOL: &str = "bool";
        pub(crate) const COLOR: &str = "color";
        pub(crate) const ENUM: &str = "enum";
        pub(crate) const FLAGS: &str = "flags";
        pub(crate) const FLOAT: &str = "float";
        pub(crate) const INT: &str = "int";
        pub(crate) const LIST: &str = "list";
        pub(crate) const MAP: &str = "map";
        pub(crate) const NODE: &str = "node";
        pub(crate) const RECORD: &str = "record";
        pub(crate) const STRING: &str = "string";
        pub(crate) const VARIANT: &str = "variant";
        pub(crate) const VEC2: &str = "vec2";
        pub(crate) const VEC3: &str = "vec3";
        pub(crate) const VEC4: &str = "vec4";
    }

    pub(crate) mod dependencies {
        pub(crate) const BRANCH: &str = "branch";
        pub(crate) const DEPS: &str = "deps";
        pub(crate) const PATH: &str = "path";
        pub(crate) const PROJECT: &str = "project";
        pub(crate) const TAG: &str = "tag";
    }

    pub(crate) mod file_types {
        pub(crate) const BIN: &str = "bin";
        pub(crate) const FLAC: &str = "flac";
        pub(crate) const FNT: &str = "fnt";
        pub(crate) const GLB: &str = "glb";
        pub(crate) const GLTF: &str = "gltf";
        pub(crate) const JPEG: &str = "jpeg";
        pub(crate) const JPG: &str = "jpg";
        pub(crate) const MP3: &str = "mp3";
        pub(crate) const OBJ: &str = "obj";
        pub(crate) const OGG: &str = "ogg";
        pub(crate) const PNG: &str = "png";
        pub(crate) const SVG: &str = "svg";
        pub(crate) const TOML: &str = "toml";
        pub(crate) const WAV: &str = "wav";
        pub(crate) const WEBP: &str = "webp";
        pub(crate) const WESL: &str = "wesl";
    }

    pub(crate) mod locales {
        pub(crate) const AR: &str = "ar";
        pub(crate) const BE: &str = "be";
        pub(crate) const BS: &str = "bs";
        pub(crate) const CA: &str = "ca";
        pub(crate) const CS: &str = "cs";
        pub(crate) const ES: &str = "es";
        pub(crate) const FR: &str = "fr";
        pub(crate) const HR: &str = "hr";
        pub(crate) const ID: &str = "id";
        pub(crate) const IT: &str = "it";
        pub(crate) const JA: &str = "ja";
        pub(crate) const KO: &str = "ko";
        pub(crate) const MO: &str = "mo";
        pub(crate) const NB: &str = "nb";
        pub(crate) const NN: &str = "nn";
        pub(crate) const PL: &str = "pl";
        pub(crate) const PT: &str = "pt";
        pub(crate) const RO: &str = "ro";
        pub(crate) const RU: &str = "ru";
        pub(crate) const SK: &str = "sk";
        pub(crate) const SR: &str = "sr";
        pub(crate) const TH: &str = "th";
        pub(crate) const UK: &str = "uk";
        pub(crate) const VI: &str = "vi";
        pub(crate) const ZH: &str = "zh";
    }

    pub(crate) mod frame_times {
        pub(crate) const FIXED: &str = "fixed";
        pub(crate) const MEASURED: &str = "measured";
    }

    pub(crate) mod graphics_apis {
        pub(crate) const AUTO: &str = "auto";
        pub(crate) const OPENGL: &str = "opengl";
        pub(crate) const VULKAN: &str = "vulkan";
    }

    pub(crate) mod interpolations {
        pub(crate) const ALWAYS: &str = "always";
        pub(crate) const NEVER: &str = "never";
    }

    /// The `packs` module, its replay source and the table under `[export]`.
    pub(crate) const PACKS: &str = "packs";

    pub(crate) mod modules {
        pub(crate) const ASSETS: &str = "assets";
        pub(crate) const ENGINE: &str = "engine";
        pub(crate) const FS: &str = "fs";
        pub(crate) const HASH: &str = "hash";
        pub(crate) const JSON: &str = "json";
        pub(crate) const LOG: &str = "log";
        pub(crate) const RANDOM: &str = "random";
        pub(crate) const REGEX: &str = "regex";
        pub(crate) const SAVE: &str = "save";
        pub(crate) const SCENE: &str = "scene";
        pub(crate) const SKELETON: &str = "skeleton";
        pub(crate) const STRINGS: &str = "strings";
        pub(crate) const TIME: &str = "time";
        pub(crate) const TOML: &str = "toml";
    }

    pub(crate) mod platforms {
        pub(crate) const AARCH64: &str = "aarch64";
        pub(crate) const ANDROID: &str = "android";
        pub(crate) const ARM64: &str = "arm64";
        pub(crate) const IOS: &str = "ios";
        pub(crate) const MACOS: &str = "macos";
        pub(crate) const WASM32: &str = "wasm32";
        pub(crate) const WEB: &str = "web";
        pub(crate) const WINDOWS: &str = "windows";
        pub(crate) const X64: &str = "x64";
    }

    pub(crate) mod process_modes {
        pub(crate) const ALWAYS: &str = "always";
        pub(crate) const DISABLED: &str = "disabled";
        pub(crate) const INHERIT: &str = "inherit";
        pub(crate) const PAUSABLE: &str = "pausable";
    }

    pub mod titlebars {
        pub const OVERLAY: &str = "overlay";
        pub const SYSTEM: &str = "system";
        pub const UNIFIED: &str = "unified";
    }

    pub(crate) mod window_modes {
        pub(crate) const DUPLICATE: &str = "duplicate";
        pub(crate) const EXCLUSIVE: &str = "exclusive";
        pub(crate) const FULLSCREEN: &str = "fullscreen";
        pub(crate) const LANDSCAPE: &str = "landscape";
        pub(crate) const MAXIMIZED: &str = "maximized";
        pub(crate) const PORTRAIT: &str = "portrait";
        pub(crate) const WINDOWED: &str = "windowed";
    }

    pub(crate) mod facts {
        pub(crate) const DEVICE: &str = "device";
        pub(crate) const WASM: &str = "wasm";
    }

    pub(crate) mod functions {
        pub(crate) const CLEAR: &str = "clear";
        pub(crate) const DATE: &str = "date";
        pub(crate) const UTC_DATE: &str = "utc_date";
        pub(crate) const FROM_DATE: &str = "from_date";
        pub(crate) const ISO: &str = "iso";
        pub(crate) const FROM_ISO: &str = "from_iso";
        pub(crate) const DEVICE_ID: &str = "device_id";
        pub(crate) const DIRECTORY: &str = "directory";
        pub(crate) const ELAPSED: &str = "elapsed";
        pub(crate) const SET_CONTENT_ROOT: &str = "set_content_root";
        pub(crate) const RELOAD_SCRIPTS: &str = "reload_scripts";
        pub(crate) const WATCH: &str = "watch";
        pub(crate) const USER_DATA_DIRECTORY_OF: &str = "user_data_directory_of";
        pub(crate) const ENCODE: &str = "encode";
        pub(crate) const EXISTS: &str = "exists";
        pub(crate) const INFO: &str = "info";
        pub(crate) const LOAD: &str = "load";
        pub(crate) const LOCALE: &str = "locale";
        pub(crate) const PARSE: &str = "parse";
        pub(crate) const PARSE_ASYNC: &str = "parse_async";
        pub(crate) const ENCODE_ASYNC: &str = "encode_async";
        pub(crate) const PATCH: &str = "patch";
        pub(crate) const PATCH_ASYNC: &str = "patch_async";
        pub(crate) const PATCH_FILE: &str = "patch_file";
        pub(crate) const PATCH_FILE_ASYNC: &str = "patch_file_async";
        pub(crate) const PATCH_COMPONENTS: &str = "patch_components";
        pub(crate) const TRY_PATCH_COMPONENTS: &str = "try_patch_components";
        pub(crate) const SET_COMPONENTS: &str = "set_components";
        pub(crate) const SHA256_TEXT: &str = "sha256_text";
        pub(crate) const SHA256_TEXT_ASYNC: &str = "sha256_text_async";
        pub(crate) const SEARCH_ALL: &str = "search_all";
        pub(crate) const SEARCH_ALL_ASYNC: &str = "search_all_async";
        pub(crate) const REPLACE: &str = "replace";
        pub(crate) const REPLACE_ASYNC: &str = "replace_async";
        pub(crate) const READ_ASYNC: &str = "read_async";
        pub(crate) const INSTANTIATE: &str = "instantiate";
        pub(crate) const INSTANTIATE_TEXT: &str = "instantiate_text";
        pub(crate) const INSTANTIATE_TEXT_ASYNC: &str = "instantiate_text_async";
        pub(crate) const INSTANTIATE_FILE: &str = "instantiate_file";
        pub(crate) const INSTANTIATE_FILE_ASYNC: &str = "instantiate_file_async";
        pub(crate) const REPEAT: &str = "repeat";
        pub(crate) const REPEAT_ASYNC: &str = "repeat_async";
        pub(crate) const WRITE_ASYNC: &str = "write_async";
        pub(crate) const READ_BYTES: &str = "read_bytes";
        pub(crate) const READ_BYTES_ASYNC: &str = "read_bytes_async";
        pub(crate) const WRITE_BYTES: &str = "write_bytes";
        pub(crate) const WRITE_BYTES_ASYNC: &str = "write_bytes_async";
        pub(crate) const COPY: &str = "copy";
        pub(crate) const COPY_ASYNC: &str = "copy_async";
        pub(crate) const LIST_ASYNC: &str = "list_async";
        pub(crate) const SHA256_FILE: &str = "sha256_file";
        pub(crate) const SHA256_FILE_ASYNC: &str = "sha256_file_async";
        pub(crate) const PARSE_CHECKED: &str = "parse_checked";
        pub(crate) const PAUSED: &str = "paused";
        pub(crate) const PRELOAD: &str = "preload";
        pub(crate) const PRELOADED: &str = "preloaded";
        pub(crate) const QUIT: &str = "quit";
        pub(crate) const HOLD_QUIT: &str = "hold_quit";
        pub(crate) const READ: &str = "read";
        pub(crate) const REMOVE: &str = "remove";
        pub(crate) const RENAME: &str = "rename";
        pub(crate) const ROOT: &str = "root";
        pub(crate) const SCALE: &str = "scale";
        pub(crate) const SET_SCALE: &str = "set_scale";
        pub(crate) const TO_TOML: &str = "to_toml";
        pub(crate) const TO_TABLE: &str = "to_table";
        pub(crate) const UNLOAD: &str = "unload";
        pub(crate) const VERSION: &str = "version";
        pub(crate) const WRITE: &str = "write";
    }

    pub(crate) mod json {
        pub(crate) const COLUMN: &str = "column";
        pub(crate) const LINE: &str = "line";
    }

    pub(crate) mod replay_api {
        pub(crate) const SCRIPTS: &str = "scripts";
    }

    pub(crate) mod scene_toml {
        pub(crate) const NAME: &str = "name";
    }

    /// How a hearer hears an event, in `events::hearers` and `events_delivered`.
    pub(crate) mod hearing {
        pub(crate) const HOOK: &str = "hook";
        pub(crate) const ROW: &str = "row";
        pub(crate) const LISTEN: &str = "listen";
        pub(crate) const AWAIT: &str = "await";
    }

    /// What a binding row's `from` hears every sender with, an event from no
    /// node too.
    pub const ANYONE: &str = "*";

    /// What a `call` row's `target` names the nearest node above with: the
    /// first one whose script has the row's method.
    pub const ABOVE: &str = "^";

    pub(crate) mod settings_api {
        pub(crate) const TAGS: &str = "tags";
    }
}

#[allow(dead_code, reason = "a word's only reader may sit behind a feature")]
pub(crate) mod keys {
    pub(crate) const EXPORT: &str = "export";
    pub(crate) const PACK_KEY: &str = "pack_key";
    /// The manifest's `[build]` section an export stamps, and `engine::build`.
    pub(crate) const BUILD: &str = "build";
    /// `fs.write`'s option for a cache's file, written unsynced.
    pub(crate) const CACHED: &str = "cached";
    /// `fs.write`'s option to add to the end of a file.
    pub(crate) const APPEND: &str = "append";
    /// An `assets.types` entry's name, and whether a schema describes it.
    pub(crate) const NAME: &str = "name";
    pub(crate) const OVERLAY: &str = "overlay";
    pub(crate) const RECORD: &str = "record";
    pub(crate) const IGNORE: &str = "ignore";
    pub(crate) const ROWS: &str = "rows";
    pub(crate) const POSITION: &str = "position";
    pub(crate) const ROTATION_EULER: &str = "rotation_euler";
    pub(crate) const SCRIPT: &str = "script";
    pub(crate) const SOURCE: &str = "source";
    pub(crate) const TAGS: &str = "tags";
    pub(crate) const TINT: &str = "tint";
    /// A node its scene finds as `%Name`.
    pub(crate) const UNIQUE: &str = "unique";
    pub(crate) const VISIBLE: &str = "visible";
    pub(crate) const Z_AS_RELATIVE: &str = "z_as_relative";
    pub(crate) const Z_INDEX: &str = "z_index";
    pub(crate) const APPLICATION: &str = "application";
    pub(crate) const COMPONENT: &str = "component";
    pub(crate) const DATA: &str = "data";
    pub(crate) const DEFAULT: &str = "default";
    pub(crate) const DESCRIPTION: &str = "description";
    pub(crate) const FIELDS: &str = "fields";
    pub(crate) const FIRST: &str = "first";
    pub(crate) const HOST: &str = "host";
    pub(crate) const ID: &str = "id";
    /// A scene node that is a prefab's root: the scene file it instances.
    pub(crate) const INSTANCE: &str = "instance";
    pub(crate) const KEY: &str = "key";
    pub(crate) const KIND: &str = "kind";
    pub(crate) const LAST: &str = "last";
    pub(crate) const NODE: &str = "node";
    pub(crate) const NODES: &str = "nodes";
    pub(crate) const OF: &str = "of";
    pub(crate) const OPTIONS: &str = "options";
    pub(crate) const OVERRIDABLE: &str = "overridable";
    pub(crate) const OVERRIDES: &str = "overrides";
    pub(crate) const PARENT: &str = "parent";
    pub(crate) const PATH: &str = "path";
    pub(crate) const PROPS: &str = "props";
    pub(crate) const SCENE: &str = "scene";
    pub(crate) const TICK: &str = "tick";
    pub(crate) const TIME: &str = "time";
    /// A binding row's sender, for a row that hears another node.
    pub(crate) const FROM: &str = "from";
    /// The `bindings` component, and a row's keys.
    pub(crate) const BINDINGS: &str = "bindings";
    pub(crate) const EVENT: &str = "event";
    pub(crate) const ACTION: &str = "action";
    pub(crate) const WHEN: &str = "when";
    /// An `events::hearers` entry's and an `events_delivered` one's keys.
    pub(crate) const BY: &str = "by";
    pub(crate) const HOW: &str = "how";
    pub(crate) const TO: &str = "to";
    pub(crate) const PUMP: &str = "pump";
    pub(crate) const CAUSE: &str = "cause";
    pub(crate) const CAUSE_FROM: &str = "cause_from";
    pub(crate) const ANYONE: &str = "anyone";
    pub(crate) const TYPE: &str = "type";
    pub(crate) const VALUE: &str = "value";
    pub(crate) const VALUES: &str = "values";
    pub(crate) const VARIANTS: &str = "variants";
    /// A `time::Date`'s fields.
    pub(crate) mod date {
        pub(crate) const YEAR: &str = "year";
        pub(crate) const MONTH: &str = "month";
        pub(crate) const DAY: &str = "day";
        pub(crate) const WEEKDAY: &str = "weekday";
        pub(crate) const HOUR: &str = "hour";
        pub(crate) const MINUTE: &str = "minute";
        pub(crate) const SECOND: &str = "second";
        pub(crate) const OFFSET: &str = "offset";
    }
}
