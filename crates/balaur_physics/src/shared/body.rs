//! The body functions both dimensions share: the kind vocabulary, the checked
//! handle lookups, and creating and applying a body.

/// What a body's author wrote that rapier keeps no copy of.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Authored {
    /// Apart from the thresholds that hold the body awake, which also answer
    /// to `physics.set_sleeping_allowed`.
    pub(crate) can_sleep: bool,
    /// `inertia = 0` beside a `center_of_mass`: rapier derives no inertia for
    /// stated mass properties, so it is fitted from the colliders' shapes.
    pub(crate) fit_inertia: bool,
    /// The sleep thresholds, which a body held awake carries as negatives.
    pub(crate) sleep_threshold: f32,
    pub(crate) sleep_angular_threshold: f32,
    /// The keys rapier takes once, when the body is made. 2D leaves z unused.
    pub(crate) start_asleep: bool,
    pub(crate) initial_linear_velocity: [f32; 3],
    pub(crate) initial_angular_velocity: [f32; 3],
}

impl Authored {
    /// The linear and angular thresholds a body falls asleep under.
    pub(crate) fn sleep_thresholds(authored: Option<&Self>) -> (f32, f32) {
        authored.map_or((0.05, 0.5), |a| {
            (a.sleep_threshold, a.sleep_angular_threshold)
        })
    }
}

macro_rules! functions {
    (state = $State:ty, body = $Body:ty, handle = $Handle:ty, builder = $Builder:ident, node_pose = $node_pose:ident, missing = $missing:literal) => {
        /// Rapier's body type for each kind both dimensions accept (N14).
        pub(crate) fn body_type(kind: crate::properties::BodyKind) -> RigidBodyType {
            use crate::properties::BodyKind;
            match kind {
                BodyKind::Dynamic => RigidBodyType::Dynamic,
                BodyKind::Static => RigidBodyType::Fixed,
                BodyKind::Kinematic => RigidBodyType::KinematicPositionBased,
                BodyKind::KinematicVelocity => RigidBodyType::KinematicVelocityBased,
            }
        }

        pub(crate) fn add_body(
            eng: &Engine,
            entity: Entity,
            kind: crate::properties::BodyKind,
        ) -> Result<()> {
            let pose = $node_pose(eng, entity)?;
            // The node rides in `user_data`, so a collision can name the body too.
            let builder = $Builder::new(body_type(kind))
                .pose(pose)
                .user_data(u128::from(entity.to_bits().get()));
            let state = eng.resource::<$State>();
            let mut state = state.borrow_mut();
            let builder = if state.sleeping_allowed {
                builder
            } else {
                builder.can_sleep(false)
            };
            let handle = state.world.insert_body(builder);
            state.bodies.insert(entity, handle);
            Ok(())
        }

        /// Create the body if the node has none, then write every property onto it.
        pub(crate) fn apply_body(eng: &Engine, entity: Entity, asked: &$Body) -> Result<()> {
            let exists = {
                let state = eng.resource::<$State>();
                let exists = state.borrow().bodies.contains_key(&entity);
                exists
            };
            if !exists {
                add_body(eng, entity, asked.kind)?;
                // A collider inserted while the node had no body is standalone
                // geometry in rapier; re-inserting it attaches it to the new body.
                if let Some(collider) = authored_collider(eng, entity) {
                    apply_collider(eng, entity, &collider)?;
                }
            }
            // A static body never moves between steps, so only the two kinds
            // the step actually drives are worth drawing blended.
            let moves = asked.kind != crate::properties::BodyKind::Static;
            if moves {
                balaur_core::interpolate::enable(eng, entity);
            } else {
                balaur_core::interpolate::disable(eng, entity);
            }
            let rebuild = with_body(eng, entity, |state, handle| {
                let authored = authored(asked);
                state.body_authored.insert(entity, authored);
                let may_sleep = state.sleeping_allowed && authored.can_sleep;
                write_body(&mut state.world.bodies[handle], asked, may_sleep);
                if !exists {
                    start_body(&mut state.world.bodies[handle], &authored, may_sleep);
                }
                let rebuild = weigh_colliders(state, handle);
                // Rapier folds additional mass in at the next step; a scene that sets
                // `mass = 5` and a script that reads it back in the same tick would
                // otherwise disagree.
                refit_mass(state, handle);
                rebuild
            })?;
            for collider in rebuild {
                // As authored: the live collider still holds the 0 the body's
                // mass wrote, which the body no longer explains.
                let params = {
                    let state = eng.resource::<$State>();
                    // copy: `apply_collider` takes the state again.
                    let params = state.borrow().collider_params.get(&collider).cloned();
                    params
                };
                if let Some(params) = params {
                    apply_collider(eng, collider, &params)?;
                }
            }
            Ok(())
        }

        /// Let the body sleep once it holds still under `thresholds`, or hold it
        /// awake, leaving its sleep timer and `time_to_sleep` alone.
        pub(crate) fn allow_sleep(body: &mut RigidBody, may_sleep: bool, thresholds: (f32, f32)) {
            let activation = body.activation_mut();
            if may_sleep {
                activation.normalized_linear_threshold = thresholds.0.max(0.0);
                activation.angular_threshold = thresholds.1.max(0.0);
            } else {
                // Rapier's own spelling of "never sleeps".
                activation.normalized_linear_threshold = -1.0;
                activation.angular_threshold = -1.0;
                body.wake_up(true);
            }
        }

        /// Fold the colliders into the body's mass again, after one was added,
        /// removed or reweighed, refitting the inertia its author left to rapier.
        pub(crate) fn refit_mass(state: &mut $State, handle: $Handle) {
            let Some(body) = state.world.bodies.get(handle) else {
                return;
            };
            let fit = Entity::from_bits(body.user_data as u64)
                .and_then(|entity| state.body_authored.get(&entity))
                .is_some_and(|authored| authored.fit_inertia);
            if fit {
                fit_inertia(&mut state.world, handle);
            }
            let world = &mut state.world;
            world.bodies[handle].recompute_mass_properties_from_colliders(&world.colliders);
        }

        /// A body with a `mass` of its own weighs exactly that, so its colliders
        /// weigh nothing. Answers the colliders a cleared `mass` gives back their
        /// own weight to, which only a rebuild from their params can.
        fn weigh_colliders(state: &mut $State, handle: $Handle) -> Vec<Entity> {
            let total = has_total_mass(&state.world.bodies[handle]);
            let mut rebuild = Vec::new();
            let world = &mut state.world;
            for &collider in world.bodies[handle].colliders() {
                let co = &mut world.colliders[collider];
                if total {
                    co.set_density(0.0);
                } else if co.density() == 0.0
                    && let Some(owner) = Entity::from_bits(co.user_data as u64)
                {
                    rebuild.push(owner);
                }
            }
            rebuild
        }

        /// A node's body handle, checked against rapier's arena.
        ///
        /// A freed node's handle outlives it until the next prune, and indexing the
        /// arena with one panics inside rapier rather than failing the call.
        pub(crate) fn body_handle(state: &$State, entity: Entity) -> Result<$Handle> {
            let handle = state
                .bodies
                .get(&entity)
                .copied()
                .ok_or_else(|| anyhow!($missing))?;
            if !state.world.bodies.contains(handle) {
                return Err(anyhow!("this node's body is gone: the node was freed"));
            }
            Ok(handle)
        }

        pub(crate) fn with_body<R>(
            eng: &Engine,
            entity: Entity,
            f: impl FnOnce(&mut $State, $Handle) -> R,
        ) -> Result<R> {
            let state = eng.resource::<$State>();
            let mut state = state.borrow_mut();
            let handle = body_handle(&state, entity)?;
            Ok(f(&mut state, handle))
        }

        /// The same, for a caller that only reads.
        pub(crate) fn read_body<R>(
            eng: &Engine,
            entity: Entity,
            f: impl FnOnce(&RigidBody) -> R,
        ) -> Result<R> {
            let state = eng.resource::<$State>();
            let state = state.borrow();
            let handle = body_handle(&state, entity)?;
            Ok(f(&state.world.bodies[handle]))
        }

        pub(crate) fn remove_body_and_colliders(eng: &Engine, entity: Entity) {
            let state = eng.resource::<$State>();
            let mut state = state.borrow_mut();
            // Attached colliders die with the body inside rapier.
            state.colliders.swap_remove(&entity);
            state.body_authored.swap_remove(&entity);
            if let Some(handle) = state.bodies.swap_remove(&entity) {
                let state = &mut *state;
                let mut dropped = Vec::new();
                if let Some(body) = state.world.bodies.get(handle) {
                    for &collider in body.colliders() {
                        let owner = state.world.colliders.get(collider);
                        let owner = owner.and_then(|c| Entity::from_bits(c.user_data as u64));
                        // The body's node lives on, so it hears the contacts end too.
                        if let Some(owner) = owner {
                            let body = Some(u128::from(entity.to_bits().get()));
                            state
                                .gone
                                .insert(collider, crate::shared::events::Owner::of(owner, body));
                            dropped.push((owner, collider));
                        }
                    }
                }
                let jointed = state
                    .world
                    .impulse_joints
                    .attached_joints(handle)
                    .next()
                    .is_some()
                    || state
                        .world
                        .multibody_joints
                        .rigid_body_link(handle)
                        .is_some();
                state.world.remove_body(handle);
                for (owner, collider) in dropped {
                    super::forget_collider(state, owner, collider);
                }
                if jointed {
                    super::forget_dead_joints(state);
                }
            }
        }
    };
}
pub(crate) use functions;
