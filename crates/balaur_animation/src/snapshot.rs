//! What animation puts in a rollback snapshot and in a tick's digest.
//!
//! `Playback` and `Tween` are simulation state this plugin owns outright:
//! core cannot see them, so a rollback that restored transforms without them
//! would rewind a kinematic platform's pose and leave the playhead that wrote
//! it where it was, and every body the platform pushes diverges from there.
//!
//! Everything is keyed by `StableId`, because core's `nodes` source
//! respawns a freed node as a *new* entity and every later source has to find
//! it again; a node with no id, a tree built by hand in a test, falls back
//! to the entity it was recorded under, the same fallback core's own sources
//! make.
//!
//! The fixed-step accumulator is in the snapshot and deliberately not in the
//! digest: a rollback re-simulates on one machine and has to resume mid-step,
//! while two peers running at different frame rates hold different residuals
//! and are not thereby desynced.

use balaur_core::digest::{Entry, Hasher, node_label};
use balaur_core::hecs::Entity;
use balaur_core::{Engine, assets, ids};
use balaur_plugin::Registry;
use glamx::{Quat, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;

use crate::clip::{Clip, Interpolation, Key, LoopMode, Property, Track};
use crate::ease::Easing;
use crate::machine::MachineRun;
use crate::modifier::Jiggle;
use crate::player::{AnimationState, Playback};
use crate::tween::{Tween, TweenId};

/// The name every source this module registers is filed under.
const SOURCE: &str = "animation";

pub(crate) fn register(reg: &mut Registry<'_>) {
    reg.add_digest_source(SOURCE, digest_source);
    reg.add_snapshot_source(SOURCE, capture, restore);
    // A recording starts at a frame boundary and its replay has to start at
    // the same one, or the first frames take a different number of steps.
    reg.add_replay_setup(
        SOURCE,
        |eng| Value::from(accumulator(eng)),
        |eng, value| {
            if let Some(state) = eng.try_resource::<AnimationState>() {
                let residual = value.as_f64().unwrap_or_default() as f32;
                state.borrow_mut().accumulator = residual;
            }
        },
    );
    // The game's tween handles go on counting across an editor's sessions,
    // and a script holds the number it was given.
    reg.add_replay_setup(
        TWEEN_SETUP,
        |eng| {
            Value::from(
                eng.try_resource::<AnimationState>()
                    .map_or(0, |state| state.borrow().next_tween),
            )
        },
        |eng, value| {
            if let (Some(state), Some(next)) =
                (eng.try_resource::<AnimationState>(), value.as_u64())
            {
                state.borrow_mut().next_tween = next;
            }
        },
    );
}

/// The game's tween counter, in a recording's header.
const TWEEN_SETUP: &str = "animation_tweens";

fn accumulator(eng: &Engine) -> f32 {
    eng.try_resource::<AnimationState>()
        .map_or(0.0, |state| state.borrow().accumulator)
}

/// One node's playhead, in a form a snapshot can hold.
#[derive(Serialize, Deserialize)]
struct PlayerFrame<'a> {
    /// The node's stable id, empty for a node that carries none.
    id: String,
    /// The entity it was captured under, for a node with no id.
    entity: u64,
    library: Cow<'a, str>,
    autoplay: Cow<'a, str>,
    clip_name: Cow<'a, str>,
    time: f32,
    speed_scale: f32,
    playing: bool,
    paused: bool,
    root_node: Cow<'a, str>,
    queue: Cow<'a, [String]>,
    defined: Vec<(Cow<'a, str>, Cow<'a, str>)>,
    finished: Cow<'a, str>,
    /// The bone map reference, re-resolved on restore the way the clip is.
    retarget: Cow<'a, str>,
    /// The clips crossfades are leaving, oldest first.
    fades: Vec<FadeFrame<'a>>,
}

/// The outgoing half of a crossfade; its clip is re-resolved by name.
#[derive(Serialize, Deserialize)]
struct FadeFrame<'a> {
    clip_name: Cow<'a, str>,
    time: f32,
    speed: f32,
    elapsed: f32,
    duration: f32,
    ease: String,
    curve: Cow<'a, [[f32; 2]]>,
    break_loop_at_end: bool,
}

/// One running tween, generated clip included: a tween that ended between the
/// snapshot and the rollback has to come back, and nothing else holds its
/// keys.
#[derive(Serialize, Deserialize)]
struct TweenFrame<'a> {
    handle: TweenId,
    id: String,
    entity: u64,
    time: f32,
    speed: f32,
    running: bool,
    loops: u32,
    played: u32,
    after: Option<TweenId>,
    pending: Option<Cow<'a, str>>,
    clip: ClipFrame<'a>,
    step_ends: Cow<'a, [f32]>,
}

#[derive(Serialize, Deserialize)]
struct ClipFrame<'a> {
    length: f32,
    loop_mode: String,
    tracks: Vec<TrackFrame<'a>>,
}

#[derive(Serialize, Deserialize)]
struct TrackFrame<'a> {
    target: Cow<'a, str>,
    /// `None` is a method track, which is a clip document with no `property`.
    property: Option<String>,
    channels: usize,
    interpolation: String,
    keys: Vec<KeyFrame<'a>>,
}

#[derive(Serialize, Deserialize)]
struct KeyFrame<'a> {
    time: f32,
    value: [f32; 4],
    call: Option<Cow<'a, str>>,
    ease: Option<String>,
}

/// One jiggle chain mid-swing. A spring is state a rollback has to put back
/// for the same reason a playhead is: restored without it, the chain settles
/// from wherever it happened to be and every frame after diverges.
#[derive(Serialize, Deserialize)]
struct JiggleFrame {
    id: String,
    entity: u64,
    points: Vec<[f32; 3]>,
    velocities: Vec<[f32; 3]>,
    incoming: Vec<[f32; 4]>,
    written: Vec<[f32; 4]>,
}

/// One node's state machine: where it is and where it is headed. Its asset
/// and clips reload from the reference.
#[derive(Serialize, Deserialize)]
struct MachineFrame<'a> {
    id: String,
    entity: u64,
    reference: Cow<'a, str>,
    player: Cow<'a, str>,
    enabled: bool,
    current: Cow<'a, str>,
    travel: Cow<'a, [String]>,
    jump: Option<Cow<'a, str>>,
    conditions: Vec<(Cow<'a, str>, bool)>,
    times: Vec<(Cow<'a, str>, f32)>,
    pending: Option<Cow<'a, str>>,
    ended: bool,
    check_node: Cow<'a, str>,
}

#[derive(Serialize, Deserialize)]
struct AnimationFrame<'a> {
    accumulator: f32,
    next_tween: TweenId,
    players: Vec<PlayerFrame<'a>>,
    tweens: Vec<TweenFrame<'a>>,
    jiggle: Vec<JiggleFrame>,
    jiggle_accumulator: f32,
    machines: Vec<MachineFrame<'a>>,
}

fn capture(eng: &Engine) -> Value {
    let Some(state) = eng.try_resource::<AnimationState>() else {
        return Value::Null;
    };
    let state = state.borrow();
    let world = eng.world();
    let id_of = |entity: Entity| ids::of(&world, entity).unwrap_or_default();
    let frame = AnimationFrame {
        accumulator: state.accumulator,
        next_tween: state.next_tween,
        players: state
            .players
            .iter()
            .map(|(&entity, playback)| PlayerFrame {
                id: id_of(entity),
                entity: entity.to_bits().get(),
                library: Cow::Borrowed(&playback.library),
                autoplay: Cow::Borrowed(&playback.autoplay),
                clip_name: Cow::Borrowed(&playback.clip_name),
                time: playback.time,
                speed_scale: playback.speed_scale,
                playing: playback.playing,
                paused: playback.paused,
                root_node: Cow::Borrowed(&playback.root_node),
                queue: Cow::Borrowed(&playback.queue),
                defined: playback
                    .defined
                    .iter()
                    .map(|(name, reference)| (Cow::from(name), Cow::from(reference)))
                    .collect(),
                finished: Cow::Borrowed(&playback.finished),
                retarget: Cow::Borrowed(&playback.retarget_reference),
                fades: playback.fades.iter().map(fade_frame).collect(),
            })
            .collect(),
        tweens: state
            .tweens
            .iter()
            .map(|(&handle, tween)| TweenFrame {
                handle,
                id: id_of(tween.node),
                entity: tween.node.to_bits().get(),
                time: tween.time,
                speed: tween.speed,
                running: tween.running,
                loops: tween.loops,
                played: tween.played,
                after: tween.after,
                pending: tween.pending.as_deref().map(Cow::Borrowed),
                clip: clip_frame(&tween.clip),
                step_ends: Cow::Borrowed(&tween.step_ends),
            })
            .collect(),
        jiggle: state
            .jiggle
            .iter()
            .map(|(&entity, chain)| JiggleFrame {
                id: id_of(entity),
                entity: entity.to_bits().get(),
                points: chain.points.iter().map(Vec3::to_array).collect(),
                velocities: chain.velocities.iter().map(Vec3::to_array).collect(),
                incoming: chain.incoming.iter().map(Quat::to_array).collect(),
                written: chain.written.iter().map(Quat::to_array).collect(),
            })
            .collect(),
        jiggle_accumulator: state.jiggle_accumulator,
        machines: state
            .machines
            .iter()
            .map(|(&entity, run)| MachineFrame {
                id: id_of(entity),
                entity: entity.to_bits().get(),
                reference: Cow::Borrowed(&run.reference),
                player: Cow::Borrowed(&run.player),
                enabled: run.enabled,
                current: Cow::Borrowed(&run.current),
                travel: Cow::Borrowed(&run.travel),
                jump: run.jump.as_deref().map(Cow::Borrowed),
                conditions: run
                    .conditions
                    .iter()
                    .map(|(k, v)| (Cow::from(k), *v))
                    .collect(),
                times: run.times.iter().map(|(k, v)| (Cow::from(k), *v)).collect(),
                pending: run.pending.as_deref().map(Cow::Borrowed),
                ended: run.ended,
                check_node: Cow::Borrowed(&run.check_node),
            })
            .collect(),
    };
    serde_json::to_value(frame).unwrap_or(Value::Null)
}

fn fade_frame(fade: &crate::player::Fade) -> FadeFrame<'_> {
    FadeFrame {
        clip_name: Cow::Borrowed(&fade.clip_name),
        time: fade.time,
        speed: fade.speed,
        elapsed: fade.elapsed,
        duration: fade.duration,
        ease: fade.ease.name().into_owned(),
        curve: fade
            .curve
            .as_ref()
            .map_or(Cow::Borrowed(&[]), |curve| Cow::Borrowed(curve.points())),
        break_loop_at_end: fade.break_loop_at_end,
    }
}

/// The tweens a frame held, on the nodes that still answer to their ids.
fn tweens_of(eng: &Engine, frames: Vec<TweenFrame<'_>>) -> Vec<(TweenId, Tween)> {
    let world = eng.world();
    let root = eng.root();
    frames
        .into_iter()
        .filter_map(|tween| {
            let node = entity_of(&world, root, &tween.id, tween.entity)?;
            Some((
                tween.handle,
                Tween {
                    node,
                    clip: std::rc::Rc::new(clip_of(tween.clip)),
                    time: tween.time,
                    speed: tween.speed,
                    running: tween.running,
                    loops: tween.loops,
                    played: tween.played,
                    after: tween.after,
                    pending: tween.pending.map(Cow::into_owned),
                    step_ends: tween.step_ends.into_owned(),
                },
            ))
        })
        .collect()
}

fn restore(eng: &Engine, value: &Value) {
    let frame: AnimationFrame<'_> = match AnimationFrame::deserialize(value) {
        Ok(frame) => frame,
        Err(why) => {
            tracing::warn!("animation snapshot: {why}");
            return;
        }
    };
    let mut resolved: Vec<(Entity, PlayerFrame<'_>)> = {
        let world = eng.world();
        let root = eng.root();
        frame
            .players
            .into_iter()
            .filter_map(|player| {
                Some((entity_of(&world, root, &player.id, player.entity)?, player))
            })
            .collect()
    };
    // Loading takes the asset cache's borrow and may parse, so every clip a
    // restored playhead needs is resolved before the state is written.
    let clips: Vec<Option<std::rc::Rc<Clip>>> = resolved
        .iter()
        .map(|(_, player)| clip_for(eng, player))
        .collect();
    let fades: Vec<Vec<crate::player::Fade>> = resolved
        .iter_mut()
        .map(|(_, player)| {
            let fades = std::mem::take(&mut player.fades);
            fades_for(eng, player, fades)
        })
        .collect();
    // Resolved here, beside the clips and for the same reason: loading takes
    // the asset cache's borrow. A map that no longer loads leaves the
    // playhead playing untargeted rather than dropping the frame.
    let maps: Vec<Option<crate::retarget::Retarget>> = resolved
        .iter()
        .map(|(_, player)| map_for(eng, &player.retarget))
        .collect();
    let tweens = tweens_of(eng, frame.tweens);
    let jiggle: Vec<(Entity, Jiggle)> = {
        let world = eng.world();
        let root = eng.root();
        frame
            .jiggle
            .into_iter()
            .filter_map(|chain| {
                let entity = entity_of(&world, root, &chain.id, chain.entity)?;
                Some((
                    entity,
                    Jiggle {
                        points: chain.points.into_iter().map(Vec3::from).collect(),
                        velocities: chain.velocities.into_iter().map(Vec3::from).collect(),
                        incoming: chain.incoming.into_iter().map(Quat::from_array).collect(),
                        written: chain.written.into_iter().map(Quat::from_array).collect(),
                    },
                ))
            })
            .collect()
    };
    let machines = machines_of(eng, frame.machines);
    let state = eng.resource::<AnimationState>();
    let mut state = state.borrow_mut();
    state.machines.clear();
    state.machines.extend(machines);
    state.accumulator = frame.accumulator;
    state.jiggle_accumulator = frame.jiggle_accumulator;
    state.next_tween = frame.next_tween;
    state.jiggle.clear();
    for (entity, chain) in jiggle {
        state.jiggle.insert(entity, chain);
    }
    state.players.clear();
    for ((((entity, player), clip), map), fade) in
        resolved.into_iter().zip(clips).zip(maps).zip(fades)
    {
        let mut playback = playback_of(player, clip, map);
        playback.fades = fade;
        state.players.insert(entity, playback);
    }
    state.tweens.clear();
    for (handle, tween) in tweens {
        state.tweens.insert(handle, tween);
    }
    hold_restored(eng, &state);
}

/// What a restored playhead and machine run were asked, back on their
/// nodes' components: those read it back, and the rollback put it back.
fn hold_restored(eng: &Engine, state: &AnimationState) {
    let world = eng.world();
    for (&entity, playback) in &state.players {
        if let Ok(mut held) = world.get::<&mut crate::Animation>(entity) {
            held.library.clone_from(&playback.library);
            held.autoplay.clone_from(&playback.autoplay);
            held.speed_scale = playback.speed_scale;
            held.root_node.clone_from(&playback.root_node);
        }
    }
    for (&entity, run) in &state.machines {
        if let Ok(mut held) = world.get::<&mut crate::StateMachine>(entity) {
            held.machine.clone_from(&run.reference);
            held.player.clone_from(&run.player);
            held.enabled = run.enabled;
            held.check_node.clone_from(&run.check_node);
        }
    }
}

/// Each captured machine back on its node; the asset and clips reload from
/// the reference on the next step.
fn machines_of(eng: &Engine, frames: Vec<MachineFrame<'_>>) -> Vec<(Entity, MachineRun)> {
    let world = eng.world();
    let root = eng.root();
    frames
        .into_iter()
        .filter_map(|machine| {
            let entity = entity_of(&world, root, &machine.id, machine.entity)?;
            let mut run = MachineRun {
                reference: machine.reference.into_owned(),
                player: machine.player.into_owned(),
                enabled: machine.enabled,
                current: machine.current.into_owned(),
                travel: machine.travel.into_owned(),
                jump: machine.jump.map(Cow::into_owned),
                pending: machine.pending.map(Cow::into_owned),
                ended: machine.ended,
                check_node: machine.check_node.into_owned(),
                ..MachineRun::default()
            };
            run.conditions.extend(
                machine
                    .conditions
                    .into_iter()
                    .map(|(k, v)| (k.into_owned(), v)),
            );
            run.times
                .extend(machine.times.into_iter().map(|(k, v)| (k.into_owned(), v)));
            Some((entity, run))
        })
        .collect()
}

/// The node a frame belongs to: its stable id where it has one, else the
/// entity it was captured under.
fn entity_of(
    world: &balaur_core::hecs::World,
    root: Entity,
    id: &str,
    entity: u64,
) -> Option<Entity> {
    if !id.is_empty() {
        return ids::find(world, root, id);
    }
    let entity = Entity::from_bits(entity)?;
    world.contains(entity).then_some(entity)
}

/// The clip a restored playhead is sampling, re-resolved through the cache.
///
/// A reference that no longer loads leaves the playhead where it was with no
/// clip, which is what a stopped player already looks like.
fn clip_for(eng: &Engine, player: &PlayerFrame<'_>) -> Option<std::rc::Rc<Clip>> {
    if !player.playing && !player.paused {
        return None;
    }
    let reference = reference_of(player, &player.clip_name);
    assets::load_typed::<Clip>(eng, &reference).ok()
}

/// The reference a clip name resolves to: a defined entry, the library itself
/// for no name, else the library's entry of that name.
fn reference_of<'a>(player: &'a PlayerFrame<'_>, clip_name: &str) -> Cow<'a, str> {
    match player.defined.iter().find(|(name, _)| *name == clip_name) {
        Some((_, reference)) => Cow::Borrowed(reference),
        None if clip_name.is_empty() => Cow::Borrowed(&player.library),
        None => Cow::Owned(format!("{}#{}", player.library, clip_name)),
    }
}

/// The clips a restored crossfade stack was leaving, re-resolved by name. One
/// that no longer loads drops out, which cuts rather than fades.
fn fades_for(
    eng: &Engine,
    player: &PlayerFrame<'_>,
    fades: Vec<FadeFrame<'_>>,
) -> Vec<crate::player::Fade> {
    fades
        .into_iter()
        .filter_map(|fade| {
            let reference = reference_of(player, &fade.clip_name);
            let clip = assets::load_typed::<Clip>(eng, &reference).ok()?;
            Some(crate::player::Fade {
                clip_name: fade.clip_name.into_owned(),
                clip,
                time: fade.time,
                speed: fade.speed,
                elapsed: fade.elapsed,
                duration: fade.duration,
                ease: Easing::parse(&fade.ease).unwrap_or(Easing::LINEAR),
                curve: (!fade.curve.is_empty())
                    .then(|| crate::ease::Points::from_points(fade.curve.into_owned())),
                break_loop_at_end: fade.break_loop_at_end,
            })
        })
        .collect()
}

/// The bone map a restored playhead was playing through, re-resolved.
fn map_for(eng: &Engine, reference: &str) -> Option<crate::retarget::Retarget> {
    if reference.trim().is_empty() {
        return None;
    }
    let map = assets::load_typed::<crate::retarget::BoneMap>(eng, reference)
        .inspect_err(|why| tracing::warn!("restoring the bone map '{reference}': {why:#}"))
        .ok()?;
    let profile = if map.profile.trim().is_empty() {
        std::rc::Rc::new(crate::retarget::SkeletonProfile::humanoid())
    } else {
        assets::load_typed::<crate::retarget::SkeletonProfile>(eng, &map.profile)
            .inspect_err(|why| tracing::warn!("restoring a skeleton profile: {why:#}"))
            .ok()?
    };
    Some(crate::retarget::Retarget { map, profile })
}

fn playback_of(
    player: PlayerFrame<'_>,
    clip: Option<std::rc::Rc<Clip>>,
    retarget: Option<crate::retarget::Retarget>,
) -> Playback {
    let mut playback = Playback {
        library: player.library.into_owned(),
        autoplay: player.autoplay.into_owned(),
        clip_name: player.clip_name.into_owned(),
        clip,
        time: player.time,
        speed_scale: player.speed_scale,
        playing: player.playing,
        paused: player.paused,
        root_node: player.root_node.into_owned(),
        queue: player.queue.into_owned(),
        finished: player.finished.into_owned(),
        retarget,
        retarget_reference: player.retarget.into_owned(),
        ..Playback::default()
    };
    for (name, reference) in player.defined {
        playback
            .defined
            .insert(name.into_owned(), reference.into_owned());
    }
    playback
}

fn clip_frame(clip: &Clip) -> ClipFrame<'_> {
    ClipFrame {
        length: clip.length,
        loop_mode: clip.loop_mode.name().to_string(),
        tracks: clip
            .tracks
            .iter()
            .map(|track| TrackFrame {
                target: Cow::Borrowed(&track.target),
                property: track.property.name(),
                channels: track.channels,
                interpolation: track.interpolation.name().to_string(),
                keys: track
                    .keys
                    .iter()
                    .map(|key| KeyFrame {
                        time: key.time,
                        value: key.value.to_array(),
                        call: key.call.as_deref().map(Cow::Borrowed),
                        ease: key.ease.map(|ease| ease.name().into_owned()),
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// A frame back into the generated clip it came from. Every spelling here was
/// written by [`clip_frame`], so an unreadable one falls back rather than
/// failing: a snapshot is not content a stranger authored.
fn clip_of(frame: ClipFrame<'_>) -> Clip {
    Clip {
        length: frame.length,
        loop_mode: LoopMode::parse(&frame.loop_mode).unwrap_or(LoopMode::None),
        tracks: frame
            .tracks
            .into_iter()
            .map(|track| Track {
                target: track.target.into_owned(),
                property: track.property.as_deref().map_or(Property::Call, |name| {
                    Property::parse(name).unwrap_or(Property::Call)
                }),
                channels: track.channels,
                interpolation: Interpolation::parse(&track.interpolation)
                    .unwrap_or(Interpolation::Linear),
                keys: track
                    .keys
                    .into_iter()
                    .map(|key| Key {
                        time: key.time,
                        value: Vec4::from(key.value),
                        call: key.call.map(Cow::into_owned),
                        ease: key
                            .ease
                            .as_deref()
                            .and_then(|name| Easing::parse(name).ok()),
                        wide: Vec::new(),
                        discrete: None,
                        args: Vec::new(),
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// What animation contributes to a tick's digest: the playhead, not the pose.
///
/// The pose is already hashed as the transform core walks; what no other
/// source can see is that two nodes at the same transform are one paused and
/// one playing, and diverge on the next tick.
fn digest_source(eng: &Engine, out: &mut Vec<Entry>) {
    let Some(state) = eng.try_resource::<AnimationState>() else {
        return;
    };
    let state = state.borrow();
    let world = eng.world();
    // Only what the run being digested contains: inside an editor the game is
    // a subtree, and the editor's own nodes animate on their own schedule.
    let scope = balaur_core::digest::scope_of(eng);
    let covered = |e| world.contains(e) && scope.as_ref().is_none_or(|s| s.contains(&e));
    for (&entity, playback) in &state.players {
        if !covered(entity) {
            continue;
        }
        let mut h = Hasher::new();
        h.write_f32(playback.time);
        h.write_f32(playback.speed_scale);
        h.write(&[u8::from(playback.playing), u8::from(playback.paused)]);
        h.write_str(&playback.clip_name);
        h.write_str(&playback.finished);
        for name in &playback.queue {
            h.write_str(name);
        }
        for fade in &playback.fades {
            h.write_str(&fade.clip_name);
            h.write_f32(fade.time);
            h.write_f32(fade.elapsed);
        }
        out.push(Entry {
            label: format!("{}/animation", node_label(&world, entity)),
            digest: h.finish(),
        });
    }
    for (&entity, run) in &state.machines {
        if !covered(entity) {
            continue;
        }
        let mut h = Hasher::new();
        h.write_str(&run.current);
        for name in run.travel.iter().chain(&run.jump).chain(&run.pending) {
            h.write_str(name);
        }
        for (name, on) in &run.conditions {
            h.write_str(name);
            h.write(&[u8::from(*on)]);
        }
        h.write(&[u8::from(run.ended)]);
        for (name, time) in &run.times {
            h.write_str(name);
            h.write_f32(*time);
        }
        out.push(Entry {
            label: format!("{}/state_machine", node_label(&world, entity)),
            digest: h.finish(),
        });
    }
    for (&entity, chain) in &state.jiggle {
        if !covered(entity) {
            continue;
        }
        let mut h = Hasher::new();
        for point in chain.points.iter().chain(chain.velocities.iter()) {
            h.write_f32(point.x);
            h.write_f32(point.y);
            h.write_f32(point.z);
        }
        out.push(Entry {
            label: format!("{}/jiggle", node_label(&world, entity)),
            digest: h.finish(),
        });
    }
    for (&handle, tween) in &state.tweens {
        if !covered(tween.node) {
            continue;
        }
        let mut h = Hasher::new();
        h.write_u64(handle);
        h.write_f32(tween.time);
        h.write_f32(tween.speed);
        h.write(&[u8::from(tween.running)]);
        h.write_u64(u64::from(tween.played));
        out.push(Entry {
            label: format!("{}/tween", node_label(&world, tween.node)),
            digest: h.finish(),
        });
    }
}
