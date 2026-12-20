//! The engine-level script modules, declared once for every language.
//!
//! `engine` is the clock, argv and quit; `scene` is the tree, spawning and
//! instancing. Same shape as `node_api`: a list of function pointers a backend
//! registers, so a new language inherits them.

// Every declaration shares one signature so they can sit in a table of
// function pointers; several of them have nothing to fail at.
#![allow(clippy::unnecessary_wraps)]

use anyhow::{Result, anyhow};
use balaur_script::Effect::{self, Calls, Changes, Draws, External, Reads};
use balaur_script::Value;

use crate::batteries_api::{
    assets_directory, assets_exists, assets_invalidate, assets_kind_of, assets_load, assets_reload,
    assets_rename, assets_save, assets_schema, assets_types, dark_mode, device_id, environment,
    focused, hash_sha256_file, hash_sha256_file_async, hash_sha256_text, hash_sha256_text_async,
    log_clear, log_error, log_file, log_info, log_print, log_since, log_warn, platform,
    prefers_reduced_motion, rng_int, rng_random, rng_range, rng_seed, scene_tagged,
    strings_system_locale, time_zone, unix_time, utc_offset,
};
use crate::calendar::{time_date, time_from_date, time_from_iso, time_iso, time_utc_date};
use crate::engine::Engine;
use crate::file_api::{
    fs_copy, fs_copy_async, fs_exists, fs_list, fs_list_async, fs_mkdir, fs_mtime, fs_read,
    fs_read_async, fs_read_bytes, fs_read_bytes_async, fs_remove, fs_rename, fs_size, fs_write,
    fs_write_async, fs_write_bytes, fs_write_bytes_async, json_encode, json_encode_async,
    json_parse, json_parse_async, json_parse_checked, json_read, json_read_async, json_write,
    json_write_async, toml_encode, toml_encode_async, toml_parse, toml_parse_async, toml_patch,
    toml_patch_async, toml_patch_file, toml_patch_file_async, toml_read, toml_read_async,
    toml_write, toml_write_async,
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
mod install;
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
pub use install::install_engine_api;
use registry::{component_expects, component_schema, component_tags, component_types, warnings};
pub(crate) use scene_calls::instantiate_options;
use scene_calls::{
    attach_scripts, instantiate, instantiate_file, instantiate_text, keep_changes,
    patch_components, set_components, take_changes, to_table, to_toml, try_patch_components,
};
use strings::{
    strings_date, strings_locale, strings_locales, strings_number, strings_percent,
    strings_right_to_left, strings_set_locale, strings_tr,
};

/// One engine operation, tagged with the module it belongs to.
pub struct EngineOp {
    pub module: &'static str,
    pub name: &'static str,
    /// What it does besides answering, for the script checker.
    pub effect: Effect,
    pub call: OpCall,
}

/// How an operation takes its arguments.
#[derive(Clone, Copy)]
pub enum OpCall {
    /// Each argument built as a value first.
    Values(fn(&Engine, &[Value]) -> Result<Value>),
    /// Each read as the call asks: a list walked where the script holds it.
    Args(fn(&Engine, &mut dyn balaur_script::Args) -> Result<Value>),
}

impl EngineOp {
    /// The operation added to `m` as a script function.
    pub fn register<'m>(
        &self,
        m: &'m mut balaur_script::Module<Engine>,
    ) -> balaur_script::Registered<'m, 'static, Engine> {
        let registered = match self.call {
            OpCall::Values(call) => m.function_raw(self.name, Box::new(call)),
            OpCall::Args(call) => m.function_typed(self.name, Box::new(call)),
        };
        registered.effect(self.effect);
        registered
    }

    /// The operation run on values already built, as a test calls it.
    pub fn run(&self, eng: &Engine, args: &[Value]) -> Result<Value> {
        match self.call {
            OpCall::Values(call) => call(eng, args),
            OpCall::Args(call) => call(eng, &mut balaur_script::Values(args)),
        }
    }
}

/// An `_async` twin: work off the frame, its answer an outside arrival.
const fn op(
    module: &'static str,
    name: &'static str,
    effect: Effect,
    call: fn(&Engine, &[Value]) -> Result<Value>,
) -> EngineOp {
    EngineOp {
        module,
        name,
        effect,
        call: OpCall::Values(call),
    }
}

const fn off_frame(
    module: &'static str,
    name: &'static str,
    call: fn(&Engine, &[Value]) -> Result<Value>,
) -> EngineOp {
    op(module, name, Effect::External, call)
}

/// The kernel's own calls, in four runs: the calls of the crates around the
/// kernel go between them, in the order the API has always listed them (the
/// `balaur` crate's `builtins`).
pub const KERNEL_OPS: [&[EngineOp]; 4] = [
    &[
        op(modules::TIME, functions::ELAPSED, Reads, time),
        op(modules::TIME, "delta", Reads, delta),
        op(modules::TIME, keys::TICK, Reads, tick),
        op(modules::ENGINE, "set_paused", External, set_paused),
        op(modules::ENGINE, functions::PAUSED, Reads, paused),
        op(
            modules::TIME,
            functions::SET_SCALE,
            External,
            set_time_scale,
        ),
        op(modules::TIME, functions::SCALE, Reads, time_scale),
        op(modules::TIME, "tick_hz", Reads, tick_hz),
        op(modules::ENGINE, functions::QUIT, External, quit),
        op(modules::ENGINE, functions::HOLD_QUIT, External, hold_quit),
        op(modules::ENGINE, "args", Reads, args),
        op(
            modules::ENGINE,
            functions::SET_CONTENT_ROOT,
            External,
            engine_set_content_root,
        ),
        op(modules::ENGINE, "environment", Reads, environment),
        op(
            modules::ENGINE,
            functions::RELOAD_SCRIPTS,
            Calls,
            crate::file_api::reload_scripts,
        ),
        op(
            modules::ENGINE,
            functions::WATCH,
            External,
            crate::file_api::engine_watch,
        ),
        op(modules::ENGINE, "user_data_directory", Reads, user_data_dir),
    ],
    &[
        op(modules::ENGINE, words::TARGET, Reads, platform),
        op(modules::ENGINE, functions::DEVICE_ID, Reads, device_id),
        op(modules::TIME, "unix_time", Reads, unix_time),
        op(modules::TIME, "utc_offset", Reads, utc_offset),
        op(modules::TIME, crate::facts::TIME_ZONE, Reads, time_zone),
        op(modules::TIME, functions::DATE, Reads, time_date),
        op(modules::TIME, functions::UTC_DATE, Reads, time_utc_date),
        op(modules::TIME, functions::FROM_DATE, Reads, time_from_date),
        op(modules::TIME, functions::ISO, Reads, time_iso),
        op(modules::TIME, functions::FROM_ISO, Reads, time_from_iso),
        op(modules::ENGINE, "focused", Reads, focused),
        op(modules::ENGINE, "dark_mode", Reads, dark_mode),
        op(
            modules::ENGINE,
            crate::facts::PREFERS_REDUCED_MOTION,
            Reads,
            prefers_reduced_motion,
        ),
        op(modules::SCENE, functions::ROOT, Reads, root),
        op(modules::SCENE, "node_by_id", Reads, node_by_id),
        op(modules::SCENE, "with_component", Reads, with_component),
        op(modules::SCENE, functions::INSTANTIATE, Calls, instantiate),
        op(
            modules::SCENE,
            functions::INSTANTIATE_TEXT,
            Calls,
            instantiate_text,
        ),
        off_frame(
            modules::SCENE,
            functions::INSTANTIATE_TEXT_ASYNC,
            instantiate_text_async,
        ),
        op(
            modules::SCENE,
            functions::INSTANTIATE_FILE,
            Calls,
            instantiate_file,
        ),
        off_frame(
            modules::SCENE,
            functions::INSTANTIATE_FILE_ASYNC,
            instantiate_file_async,
        ),
        op(
            modules::SCENE,
            functions::SET_COMPONENTS,
            Changes,
            set_components,
        ),
        op(
            modules::SCENE,
            functions::PATCH_COMPONENTS,
            Changes,
            patch_components,
        ),
        op(
            modules::SCENE,
            functions::TRY_PATCH_COMPONENTS,
            Changes,
            try_patch_components,
        ),
        op(modules::SCENE, functions::TO_TOML, Reads, to_toml),
        op(modules::SCENE, functions::TO_TABLE, Reads, to_table),
        op(
            modules::SCENE,
            functions::REPEAT,
            Calls,
            crate::scene_repeat::scene_repeat,
        ),
        off_frame(modules::SCENE, functions::REPEAT_ASYNC, repeat_async),
        op(modules::SCENE, "attach_scripts", Calls, attach_scripts),
        op(modules::SCENE, "keep_changes", External, keep_changes),
        op(modules::SCENE, "take_changes", External, take_changes),
        op(modules::SCENE, "component_types", Reads, component_types),
        op(modules::SCENE, "component_tags", Reads, component_tags),
        op(
            modules::SCENE,
            "component_expects",
            Reads,
            component_expects,
        ),
        op(modules::SCENE, "warnings", Reads, warnings),
        op(modules::SCENE, "component_schema", Reads, component_schema),
        op(
            modules::SCENE,
            "component_properties",
            Reads,
            component_properties,
        ),
        op(
            modules::SCENE,
            "switch",
            Calls,
            crate::scene_api::scene_switch,
        ),
        op(
            modules::SCENE,
            words::CURRENT,
            Reads,
            crate::scene_api::scene_current,
        ),
        op(
            modules::SCENE,
            functions::PRELOAD,
            External,
            crate::scene_api::scene_preload,
        ),
        op(
            modules::SCENE,
            functions::PRELOADED,
            Reads,
            crate::scene_api::scene_preloaded,
        ),
        op(
            modules::SCENE,
            functions::UNLOAD,
            External,
            crate::scene_api::scene_unload,
        ),
        op(
            modules::SCENE,
            "bindable_events",
            Reads,
            crate::scene_api::bindable_events,
        ),
        op(
            modules::SCENE,
            "binding_actions",
            Reads,
            crate::scene_api::binding_actions,
        ),
        op(
            modules::SCENE,
            "variable",
            Reads,
            crate::scene_api::scene_variable,
        ),
        op(
            modules::SCENE,
            "set_variable",
            External,
            crate::scene_api::scene_set_variable,
        ),
        op(
            modules::SCENE,
            "variables",
            Reads,
            crate::scene_api::scene_variables,
        ),
        op(modules::ENGINE, "timings", Reads, timings),
        op(modules::ENGINE, "memory", Reads, memory),
        op(modules::ENGINE, "frame_stats", Reads, frame_stats),
        op(modules::ENGINE, "frame_cost", Reads, frame_cost),
        op(modules::ENGINE, "frame_wall", Reads, frame_wall),
        op(
            modules::ENGINE,
            crate::outside::BOOT_PHASES,
            Reads,
            boot_phases,
        ),
        op(modules::ENGINE, crate::outside::DEVICE, Reads, device),
        op(modules::ENGINE, keys::BUILD, Reads, build),
        op(modules::SCENE, "node_count", Reads, node_count),
    ],
    &[
        op(
            modules::ENGINE,
            functions::USER_DATA_DIRECTORY_OF,
            Reads,
            user_data_dir_of_project,
        ),
        op(modules::REGEX, "matches", Reads, regex_matches),
        op(modules::REGEX, "search", Reads, regex_search),
        op(
            modules::REGEX,
            functions::SEARCH_ALL,
            Reads,
            regex_search_all,
        ),
        off_frame(
            modules::REGEX,
            functions::SEARCH_ALL_ASYNC,
            regex_search_all_async,
        ),
        op(modules::REGEX, functions::REPLACE, Reads, regex_replace),
        off_frame(
            modules::REGEX,
            functions::REPLACE_ASYNC,
            regex_replace_async,
        ),
        op(modules::REGEX, "split", Reads, regex_split),
        op(modules::REGEX, "escape", Reads, regex_escape),
        op(modules::STRINGS, "tr", Reads, strings_tr),
        op(modules::STRINGS, functions::LOCALE, Reads, strings_locale),
        op(modules::STRINGS, "set_locale", Draws, strings_set_locale),
        op(modules::STRINGS, "locales", Reads, strings_locales),
        op(modules::STRINGS, "number", Reads, strings_number),
        op(modules::STRINGS, "percent", Reads, strings_percent),
        op(modules::STRINGS, "date", Reads, strings_date),
        op(
            modules::STRINGS,
            "system_locale",
            Reads,
            strings_system_locale,
        ),
        op(
            modules::STRINGS,
            "right_to_left",
            Reads,
            strings_right_to_left,
        ),
        op(modules::SCENE, "tagged", Reads, scene_tagged),
    ],
    &[
        op(modules::ASSETS, functions::LOAD, External, assets_load),
        op(modules::ASSETS, functions::EXISTS, Reads, assets_exists),
        op(modules::ASSETS, "reload", Draws, assets_reload),
        op(modules::ASSETS, "invalidate", Draws, assets_invalidate),
        op(modules::ASSETS, modules::SAVE, External, assets_save),
        op(
            modules::ASSETS,
            functions::DIRECTORY,
            Reads,
            assets_directory,
        ),
        op(modules::ASSETS, "schema", Reads, assets_schema),
        op(modules::ASSETS, "kind_of", Reads, assets_kind_of),
        op(modules::ASSETS, "types", Reads, assets_types),
        op(modules::ASSETS, functions::RENAME, External, assets_rename),
        op(modules::LOG, functions::INFO, External, log_info),
        op(modules::LOG, "warn", External, log_warn),
        op(modules::LOG, "error", External, log_error),
        op(modules::LOG, "print", External, log_print),
        op(modules::LOG, functions::CLEAR, External, log_clear),
        op(modules::LOG, "since", Reads, log_since),
        op(modules::LOG, "file", Reads, log_file),
        op(modules::RANDOM, "seed", External, rng_seed),
        op(
            modules::RANDOM,
            words::datatypes::FLOAT,
            External,
            rng_random,
        ),
        op(modules::RANDOM, "range", External, rng_range),
        op(modules::RANDOM, words::datatypes::INT, External, rng_int),
        op(
            modules::HASH,
            functions::SHA256_FILE,
            Reads,
            hash_sha256_file,
        ),
        off_frame(
            modules::HASH,
            functions::SHA256_FILE_ASYNC,
            hash_sha256_file_async,
        ),
        op(
            modules::HASH,
            functions::SHA256_TEXT,
            Reads,
            hash_sha256_text,
        ),
        off_frame(
            modules::HASH,
            functions::SHA256_TEXT_ASYNC,
            hash_sha256_text_async,
        ),
        op(modules::FS, functions::READ, Reads, fs_read),
        off_frame(modules::FS, functions::READ_ASYNC, fs_read_async),
        op(modules::FS, functions::WRITE, External, fs_write),
        off_frame(modules::FS, functions::WRITE_ASYNC, fs_write_async),
        op(modules::FS, functions::READ_BYTES, Reads, fs_read_bytes),
        off_frame(
            modules::FS,
            functions::READ_BYTES_ASYNC,
            fs_read_bytes_async,
        ),
        op(
            modules::FS,
            functions::WRITE_BYTES,
            External,
            fs_write_bytes,
        ),
        off_frame(
            modules::FS,
            functions::WRITE_BYTES_ASYNC,
            fs_write_bytes_async,
        ),
        op(modules::FS, functions::EXISTS, Reads, fs_exists),
        op(modules::FS, words::datatypes::LIST, Reads, fs_list),
        off_frame(modules::FS, functions::LIST_ASYNC, fs_list_async),
        op(modules::FS, functions::REMOVE, External, fs_remove),
        op(modules::FS, "create_directory", External, fs_mkdir),
        op(modules::FS, functions::RENAME, External, fs_rename),
        op(modules::FS, functions::COPY, External, fs_copy),
        off_frame(modules::FS, functions::COPY_ASYNC, fs_copy_async),
        op(modules::FS, "modified_time", Reads, fs_mtime),
        op(modules::FS, "size", Reads, fs_size),
        op(modules::ENGINE, "plugins", Reads, loaded_plugins),
        op(modules::ENGINE, "plugin_version", Reads, plugin_version),
        op(modules::TOML, functions::PARSE, Reads, toml_parse),
        off_frame(modules::TOML, functions::PARSE_ASYNC, toml_parse_async),
        op(modules::TOML, functions::ENCODE, Reads, toml_encode),
        off_frame(modules::TOML, functions::ENCODE_ASYNC, toml_encode_async),
        op(modules::TOML, functions::PATCH, Reads, toml_patch),
        off_frame(modules::TOML, functions::PATCH_ASYNC, toml_patch_async),
        op(modules::TOML, functions::READ, Reads, toml_read),
        off_frame(modules::TOML, functions::READ_ASYNC, toml_read_async),
        op(modules::TOML, functions::WRITE, External, toml_write),
        off_frame(modules::TOML, functions::WRITE_ASYNC, toml_write_async),
        op(
            modules::TOML,
            functions::PATCH_FILE,
            External,
            toml_patch_file,
        ),
        off_frame(
            modules::TOML,
            functions::PATCH_FILE_ASYNC,
            toml_patch_file_async,
        ),
        op(modules::JSON, functions::PARSE, Reads, json_parse),
        off_frame(modules::JSON, functions::PARSE_ASYNC, json_parse_async),
        op(
            modules::JSON,
            functions::PARSE_CHECKED,
            Reads,
            json_parse_checked,
        ),
        EngineOp {
            module: modules::JSON,
            name: functions::ENCODE,
            effect: Reads,
            call: OpCall::Args(json_encode),
        },
        off_frame(modules::JSON, functions::ENCODE_ASYNC, json_encode_async),
        op(modules::JSON, functions::READ, Reads, json_read),
        off_frame(modules::JSON, functions::READ_ASYNC, json_read_async),
        op(modules::JSON, functions::WRITE, External, json_write),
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
pub const KERNEL_MODULES: [ApiPart; 8] = [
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
    ApiPart::Module(words::PACKS, crate::packs::install_packs_api),
];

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

fn frame_cost(eng: &Engine, _: &[Value]) -> Result<Value> {
    if eng
        .try_resource::<crate::frame_stats::FrameStats>()
        .is_none()
    {
        return Ok(Value::Nil);
    }
    Ok(Value::Num(crate::frame_stats::last(eng).as_secs_f64()))
}

fn frame_wall(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Num(crate::timings::wall(eng).as_secs_f64()))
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
