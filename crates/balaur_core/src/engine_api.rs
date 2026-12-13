//! The engine-level script modules, declared once for every language.
//!
//! `engine` is the clock, argv and quit; `scene` is the tree, spawning and
//! instancing. Same shape as `node_api`: a list of function pointers a backend
//! registers, so a new language inherits them.

// Every declaration shares one signature so they can sit in a table of
// function pointers; several of them have nothing to fail at.
#![allow(clippy::unnecessary_wraps)]

use anyhow::{Result, anyhow};
use balaur_script::{Effect, Value};

use crate::batteries_api::{
    assets_directory, assets_exists, assets_invalidate, assets_kind_of, assets_load, assets_reload,
    assets_rename, assets_save, assets_schema, assets_types, dark_mode, device_id, environment,
    focused, hash_sha256_file, hash_sha256_file_async, hash_sha256_text, hash_sha256_text_async,
    log_clear, log_error, log_file, log_info, log_print, log_since, log_warn, platform,
    prefers_reduced_motion, rng_int, rng_random, rng_range, rng_seed, scene_tagged,
    strings_system_locale, time_zone, unix_time, utc_offset,
};
use crate::engine::Engine;
use crate::file_api::{
    fs_copy, fs_copy_async, fs_exists, fs_list, fs_list_async, fs_mkdir, fs_mtime, fs_read,
    fs_read_async, fs_remove, fs_rename, fs_size, fs_write, fs_write_async, json_encode,
    json_encode_async, json_parse, json_parse_async, json_parse_checked, json_read,
    json_read_async, json_write, json_write_async, toml_encode, toml_encode_async, toml_parse,
    toml_parse_async, toml_patch, toml_patch_async, toml_patch_file, toml_patch_file_async,
    toml_read, toml_read_async, toml_write, toml_write_async,
};
use crate::regex_api::{
    regex_escape, regex_matches, regex_replace, regex_replace_async, regex_search,
    regex_search_all, regex_search_all_async, regex_split,
};

// Callers reach these through `engine_api` because that is where they were
// declared; the code lives in `file_api`.
pub(crate) use crate::file_api::resolve;
pub use crate::file_api::{from_json, to_json};
mod data_dir;
mod registry;
mod scene_calls;
mod strings;
use crate::scene_async::{instantiate_file_async, instantiate_text_async, repeat_async};
use crate::vocabulary::words::{functions, modules};
use crate::vocabulary::{keys, words};
pub use data_dir::{
    DATA_DIR_VAR, DataHome, EDITOR_NAME, data_home, platform_data_dir, set_data_home,
    set_platform_data_dir, user_data_dir_named, user_data_dir_of,
};
use registry::{component_expects, component_schema, component_tags, component_types, warnings};
pub(crate) use scene_calls::instantiate_options;
use scene_calls::{
    attach_scripts, instantiate, instantiate_file, instantiate_text, keep_changes,
    patch_components, set_components, take_changes, to_table, to_toml,
};
use strings::{
    strings_locale, strings_locales, strings_right_to_left, strings_set_locale, strings_tr,
};

/// One engine operation, tagged with the module it belongs to.
pub struct EngineOp {
    pub module: &'static str,
    pub name: &'static str,
    /// What it does besides answering, for the script checker.
    pub effect: Effect,
    pub call: fn(&Engine, &[Value]) -> Result<Value>,
}

/// An `_async` twin: work off the frame, its answer an outside arrival.
const fn off_frame(
    module: &'static str,
    name: &'static str,
    call: fn(&Engine, &[Value]) -> Result<Value>,
) -> EngineOp {
    EngineOp {
        module,
        name,
        effect: Effect::External,
        call,
    }
}

/// The kernel's own calls, in four runs: the calls of the crates around the
/// kernel go between them, in the order the API has always listed them (the
/// `balaur` crate's `builtins`).
pub const KERNEL_OPS: [&[EngineOp]; 4] = [
    &[
        EngineOp {
            module: words::modules::TIME,
            name: words::functions::ELAPSED,
            effect: Effect::Reads,
            call: time,
        },
        EngineOp {
            module: words::modules::TIME,
            name: "delta",
            effect: Effect::Reads,
            call: delta,
        },
        EngineOp {
            module: words::modules::TIME,
            name: keys::TICK,
            effect: Effect::Reads,
            call: tick,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: "set_paused",
            effect: Effect::External,
            call: set_paused,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: words::functions::PAUSED,
            effect: Effect::Reads,
            call: paused,
        },
        EngineOp {
            module: words::modules::TIME,
            name: words::functions::SET_SCALE,
            effect: Effect::External,
            call: set_time_scale,
        },
        EngineOp {
            module: words::modules::TIME,
            name: words::functions::SCALE,
            effect: Effect::Reads,
            call: time_scale,
        },
        EngineOp {
            module: words::modules::TIME,
            name: "tick_hz",
            effect: Effect::Reads,
            call: tick_hz,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: words::functions::QUIT,
            effect: Effect::External,
            call: quit,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: words::functions::HOLD_QUIT,
            effect: Effect::External,
            call: hold_quit,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: "args",
            effect: Effect::Reads,
            call: args,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: words::functions::SET_CONTENT_ROOT,
            effect: Effect::External,
            call: engine_set_content_root,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: "environment",
            effect: Effect::Reads,
            call: environment,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: words::functions::RELOAD_SCRIPTS,
            effect: Effect::Calls,
            call: crate::file_api::reload_scripts,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: words::functions::WATCH,
            effect: Effect::External,
            call: crate::file_api::engine_watch,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: "user_data_directory",
            effect: Effect::Reads,
            call: user_data_dir,
        },
    ],
    &[
        EngineOp {
            module: words::modules::ENGINE,
            name: words::TARGET,
            effect: Effect::Reads,
            call: platform,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: words::functions::DEVICE_ID,
            effect: Effect::Reads,
            call: device_id,
        },
        EngineOp {
            module: words::modules::TIME,
            name: "unix_time",
            effect: Effect::Reads,
            call: unix_time,
        },
        EngineOp {
            module: words::modules::TIME,
            name: "utc_offset",
            effect: Effect::Reads,
            call: utc_offset,
        },
        EngineOp {
            module: words::modules::TIME,
            name: crate::facts::TIME_ZONE,
            effect: Effect::Reads,
            call: time_zone,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: "focused",
            effect: Effect::Reads,
            call: focused,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: "dark_mode",
            effect: Effect::Reads,
            call: dark_mode,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: crate::facts::PREFERS_REDUCED_MOTION,
            effect: Effect::Reads,
            call: prefers_reduced_motion,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::ROOT,
            effect: Effect::Reads,
            call: root,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "node_by_id",
            effect: Effect::Reads,
            call: node_by_id,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "with_component",
            effect: Effect::Reads,
            call: with_component,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::INSTANTIATE,
            effect: Effect::Calls,
            call: instantiate,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::INSTANTIATE_TEXT,
            effect: Effect::Calls,
            call: instantiate_text,
        },
        off_frame(
            modules::SCENE,
            functions::INSTANTIATE_TEXT_ASYNC,
            instantiate_text_async,
        ),
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::INSTANTIATE_FILE,
            effect: Effect::Calls,
            call: instantiate_file,
        },
        off_frame(
            modules::SCENE,
            functions::INSTANTIATE_FILE_ASYNC,
            instantiate_file_async,
        ),
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::SET_COMPONENTS,
            effect: Effect::Changes,
            call: set_components,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::PATCH_COMPONENTS,
            effect: Effect::Changes,
            call: patch_components,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::TO_TOML,
            effect: Effect::Reads,
            call: to_toml,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::TO_TABLE,
            effect: Effect::Reads,
            call: to_table,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::REPEAT,
            effect: Effect::Calls,
            call: crate::scene_repeat::scene_repeat,
        },
        off_frame(modules::SCENE, functions::REPEAT_ASYNC, repeat_async),
        EngineOp {
            module: words::modules::SCENE,
            name: "attach_scripts",
            effect: Effect::Calls,
            call: attach_scripts,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "keep_changes",
            effect: Effect::External,
            call: keep_changes,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "take_changes",
            effect: Effect::External,
            call: take_changes,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "component_types",
            effect: Effect::Reads,
            call: component_types,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "component_tags",
            effect: Effect::Reads,
            call: component_tags,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "component_expects",
            effect: Effect::Reads,
            call: component_expects,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "warnings",
            effect: Effect::Reads,
            call: warnings,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "component_schema",
            effect: Effect::Reads,
            call: component_schema,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "component_properties",
            effect: Effect::Reads,
            call: component_properties,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "switch",
            effect: Effect::Calls,
            call: crate::scene_api::scene_switch,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: words::CURRENT,
            effect: Effect::Reads,
            call: crate::scene_api::scene_current,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::PRELOAD,
            effect: Effect::External,
            call: crate::scene_api::scene_preload,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::PRELOADED,
            effect: Effect::Reads,
            call: crate::scene_api::scene_preloaded,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: words::functions::UNLOAD,
            effect: Effect::External,
            call: crate::scene_api::scene_unload,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "bindable_events",
            effect: Effect::Reads,
            call: crate::scene_api::bindable_events,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "binding_actions",
            effect: Effect::Reads,
            call: crate::scene_api::binding_actions,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "variable",
            effect: Effect::Reads,
            call: crate::scene_api::scene_variable,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "set_variable",
            effect: Effect::External,
            call: crate::scene_api::scene_set_variable,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "variables",
            effect: Effect::Reads,
            call: crate::scene_api::scene_variables,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: "timings",
            effect: Effect::Reads,
            call: timings,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: "memory",
            effect: Effect::Reads,
            call: memory,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: "frame_stats",
            effect: Effect::Reads,
            call: frame_stats,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: crate::outside::BOOT_PHASES,
            effect: Effect::Reads,
            call: boot_phases,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: crate::outside::DEVICE,
            effect: Effect::Reads,
            call: device,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: keys::BUILD,
            effect: Effect::Reads,
            call: build,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "node_count",
            effect: Effect::Reads,
            call: node_count,
        },
    ],
    &[
        EngineOp {
            module: words::modules::ENGINE,
            name: words::functions::USER_DATA_DIRECTORY_OF,
            effect: Effect::Reads,
            call: user_data_dir_of_project,
        },
        EngineOp {
            module: words::modules::REGEX,
            name: "matches",
            effect: Effect::Reads,
            call: regex_matches,
        },
        EngineOp {
            module: words::modules::REGEX,
            name: "search",
            effect: Effect::Reads,
            call: regex_search,
        },
        EngineOp {
            module: words::modules::REGEX,
            name: words::functions::SEARCH_ALL,
            effect: Effect::Reads,
            call: regex_search_all,
        },
        off_frame(
            modules::REGEX,
            functions::SEARCH_ALL_ASYNC,
            regex_search_all_async,
        ),
        EngineOp {
            module: words::modules::REGEX,
            name: words::functions::REPLACE,
            effect: Effect::Reads,
            call: regex_replace,
        },
        off_frame(
            modules::REGEX,
            functions::REPLACE_ASYNC,
            regex_replace_async,
        ),
        EngineOp {
            module: words::modules::REGEX,
            name: "split",
            effect: Effect::Reads,
            call: regex_split,
        },
        EngineOp {
            module: words::modules::REGEX,
            name: "escape",
            effect: Effect::Reads,
            call: regex_escape,
        },
        EngineOp {
            module: words::modules::STRINGS,
            name: "tr",
            effect: Effect::Reads,
            call: strings_tr,
        },
        EngineOp {
            module: words::modules::STRINGS,
            name: words::functions::LOCALE,
            effect: Effect::Reads,
            call: strings_locale,
        },
        EngineOp {
            module: words::modules::STRINGS,
            name: "set_locale",
            effect: Effect::Draws,
            call: strings_set_locale,
        },
        EngineOp {
            module: words::modules::STRINGS,
            name: "locales",
            effect: Effect::Reads,
            call: strings_locales,
        },
        EngineOp {
            module: words::modules::STRINGS,
            name: "system_locale",
            effect: Effect::Reads,
            call: strings_system_locale,
        },
        EngineOp {
            module: words::modules::STRINGS,
            name: "right_to_left",
            effect: Effect::Reads,
            call: strings_right_to_left,
        },
        EngineOp {
            module: words::modules::SCENE,
            name: "tagged",
            effect: Effect::Reads,
            call: scene_tagged,
        },
    ],
    &[
        EngineOp {
            module: words::modules::ASSETS,
            name: words::functions::LOAD,
            effect: Effect::External,
            call: assets_load,
        },
        EngineOp {
            module: words::modules::ASSETS,
            name: words::functions::EXISTS,
            effect: Effect::Reads,
            call: assets_exists,
        },
        EngineOp {
            module: words::modules::ASSETS,
            name: "reload",
            effect: Effect::Draws,
            call: assets_reload,
        },
        EngineOp {
            module: words::modules::ASSETS,
            name: "invalidate",
            effect: Effect::Draws,
            call: assets_invalidate,
        },
        EngineOp {
            module: words::modules::ASSETS,
            name: words::modules::SAVE,
            effect: Effect::External,
            call: assets_save,
        },
        EngineOp {
            module: words::modules::ASSETS,
            name: words::functions::DIRECTORY,
            effect: Effect::Reads,
            call: assets_directory,
        },
        EngineOp {
            module: words::modules::ASSETS,
            name: "schema",
            effect: Effect::Reads,
            call: assets_schema,
        },
        EngineOp {
            module: words::modules::ASSETS,
            name: "kind_of",
            effect: Effect::Reads,
            call: assets_kind_of,
        },
        EngineOp {
            module: words::modules::ASSETS,
            name: "types",
            effect: Effect::Reads,
            call: assets_types,
        },
        EngineOp {
            module: words::modules::ASSETS,
            name: words::functions::RENAME,
            effect: Effect::External,
            call: assets_rename,
        },
        EngineOp {
            module: words::modules::LOG,
            name: words::functions::INFO,
            effect: Effect::External,
            call: log_info,
        },
        EngineOp {
            module: words::modules::LOG,
            name: "warn",
            effect: Effect::External,
            call: log_warn,
        },
        EngineOp {
            module: words::modules::LOG,
            name: "error",
            effect: Effect::External,
            call: log_error,
        },
        EngineOp {
            module: words::modules::LOG,
            name: "print",
            effect: Effect::External,
            call: log_print,
        },
        EngineOp {
            module: words::modules::LOG,
            name: words::functions::CLEAR,
            effect: Effect::External,
            call: log_clear,
        },
        EngineOp {
            module: words::modules::LOG,
            name: "since",
            effect: Effect::Reads,
            call: log_since,
        },
        EngineOp {
            module: words::modules::LOG,
            name: "file",
            effect: Effect::Reads,
            call: log_file,
        },
        EngineOp {
            module: words::modules::RANDOM,
            name: "seed",
            effect: Effect::External,
            call: rng_seed,
        },
        EngineOp {
            module: words::modules::RANDOM,
            name: words::datatypes::FLOAT,
            effect: Effect::External,
            call: rng_random,
        },
        EngineOp {
            module: words::modules::RANDOM,
            name: "range",
            effect: Effect::External,
            call: rng_range,
        },
        EngineOp {
            module: words::modules::RANDOM,
            name: words::datatypes::INT,
            effect: Effect::External,
            call: rng_int,
        },
        EngineOp {
            module: words::modules::HASH,
            name: words::functions::SHA256_FILE,
            effect: Effect::Reads,
            call: hash_sha256_file,
        },
        off_frame(
            modules::HASH,
            functions::SHA256_FILE_ASYNC,
            hash_sha256_file_async,
        ),
        EngineOp {
            module: words::modules::HASH,
            name: words::functions::SHA256_TEXT,
            effect: Effect::Reads,
            call: hash_sha256_text,
        },
        off_frame(
            modules::HASH,
            functions::SHA256_TEXT_ASYNC,
            hash_sha256_text_async,
        ),
        EngineOp {
            module: words::modules::FS,
            name: words::functions::READ,
            effect: Effect::Reads,
            call: fs_read,
        },
        off_frame(modules::FS, functions::READ_ASYNC, fs_read_async),
        EngineOp {
            module: words::modules::FS,
            name: words::functions::WRITE,
            effect: Effect::External,
            call: fs_write,
        },
        off_frame(modules::FS, functions::WRITE_ASYNC, fs_write_async),
        EngineOp {
            module: words::modules::FS,
            name: words::functions::EXISTS,
            effect: Effect::Reads,
            call: fs_exists,
        },
        EngineOp {
            module: words::modules::FS,
            name: words::datatypes::LIST,
            effect: Effect::Reads,
            call: fs_list,
        },
        off_frame(modules::FS, functions::LIST_ASYNC, fs_list_async),
        EngineOp {
            module: words::modules::FS,
            name: words::functions::REMOVE,
            effect: Effect::External,
            call: fs_remove,
        },
        EngineOp {
            module: words::modules::FS,
            name: "create_directory",
            effect: Effect::External,
            call: fs_mkdir,
        },
        EngineOp {
            module: words::modules::FS,
            name: words::functions::RENAME,
            effect: Effect::External,
            call: fs_rename,
        },
        EngineOp {
            module: words::modules::FS,
            name: words::functions::COPY,
            effect: Effect::External,
            call: fs_copy,
        },
        off_frame(modules::FS, functions::COPY_ASYNC, fs_copy_async),
        EngineOp {
            module: words::modules::FS,
            name: "modified_time",
            effect: Effect::Reads,
            call: fs_mtime,
        },
        EngineOp {
            module: words::modules::FS,
            name: "size",
            effect: Effect::Reads,
            call: fs_size,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: "plugins",
            effect: Effect::Reads,
            call: loaded_plugins,
        },
        EngineOp {
            module: words::modules::ENGINE,
            name: "plugin_version",
            effect: Effect::Reads,
            call: plugin_version,
        },
        EngineOp {
            module: words::modules::TOML,
            name: words::functions::PARSE,
            effect: Effect::Reads,
            call: toml_parse,
        },
        off_frame(modules::TOML, functions::PARSE_ASYNC, toml_parse_async),
        EngineOp {
            module: words::modules::TOML,
            name: words::functions::ENCODE,
            effect: Effect::Reads,
            call: toml_encode,
        },
        off_frame(modules::TOML, functions::ENCODE_ASYNC, toml_encode_async),
        EngineOp {
            module: words::modules::TOML,
            name: words::functions::PATCH,
            effect: Effect::Reads,
            call: toml_patch,
        },
        off_frame(modules::TOML, functions::PATCH_ASYNC, toml_patch_async),
        EngineOp {
            module: words::modules::TOML,
            name: words::functions::READ,
            effect: Effect::Reads,
            call: toml_read,
        },
        off_frame(modules::TOML, functions::READ_ASYNC, toml_read_async),
        EngineOp {
            module: words::modules::TOML,
            name: words::functions::WRITE,
            effect: Effect::External,
            call: toml_write,
        },
        off_frame(modules::TOML, functions::WRITE_ASYNC, toml_write_async),
        EngineOp {
            module: words::modules::TOML,
            name: words::functions::PATCH_FILE,
            effect: Effect::External,
            call: toml_patch_file,
        },
        off_frame(
            modules::TOML,
            functions::PATCH_FILE_ASYNC,
            toml_patch_file_async,
        ),
        EngineOp {
            module: words::modules::JSON,
            name: words::functions::PARSE,
            effect: Effect::Reads,
            call: json_parse,
        },
        off_frame(modules::JSON, functions::PARSE_ASYNC, json_parse_async),
        EngineOp {
            module: words::modules::JSON,
            name: words::functions::PARSE_CHECKED,
            effect: Effect::Reads,
            call: json_parse_checked,
        },
        EngineOp {
            module: words::modules::JSON,
            name: words::functions::ENCODE,
            effect: Effect::Reads,
            call: json_encode,
        },
        off_frame(modules::JSON, functions::ENCODE_ASYNC, json_encode_async),
        EngineOp {
            module: words::modules::JSON,
            name: words::functions::READ,
            effect: Effect::Reads,
            call: json_read,
        },
        off_frame(modules::JSON, functions::READ_ASYNC, json_read_async),
        EngineOp {
            module: words::modules::JSON,
            name: words::functions::WRITE,
            effect: Effect::External,
            call: json_write,
        },
        off_frame(modules::JSON, functions::WRITE_ASYNC, json_write_async),
    ],
];

/// Part of the engine's script API, registered in order ([`App`]'s builtins).
///
/// [`App`]: crate::App
#[derive(Clone, Copy)]
pub enum ApiPart {
    /// Calls from a table, each into its module. A run of one module's calls
    /// fills that module, across tables too.
    Ops(&'static [EngineOp]),
    /// A whole module, filled by its installer.
    Module(&'static str, fn(&mut balaur_script::Module<Engine>)),
}

/// The kernel's script API, in its order.
#[must_use]
pub fn kernel_api() -> Vec<ApiPart> {
    let mut api: Vec<ApiPart> = KERNEL_OPS.iter().map(|ops| ApiPart::Ops(ops)).collect();
    api.extend(KERNEL_MODULES.iter().copied());
    api
}

/// The kernel's modules filled by an installer of their own, after its calls.
pub const KERNEL_MODULES: [ApiPart; 7] = [
    ApiPart::Module(words::datatypes::NODE, crate::node_api::install_node_api),
    ApiPart::Module(
        "dependency",
        crate::dependencies::api::install_dependencies_api,
    ),
    ApiPart::Module("replay", crate::replay_api::install_replay_api),
    ApiPart::Module("math", crate::math_api::install_math_api),
    ApiPart::Module("quat", crate::quat_api::install_quat_api),
    ApiPart::Module("settings", crate::settings_api::install_settings_api),
    ApiPart::Module("events", crate::events::install_events_api),
];

/// The `engine` calls only the editor's scripts reach: a tool's, never a game's.
const EDITOR_OPS: [&str; 4] = [
    words::functions::SET_CONTENT_ROOT,
    words::functions::RELOAD_SCRIPTS,
    words::functions::WATCH,
    words::functions::USER_DATA_DIRECTORY_OF,
];

/// Register every part of the engine's script API into the host, in order.
///
/// Called once when an app gains a script backend. A backend that gives its
/// node handle method syntax still walks `node_api::NODE_OPS` for the
/// sugar; this is what makes the operations reachable at all.
///
/// Takes `&Engine` rather than a `Module`: unlike every other
/// `install_*`, it creates the modules on the host itself instead of filling
/// one it was handed, because the operations it registers span several
/// modules.
pub fn install_engine_api(eng: &Engine, api: &[ApiPart]) -> Result<()> {
    let host = eng
        .script_host()
        .ok_or_else(|| anyhow!("no script backend is running"))?;
    let mut current: Option<(&str, balaur_script::Module<Engine>)> = None;
    for part in api {
        match part {
            ApiPart::Ops(ops) => {
                for d in *ops {
                    if d.module == words::modules::ENGINE && EDITOR_OPS.contains(&d.name) {
                        let mut m = host.module(d.module)?.editor_only();
                        m.function_raw(d.name, Box::new(d.call)).effect(d.effect);
                        continue;
                    }
                    let m = match &mut current {
                        Some((name, m)) if *name == d.module => m,
                        _ => {
                            let mut fresh = host.module(d.module)?;
                            document(d.module, &mut fresh);
                            current = Some((d.module, fresh));
                            &mut current.as_mut().expect("just assigned").1
                        }
                    };
                    let registered = m.function_raw(d.name, Box::new(d.call));
                    registered.effect(d.effect);
                    if d.name == words::functions::ROOT {
                        registered.live_result();
                    }
                }
            }
            ApiPart::Module(name, install) => {
                current = None;
                let mut m = host.module(name)?;
                install(&mut m);
            }
        }
    }
    Ok(())
}

/// The reference text for one module, added as that module is created.
///
/// One table spans nine modules, so this cannot sit beside a single
/// `install_*` the way every other subsystem's documentation does.
fn document(module: &str, m: &mut balaur_script::Module<Engine>) {
    match module {
        words::modules::ENGINE => crate::engine_docs::document_engine(m),
        words::modules::TIME => crate::engine_docs::document_time(m),
        words::modules::SCENE => crate::engine_docs::document_scene(m),
        words::modules::SKELETON => crate::engine_docs::document_skeleton(m),
        words::modules::ASSETS => crate::engine_docs::document_assets(m),
        words::modules::LOG => crate::engine_docs::document_log(m),
        words::modules::STRINGS => crate::engine_docs::document_strings(m),
        words::modules::REGEX => crate::engine_docs::document_regex(m),
        words::modules::RANDOM => crate::engine_docs::document_random(m),
        words::modules::FS => crate::engine_docs::document_fs(m),
        words::modules::TOML => crate::engine_docs::document_toml(m),
        words::modules::JSON => crate::engine_docs::document_json(m),
        words::modules::HASH => crate::engine_docs::document_hash(m),
        _ => {}
    }
}

/// Which plugins this build loaded, in load order.
///
/// A game shipped without `http` can say so rather than call into a module
/// that is not there.
fn loaded_plugins(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::List(
        crate::plugins::names(eng)
            .into_iter()
            .map(Value::text)
            .collect(),
    ))
}

fn plugin_version(eng: &Engine, args: &[Value]) -> Result<Value> {
    let name = text(args, 0)?;
    Ok(crate::plugins::loaded(eng)
        .into_iter()
        .find(|p| p.name == name)
        .map_or(Value::Nil, |p| Value::Str(p.version)))
}

fn time(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Num(eng.time()))
}

fn delta(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Num(f64::from(eng.delta())))
}

/// Which frame this is. What simulation code should branch on instead of
/// wall-clock: an exact integer, where `time` is an accumulated float.
///
/// An integer, so `tick() % 60` is a whole number against a whole number:
/// a script never mixes the two, and a float here made every such test an error.
fn tick(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Int(i64::try_from(eng.tick()).unwrap_or(i64::MAX)))
}

fn set_paused(eng: &Engine, args: &[Value]) -> Result<Value> {
    let Some(Value::Bool(on)) = args.first() else {
        return Err(anyhow!("set_paused takes true or false"));
    };
    eng.set_paused(*on);
    Ok(Value::Nil)
}

fn paused(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Bool(eng.paused()))
}

fn set_time_scale(eng: &Engine, args: &[Value]) -> Result<Value> {
    let scale = match args.first() {
        Some(Value::Num(n)) => *n as f32,
        Some(Value::Int(n)) => *n as f32,
        _ => return Err(anyhow!("set_time_scale takes a number")),
    };
    if scale < 0.0 {
        return Err(anyhow!("a time scale runs forwards; {scale} is negative"));
    }
    eng.set_time_scale(scale);
    Ok(Value::Nil)
}

fn time_scale(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Num(f64::from(eng.time_scale())))
}

fn tick_hz(_: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Int(i64::from(crate::tick_hz())))
}

fn hold_quit(eng: &Engine, _: &[Value]) -> Result<Value> {
    eng.hold_quit();
    Ok(Value::Nil)
}

fn quit(eng: &Engine, args: &[Value]) -> Result<Value> {
    match args.first() {
        Some(Value::Int(code)) => eng.request_quit_with(i32::try_from(*code).unwrap_or(1)),
        _ => eng.request_quit(),
    }
    Ok(Value::Nil)
}

fn args(eng: &Engine, _: &[Value]) -> Result<Value> {
    let list = eng
        .try_resource::<crate::app::ScriptArgs>()
        // copy: the script gets its own arguments.
        .map(|a| a.borrow().0.clone())
        .unwrap_or_default();
    Ok(Value::List(list.into_iter().map(Value::text).collect()))
}

/// A writable per-user directory for saves and settings, created on first
/// call: `<platform data dir>/balaur/<project name>`, Application Support on
/// macOS and iOS, AppData on Windows, XDG data on Linux, the app's internal
/// storage on Android. A platform with none falls back to `user_data/` inside
/// the project root. The project directory itself is deliberately not the
/// default: a shipped game may live somewhere read-only.
///
/// A host may point it at another project's: the editor answers a game it
/// plays with the game's own folder, so both runs share saves and a device id.
///
/// A recording keeps the answer and its replay answers the same, so a replay
/// run from another folder sees the path the recorded run saw.
fn user_data_dir(eng: &Engine, _: &[Value]) -> Result<Value> {
    let dir = user_data_directory(eng);
    crate::files::backend(eng).mkdir(&dir)?;
    Ok(Value::Str(dir.to_string_lossy().into_owned()))
}

/// What `engine::user_data_directory()` answers, a replay's recorded one
/// included: where a run keeps what its scripts see it keep, its log too.
pub fn user_data_directory(eng: &Engine) -> std::path::PathBuf {
    let own = data_home(eng);
    crate::outside::data_directory(eng, || own.to_string_lossy().into_owned()).into()
}

fn root(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Node(crate::node_id_of(eng.root()).0))
}

/// The node carrying a stable id: what a scene file declared, or what
/// `ids::mint` gave one a script spawned.
///
/// The second argument bounds the search, which is what a tool holding two
/// trees at once needs: the editor's own nodes carry ids too, and a game's
/// scene must not resolve against them.
fn node_by_id(eng: &Engine, args: &[Value]) -> Result<Value> {
    let under = optional_node(args, 1)?.unwrap_or_else(|| eng.root());
    let world = eng.world();
    Ok(crate::ids::find(&world, under, text(args, 0)?)
        .map_or(Value::Nil, |e| Value::Node(crate::node_id_of(e).0)))
}

/// Every node carrying a component, in tree order: a plugin's too, since
/// presence is the registry's bit and no type this crate would have to know.
fn with_component(eng: &Engine, args: &[Value]) -> Result<Value> {
    let name = text(args, 0)?;
    let world = eng.world();
    let mut out = Vec::new();
    let mut stack = vec![eng.root()];
    while let Some(at) = stack.pop() {
        if crate::components::has(eng, at, name) {
            out.push(Value::Node(crate::node_id_of(at).0));
        }
        if let Ok(children) = world.get::<&crate::scene::Children>(at) {
            // Pushed in reverse so the stack pops them in declaration order.
            for child in children.0.iter().rev() {
                stack.push(*child);
            }
        }
    }
    Ok(Value::List(out))
}

fn engine_set_content_root(eng: &Engine, args: &[Value]) -> Result<Value> {
    crate::project::set_content_root(eng, text(args, 0)?);
    Ok(Value::Nil)
}

fn user_data_dir_of_project(eng: &Engine, args: &[Value]) -> Result<Value> {
    let dir = user_data_dir_named(eng, text(args, 0)?);
    Ok(Value::Str(dir.to_string_lossy().into_owned()))
}

/// `engine.timings()`: what the last frame cost.
///
/// Presentation, like `time::elapsed()`: reading it from `fixed_update` would
/// branch the simulation on wall time, which no two machines agree about.
fn timings(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(crate::timings::table(eng))
}

fn memory(_eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(crate::timings::memory_table())
}

fn frame_stats(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(crate::frame_stats::take(eng))
}

/// A recording keeps the answer and its replay answers the same.
fn boot_phases(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(crate::outside::boot_phases(eng, crate::timings::boot_table))
}

/// A recording keeps the answer and its replay answers the same.
fn device(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(crate::outside::device(eng, crate::hardware::table))
}

fn build(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(crate::build_info::table(eng))
}

fn node_count(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Int(i64::from(eng.world().len())))
}

/// The whole property table a scene key's value stands for.
///
/// A scene file may write a component as a partial table or in full, and
/// both mean the same component. A
/// tool comparing what two files said therefore cannot compare the text: it
/// has to compare what the engine would make of it, which is this.
fn component_properties(eng: &Engine, args: &[Value]) -> Result<Value> {
    let name = text(args, 0)?;
    let registry = eng.resource::<crate::components::ComponentRegistry>();
    let schema = match registry.borrow().def(name) {
        Some(def) => def.schema.clone(),
        None => return Ok(Value::Nil),
    };
    let params = match args.get(1) {
        None | Some(Value::Nil) => None,
        Some(value) => Some(crate::node_api::to_toml_in(eng, value)?),
    };
    crate::components::refuse_unknown_keys(eng, name, params.as_ref())?;
    let full = crate::components::properties(eng, &schema, params.as_ref())?;
    Ok(crate::node_api::from_toml_owned(full))
}

/// An asset's definition table, from any of the three reference forms.
///
/// A script gets the data, not the engine's parsed object: a table is what a
/// script can read, edit and hand to `toml.encode`. The parsed side belongs to
/// the plugin that registered the type.
pub(crate) fn number(args: &[Value], i: usize) -> Result<f64> {
    match args.get(i) {
        Some(Value::Num(n)) => Ok(*n),
        Some(Value::Int(n)) => Ok(*n as f64),
        other => Err(anyhow!("argument {i} should be a number, got {other:?}")),
    }
}

pub(crate) fn integer(args: &[Value], i: usize) -> Result<i64> {
    match args.get(i) {
        Some(Value::Int(n)) => Ok(*n),
        Some(Value::Num(n)) => Ok(*n as i64),
        other => Err(anyhow!("argument {i} should be a number, got {other:?}")),
    }
}

/// Argument `i` as a string, or an error naming its place.
pub fn text(args: &[Value], i: usize) -> Result<&str> {
    match args.get(i) {
        Some(Value::Str(s)) => Ok(s),
        other => Err(anyhow!("argument {i} should be a string, got {other:?}")),
    }
}

/// Argument `i` as a node, `None` where it is nil or missing.
pub fn optional_node(args: &[Value], i: usize) -> Result<Option<hecs::Entity>> {
    match args.get(i) {
        None | Some(Value::Nil) => Ok(None),
        Some(Value::Node(id)) => Ok(Some(crate::entity_of(balaur_script::NodeId(*id))?)),
        other => Err(anyhow!("argument {i} should be a node, got {other:?}")),
    }
}
