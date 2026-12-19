use anyhow::Result;
use balaur_core::components::ComponentDef;
use balaur_core::{App, Engine, Stage};

/// What a plugin may do to the engine while registering.
///
/// Mostly free of trait objects and generics: an out-of-process extension
/// will one day reach these operations across a C ABI, and a `fn` pointer
/// crosses that boundary where an `impl Trait` cannot. A system is the
/// exception: generic, so it is named by its function's path, which is what
/// other systems order themselves by; the C path will take a name beside the
/// pointer.
pub struct Registry<'a> {
    app: &'a mut App,
    plugin: String,
}

impl<'a> Registry<'a> {
    pub(crate) fn new(app: &'a mut App, plugin: &str) -> Self {
        Self {
            app,
            plugin: plugin.to_string(),
        }
    }

    /// The plugin currently registering, for diagnostics.
    #[must_use]
    pub fn plugin(&self) -> &str {
        &self.plugin
    }

    /// State the engine owns and every system can reach.
    ///
    /// Generic here because a Rust module has a Rust type; the C path will take
    /// a type id and an opaque pointer instead, which is why nothing else in
    /// this API is generic.
    pub fn insert_resource<T: 'static>(&mut self, value: T) {
        self.app.engine.insert_resource(value);
    }

    /// A system in `stage`, named by its function (the path a `fn` item
    /// has), so another can order itself by that name.
    pub fn add_system<F: FnMut(&Engine, f32) + 'static>(&mut self, stage: Stage, frame_system: F) {
        self.app.add_system(stage, frame_system);
    }

    /// A typed system: a function of
    /// [`SystemParam`](balaur_core::system_param::SystemParam)s, named by its
    /// path.
    pub fn add_typed<M, F: balaur_core::system_param::TypedSystem<M>>(
        &mut self,
        stage: Stage,
        system: F,
    ) {
        self.app.add_typed(stage, system);
    }

    /// A system with a name, sets, an order and conditions.
    pub fn add_scheduled(&mut self, stage: Stage, system: balaur_core::schedule::System) {
        self.app.add_scheduled(stage, system);
    }

    /// Give set `name` in `stage` an order and conditions.
    pub fn configure_set(&mut self, stage: Stage, name: &str, set: balaur_core::schedule::Set) {
        self.app.configure_set(stage, name, set);
    }

    /// What this plugin receives from outside the simulation, for recording
    /// and replay.
    ///
    /// `fn` pointers rather than closures: this API has to survive a C ABI.
    pub fn add_replay_source(
        &mut self,
        name: &str,
        capture: fn(&Engine) -> serde_json::Value,
        restore: fn(&Engine, &serde_json::Value),
    ) {
        self.app.add_replay_source(name, capture, restore);
    }

    /// A derived component, everything about it read from its derive.
    pub fn add_component<C: balaur_core::components::derived::Component>(&mut self) {
        self.app.add_component::<C>();
    }

    /// A named component with a schema, reachable from scene files and scripts.
    ///
    /// Takes `&mut self` rather than `&mut App`: a plugin registering through
    /// a dylib has a `Registry` and never sees the `App` behind it.
    pub fn register_component(&mut self, name: &str, def: ComponentDef) {
        self.app.register_component(name, def);
    }

    /// Let component `name` take the keys `accepts` answers for beside the
    /// ones its schema declares; every other key is refused.
    pub fn accept_keys(&mut self, name: &str, accepts: balaur_core::components::AcceptsFn) {
        self.app.accept_keys(name, accepts);
    }

    /// The binding group this plugin declares its script functions into.
    ///
    /// # Errors
    /// If the script backend refuses the module name.
    pub fn script_module(&mut self, name: &str) -> Result<balaur_script::Module<Engine>> {
        self.app.script_module(name)
    }

    /// A parser for one asset type, and the directory it is read from.
    ///
    /// Takes `&mut self` rather than `&mut App`, and a `fn` pointer rather
    /// than a closure: a parser that captures nothing is all an asset type
    /// needs, and it is what can cross a C ABI.
    pub fn register_asset_type(
        &mut self,
        name: &str,
        directory: &str,
        doc: &'static str,
        parse: fn(&toml::Value) -> Result<std::rc::Rc<dyn std::any::Any>>,
    ) {
        self.app.register_asset_type(name, directory, doc, parse);
    }

    /// An asset type with no schema whose closed keys `check` refuses
    /// (`App::register_checked_asset`).
    pub fn register_checked_asset(
        &mut self,
        name: &str,
        directory: &str,
        doc: &'static str,
        check: balaur_core::assets::AssetCheckFn,
        parse: fn(&toml::Value) -> Result<std::rc::Rc<dyn std::any::Any>>,
    ) {
        self.app
            .register_checked_asset(name, directory, doc, check, parse);
    }

    /// An asset type whose definition is a record of `schema`'s properties,
    /// drawn and filled in as a component's are (`App::register_record_asset`).
    pub fn register_record_asset(
        &mut self,
        name: &str,
        directory: &str,
        doc: &'static str,
        schema: std::rc::Rc<balaur_core::components::Schema>,
        parse: fn(&toml::Value) -> Result<std::rc::Rc<dyn std::any::Any>>,
    ) {
        self.app
            .register_record_asset(name, directory, doc, schema, parse);
    }

    /// What this plugin loads rather than simulates, restored once before the
    /// first tick: bindings, a locale, an audio mix.
    ///
    /// The twin of [`Registry::add_replay_source`], for state a recording
    /// carries in its header instead of per tick.
    pub fn add_replay_setup(
        &mut self,
        name: &str,
        capture: fn(&Engine) -> serde_json::Value,
        restore: fn(&Engine, &serde_json::Value),
    ) {
        self.app.add_replay_setup(name, capture, restore);
    }

    /// A whole resource as this plugin's replay source, serialised as it is.
    ///
    /// Generic, so Rust-only, for the same reason
    /// [`Registry::insert_resource`] is: the C path names a type by id.
    pub fn add_replay_resource<T>(&mut self, name: &str)
    where
        T: serde::Serialize + serde::de::DeserializeOwned + 'static,
    {
        self.app.add_replay_resource::<T>(name);
    }

    /// What this plugin contributes to a tick's digest, for spotting a
    /// desync in the subsystem that owns the state.
    pub fn add_digest_source(
        &mut self,
        name: &str,
        source: fn(&Engine, &mut Vec<balaur_core::digest::Entry>),
    ) {
        self.app.add_digest_source(name, source);
    }

    /// [`Registry::add_digest_source`] for state this machine keeps on its
    /// own frames: a replay and a trace compare it, the machines of a match
    /// do not.
    pub fn add_run_digest_source(
        &mut self,
        name: &str,
        source: fn(&Engine, &mut Vec<balaur_core::digest::Entry>),
    ) {
        self.app.add_run_digest_source(name, source);
    }

    /// What this plugin saves and restores when a session rolls back.
    pub fn add_snapshot_source(
        &mut self,
        name: &str,
        save: fn(&Engine) -> serde_json::Value,
        load: fn(&Engine, &serde_json::Value),
    ) {
        self.app.add_snapshot_source(name, save, load);
    }

    /// What `[plugins]` in `project.toml` handed this plugin, if anything.
    ///
    /// Keyed by the registering plugin's own name, so a plugin cannot read
    /// another's table by accident.
    #[must_use]
    pub fn config(&self) -> Option<toml::Table> {
        self.app
            .engine
            .try_resource::<balaur_core::PluginConfigs>()?
            .borrow()
            .0
            .get(&self.plugin)
            .cloned()
    }

    /// The engine this plugin is registering into, for the settings groups,
    /// backends and project files a plugin reads while declaring.
    ///
    /// A borrow, not the `App`: registration goes through the verbs above, and
    /// an engine handle is what a C extension would be given anyway.
    #[must_use]
    pub fn engine(&self) -> &Engine {
        &self.app.engine
    }

    /// The project's files, for a plugin reading its own config out of them.
    pub fn with_project_files<R>(
        &self,
        f: impl FnOnce(&balaur_core::project::ProjectFiles) -> R,
    ) -> R {
        let files = self
            .app
            .engine
            .resource::<balaur_core::project::ProjectFiles>();
        let files = files.borrow();
        f(&files)
    }
}
