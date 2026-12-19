//! What a plugin hands the engine about state the scene tree does not hold:
//! replay, snapshot and digest sources.

use super::App;
use crate::engine::Engine;

impl App {
    /// Declare what this plugin receives from outside the simulation.
    ///
    /// Everything registered here is written to a recording each tick and fed
    /// back on replay. A subsystem that takes input from the OS, a socket or
    /// a player and does not register is a hole a replay cannot fill.
    pub fn add_replay_source(
        &mut self,
        name: &str,
        capture: impl Fn(&Engine) -> serde_json::Value + 'static,
        restore: impl Fn(&Engine, &serde_json::Value) + 'static,
    ) -> &mut Self {
        let sources = self.engine.resource::<crate::replay::ReplayRegistry>();
        sources
            .borrow_mut()
            .0
            .push((name.to_string(), Box::new(capture), Box::new(restore)));
        self
    }

    /// Declare state this plugin *loads* rather than simulates, so a replay
    /// derives from what the recording had rather than what this machine has.
    ///
    /// Captured once into the recording's header and restored before its
    /// first tick — input bindings are the case that made it exist: a player
    /// who rebinds jump after recording a session would otherwise replay it
    /// with a different action firing, and nothing would say so.
    pub fn add_replay_setup(
        &mut self,
        name: &str,
        capture: impl Fn(&Engine) -> serde_json::Value + 'static,
        restore: impl Fn(&Engine, &serde_json::Value) + 'static,
    ) -> &mut Self {
        let registry = self.engine.resource::<crate::replay::ReplaySetupRegistry>();
        registry
            .borrow_mut()
            .0
            .push((name.to_string(), Box::new(capture), Box::new(restore)));
        self
    }

    /// Declare simulation state this plugin owns, so rollback can put it
    /// back.
    ///
    /// A plugin that keeps simulation state outside the scene tree — physics
    /// does — must register here for the same reason it registers a digest
    /// source: core cannot see it, and what core cannot see cannot be
    /// restored.
    pub fn add_snapshot_source(
        &mut self,
        name: &str,
        save: impl Fn(&Engine) -> serde_json::Value + 'static,
        load: impl Fn(&Engine, &serde_json::Value) + 'static,
    ) -> &mut Self {
        let sources = self.engine.resource::<crate::snapshot::SnapshotRegistry>();
        sources
            .borrow_mut()
            .0
            .push((name.to_string(), Box::new(save), Box::new(load)));
        self
    }

    /// Register a whole resource as a replay source, for passive state.
    ///
    /// The common case: something the OS fills in and nothing here sends
    /// back, so capture and restore are just serialize and replace. A
    /// subsystem with an outbound side wants
    /// [`replay::ExternalIo`](crate::replay::ExternalIo) instead.
    pub fn add_replay_resource<T>(&mut self, name: &str) -> &mut Self
    where
        T: serde::Serialize + serde::de::DeserializeOwned + 'static,
    {
        self.add_replay_source(
            name,
            |eng| {
                serde_json::to_value(&*eng.resource::<T>().borrow())
                    .unwrap_or(serde_json::Value::Null)
            },
            |eng, value| match T::deserialize(value) {
                Ok(restored) => *eng.resource::<T>().borrow_mut() = restored,
                Err(e) => tracing::error!(error = %e, "replaying a resource"),
            },
        )
    }

    /// Fold plugin-owned state into the per-tick digest.
    ///
    /// Components report what a scene author set; a step computes more than
    /// that, and what it computes is what diverges first.
    pub fn add_digest_source(
        &mut self,
        name: &str,
        source: impl Fn(&Engine, &mut Vec<crate::digest::Entry>) + 'static,
    ) -> &mut Self {
        self.push_digest_source(name, source, true)
    }

    /// [`App::add_digest_source`] for state this machine keeps on its own
    /// frames: a replay and a trace compare it, the machines of a match do not.
    pub fn add_run_digest_source(
        &mut self,
        name: &str,
        source: impl Fn(&Engine, &mut Vec<crate::digest::Entry>) + 'static,
    ) -> &mut Self {
        self.push_digest_source(name, source, false)
    }

    fn push_digest_source(
        &mut self,
        name: &str,
        source: impl Fn(&Engine, &mut Vec<crate::digest::Entry>) + 'static,
        peers: bool,
    ) -> &mut Self {
        let sources = self.engine.resource::<crate::digest::DigestRegistry>();
        sources.borrow_mut().0.push(crate::digest::DigestSource {
            name: name.to_string(),
            hash: Box::new(source),
            peers,
        });
        self
    }
}
