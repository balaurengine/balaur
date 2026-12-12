//! The `animation_library` asset: what a clip animates, and with what values.
//!
//! A clip is a length, what to do with time past that length, and a list of
//! tracks. A track names a node relative to the player, a property on it, how
//! to interpolate between keys, and the keys themselves:
//!
//! ```toml
//! type = "animation_library"
//! length = 2.0
//! loop_mode = "linear"          # none | linear | pingpong
//!
//! [[tracks]]
//! target = ""                   # node path relative to the player; "" = self
//! property = "position"         # position | rotation_euler | rotation | scale
//!                               # | visible | tint | overlay
//!                               # or <component>/<property>: "color/rgba"
//! interpolation = "linear"      # step | linear | cubic
//! keys = [
//!   { time = 0.0, value = [0, 0, 0] },
//!   { time = 1.0, value = [0, 3, 0], ease = "out_back" },
//! ]                             # `ease` shapes the segment into its key
//!
//! [[tracks]]                    # a method track: no property, keys that call
//! keys = [ { time = 0.8, call = "on_footstep", args = ["left"] } ]
//! ```
//!
//! A library file is the same document with named entries (`[clips.idle]`),
//! addressed `hero.toml#idle` — the asset layer cuts the entry out and the
//! entry inherits the document's `type`, so nothing here knows the word
//! `clips`.
//!
//! A parsed clip is immutable and shared by every node that names it (the
//! asset cache hands out one `Rc`), so everything a player mutates — time,
//! speed, which clip — lives in `crate::AnimationState` instead.

use anyhow::{Context, Result, anyhow, bail};
use balaur_core::components::as_f64;
use glamx::Vec4;

use crate::ease::Easing;
use crate::keys as k;
use crate::words as w;

/// What happens to time once it runs past the end of a clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopMode {
    /// Hold the last key and stop.
    None,
    /// Start over.
    Linear,
    /// Play backwards to the start, then forwards again.
    PingPong,
}

impl LoopMode {
    pub(crate) fn parse(text: &str) -> Result<Self> {
        match text {
            w::NONE => Ok(Self::None),
            w::LINEAR => Ok(Self::Linear),
            w::PINGPONG => Ok(Self::PingPong),
            other => Err(anyhow!(
                "`loop_mode = \"{other}\"` is not one of \"{}\", \"{}\", \"{}\"",
                w::NONE,
                w::LINEAR,
                w::PINGPONG
            )),
        }
    }

    /// The name a document spells this mode with, and [`LoopMode::parse`] reads.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::None => w::NONE,
            Self::Linear => w::LINEAR,
            Self::PingPong => w::PINGPONG,
        }
    }
}

/// What a track drives.
///
/// A transform property is written bare; anything else is
/// `<component>/<property>`, which goes through the component registry and
/// `balaur_core::components::patch` — so this crate animates `color/rgba`,
/// `shape/radius` and a third-party plugin's properties alike without
/// depending on the crate that registered them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Property {
    Position,
    /// Authored as euler radians `[x, y, z]` — readable in a diff and the
    /// same spelling as `node:set_rotation_euler` — and interpolated as a
    /// quaternion, which is the only way past ±180° that takes the short way.
    RotationEuler,
    /// Authored as a unit quaternion `[x, y, z, w]` — what an imported clip
    /// carries, kept as it came so a re-export round-trips — and slerped
    /// like the euler spelling.
    Rotation,
    Scale,
    /// Whether the node draws, and with it everything under it. One channel,
    /// non-zero being shown, and always stepped: a half-visible node is not a
    /// state the tree has, so a linear key between 0 and 1 would invent one.
    Visible,
    /// The node's inherited tint, `[r, g, b, a]`, multiplied into what it and
    /// every descendant draw. The property a whole rig fades on.
    Tint,
    /// The node's inherited overlay, `[r, g, b, a]`, laid over what it and
    /// every descendant draw `a` of the way. The property a rig flashes on.
    Overlay,
    /// A registered component's property, addressed `component/property`.
    /// Resolved when the pose is written, not here: a clip may be parsed
    /// before the plugin owning the component has registered it.
    Component {
        component: std::sync::Arc<str>,
        property: std::sync::Arc<str>,
    },
    /// `polygon/deform`: an `[dx, dy]` offset per vertex, added to the mesh's
    /// authored positions before it is skinned. Spelled like a component
    /// property and deliberately not one — a free-form deformation is two
    /// numbers per vertex, not the one to four a component property may hold,
    /// and it is written onto the node rather than patched into a table.
    Deform,
    /// The track has no property at all: its keys name methods to dispatch.
    /// A document says so by leaving `property` out.
    Call,
}

impl Property {
    /// How many numbers a key on this track carries, when that is fixed in
    /// advance. A component property takes whatever its first key holds,
    /// because core knows one channel from four and this crate does not.
    pub(crate) const fn channels(&self) -> Option<usize> {
        match self {
            Self::Position | Self::RotationEuler | Self::Scale => Some(3),
            Self::Rotation | Self::Tint | Self::Overlay => Some(4),
            Self::Visible => Some(1),
            Self::Component { .. } | Self::Deform => None,
            Self::Call => Some(0),
        }
    }

    pub(crate) fn parse(text: &str) -> Result<Self> {
        match text {
            w::POSITION => Ok(Self::Position),
            w::ROTATION_EULER => Ok(Self::RotationEuler),
            w::ROTATION => Ok(Self::Rotation),
            w::SCALE => Ok(Self::Scale),
            w::VISIBLE => Ok(Self::Visible),
            w::TINT => Ok(Self::Tint),
            w::OVERLAY => Ok(Self::Overlay),
            DEFORM => Ok(Self::Deform),
            other => match other.split_once('/') {
                Some((component, property))
                    if !component.is_empty() && !property.is_empty() && !property.contains('/') =>
                {
                    Ok(Self::Component {
                        component: component.into(),
                        property: property.into(),
                    })
                }
                _ => Err(anyhow!(
                    "`property = \"{other}\"` is not \"{}\", \"{}\", \"{}\", \"{}\", \"{}\", \
                     \"{}\", \"{}\" or \"{DEFORM}\", and does not read as `component/property`",
                    w::POSITION,
                    w::ROTATION_EULER,
                    w::ROTATION,
                    w::SCALE,
                    w::VISIBLE,
                    w::TINT,
                    w::OVERLAY
                )),
            },
        }
    }

    /// How a document spells this property, or `None` for a method track,
    /// which is a document leaving `property` out.
    pub(crate) fn name(&self) -> Option<String> {
        Some(match self {
            Self::Position => w::POSITION.to_string(),
            Self::RotationEuler => w::ROTATION_EULER.to_string(),
            Self::Rotation => w::ROTATION.to_string(),
            Self::Scale => w::SCALE.to_string(),
            Self::Visible => w::VISIBLE.to_string(),
            Self::Tint => w::TINT.to_string(),
            Self::Overlay => w::OVERLAY.to_string(),
            Self::Component {
                component,
                property,
            } => format!("{component}/{property}"),
            Self::Deform => DEFORM.to_string(),
            Self::Call => return None,
        })
    }
}

/// The one property spelled like a component's that is not one. Written here
/// so the parser, the reader and the pose writer all say it once.
pub const DEFORM: &str = "polygon/deform";

/// How a track gets from one key to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    /// Hold each key until the next one.
    Step,
    Linear,
    /// Catmull-Rom through the keys, clamped at both ends.
    Cubic,
}

impl Interpolation {
    pub(crate) fn parse(text: &str) -> Result<Self> {
        match text {
            w::STEP => Ok(Self::Step),
            w::LINEAR => Ok(Self::Linear),
            w::CUBIC => Ok(Self::Cubic),
            other => Err(anyhow!(
                "`interpolation = \"{other}\"` is not one of \"{}\", \"{}\", \"{}\"",
                w::STEP,
                w::LINEAR,
                w::CUBIC
            )),
        }
    }

    /// The name a document spells this mode with, and [`Interpolation::parse`] reads.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Step => w::STEP,
            Self::Linear => w::LINEAR,
            Self::Cubic => w::CUBIC,
        }
    }
}

/// One keyframe: a time, and either a value or a method to call.
#[derive(Debug)]
pub struct Key {
    /// Seconds from the start of the clip.
    pub time: f32,
    /// The key's numbers, read as the property's units: metres for
    /// `position` and `scale`, euler radians for `rotation_euler`, and
    /// whatever the property means for a component track. Channels past the
    /// track's own count are zero, and every channel is zero on a method key.
    pub value: Vec4,
    /// The method this key dispatches through `ScriptHost::call_on`, on a
    /// method track. `None` on every value key.
    pub call: Option<String>,
    /// The curve shaping the segment that runs *into* this key, or `None`
    /// for the straight line. Easing belongs to the key a segment arrives at,
    /// which is the convention the format's own examples are written in — so
    /// the first key of a track never carries one that matters.
    pub ease: Option<Easing>,
    /// A key wider than four numbers, which today is only `polygon/deform`.
    /// Empty on every other track, so the four-channel path — every
    /// transform, every component property — keeps its fixed-size value and
    /// allocates nothing per key.
    pub wide: Vec<f32>,
    /// A string or a bool, on a component track whose property is one: a
    /// widget's `role`, a check's `checked`. Held rather than blended, since
    /// there is nothing between two names, and written as it was authored.
    pub discrete: Option<std::sync::Arc<toml::Value>>,
    /// What a method key hands the method, in order. Empty on every value key.
    pub args: Vec<balaur_script::Value>,
}

/// One property of one node over time — or, with no property, one list of
/// moments at which to call a method on it.
#[derive(Debug)]
pub struct Track {
    /// Node path relative to the player's `root`; empty means the player's
    /// own node.
    pub target: String,
    pub property: Property,
    /// How many channels this track drives: three for a transform, none for
    /// a method track, and for a component property whatever its keys were
    /// authored with — one number for `shape/radius`, four for `color/rgba`.
    /// A `polygon/deform` track goes past four and keys `Key::wide` instead.
    pub channels: usize,
    pub interpolation: Interpolation,
    /// Sorted by time at parse, so the sampler can assume it.
    pub keys: Vec<Key>,
}

/// A parsed clip. Immutable: it is shared by every node that names it.
#[derive(Debug)]
pub struct Clip {
    /// Seconds. Always positive — a clip with no duration has no time to
    /// sample at.
    pub length: f32,
    /// What the player does with time past `length`.
    pub loop_mode: LoopMode,
    pub tracks: Vec<Track>,
}

/// Parse one clip definition, the body of a document or of a named entry.
///
/// This is what `App::register_asset_type("animation_library", ..)` hands the
/// asset layer, so every error here reaches a scene author with the reference
/// that named the clip already wrapped around it.
pub fn parse(value: &toml::Value) -> Result<Clip> {
    let loop_mode = match value.get(k::LOOP_MODE) {
        Some(v) => LoopMode::parse(
            v.as_str()
                .ok_or_else(|| anyhow!("`loop_mode` is {}, not a mode name", v.type_str()))?,
        )?,
        None => LoopMode::None,
    };
    let mut tracks = Vec::new();
    match value.get(k::TRACKS) {
        None => {}
        Some(toml::Value::Array(items)) => {
            for (index, item) in items.iter().enumerate() {
                tracks.push(parse_track(item).with_context(|| format!("track {index}"))?);
            }
        }
        Some(other) => bail!("`tracks` is {}, not a list of tracks", other.type_str()),
    }
    let length = clip_length(value, &tracks)?;
    Ok(Clip {
        length,
        loop_mode,
        tracks,
    })
}

/// The declared `length`, or — when the document leaves it out — the last key
/// in the clip, which is the only other honest answer.
fn clip_length(value: &toml::Value, tracks: &[Track]) -> Result<f32> {
    let length = match value.get(k::LENGTH) {
        Some(v) => {
            as_f64(v).ok_or_else(|| anyhow!("`length` is {}, not a number", v.type_str()))? as f32
        }
        None => tracks
            .iter()
            .filter_map(|track| track.keys.last())
            .map(|key| key.time)
            .fold(0.0_f32, f32::max),
    };
    if length <= 0.0 || !length.is_finite() {
        bail!("a clip needs a positive `length` in seconds, or a key to take one from");
    }
    Ok(length)
}

fn parse_track(value: &toml::Value) -> Result<Track> {
    let target = match value.get(k::TARGET) {
        Some(v) => v
            .as_str()
            .ok_or_else(|| anyhow!("`target` is {}, not a node path", v.type_str()))?
            .to_string(),
        None => String::new(),
    };
    // No `property` at all is a method track: a list of moments, and what it
    // does at each of them is on the key rather than on the track.
    let property = match value.get(k::PROPERTY) {
        Some(v) => Property::parse(
            v.as_str()
                .ok_or_else(|| anyhow!("`property` is {}, not a property name", v.type_str()))?,
        )?,
        None => Property::Call,
    };
    let interpolation = match value.get(k::INTERPOLATION) {
        Some(v) => Interpolation::parse(
            v.as_str()
                .ok_or_else(|| anyhow!("`interpolation` is {}, not a mode name", v.type_str()))?,
        )?,
        None => Interpolation::Linear,
    };
    // A node is shown or hidden and nothing in between, so a `visible` track
    // holds its key until the next one whatever the document asked for.
    let interpolation = if property == Property::Visible {
        Interpolation::Step
    } else {
        interpolation
    };
    let mut channels = property.channels();
    let keys = parse_keys(value, &property, &mut channels)?;
    let discrete = keys.iter().filter(|k| k.discrete.is_some()).count();
    if discrete != 0 && discrete != keys.len() {
        bail!("a track keys both names and numbers; a property is one or the other");
    }
    let interpolation = if discrete > 0 {
        Interpolation::Step
    } else {
        interpolation
    };
    Ok(Track {
        target,
        property,
        channels: channels.unwrap_or(0),
        interpolation,
        keys,
    })
}

fn parse_keys(
    track: &toml::Value,
    property: &Property,
    channels: &mut Option<usize>,
) -> Result<Vec<Key>> {
    let items = track
        .get(k::KEYS)
        .and_then(toml::Value::as_array)
        .ok_or_else(|| anyhow!("a track needs a `keys` list"))?;
    if items.is_empty() {
        bail!("a track needs at least one key");
    }
    let mut keys = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        keys.push(parse_key(item, property, channels).with_context(|| format!("key {index}"))?);
    }
    // Sampling assumes ascending time; keys may arrive unsorted. `total_cmp`
    // keeps NaN ordering platform-independent.
    keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    Ok(keys)
}

fn parse_key(
    value: &toml::Value,
    property: &Property,
    channels: &mut Option<usize>,
) -> Result<Key> {
    let time = value
        .get(k::TIME)
        .and_then(as_f64)
        .ok_or_else(|| anyhow!("a key needs `time`, in seconds"))? as f32;
    let ease = match value.get(k::EASE) {
        Some(v) => Some(Easing::parse(v.as_str().ok_or_else(|| {
            anyhow!("`ease` is {}, not a curve name", v.type_str())
        })?)?),
        None => None,
    };
    if *property == Property::Call {
        let call = value
            .get(k::CALL)
            .and_then(toml::Value::as_str)
            .ok_or_else(|| {
                anyhow!(
                    "a key needs `call`, the method to dispatch — or the track needs a \
                     `property` and this key a `value`"
                )
            })?
            .to_string();
        let args = match value.get(k::ARGS) {
            Some(toml::Value::Array(args)) => args
                .iter()
                .map(balaur_core::node_api::from_toml)
                .collect::<Result<Vec<_>>>()?,
            Some(other) => bail!("`args` is {}, not a list", other.type_str()),
            None => Vec::new(),
        };
        return Ok(Key {
            time,
            value: Vec4::ZERO,
            call: Some(call),
            ease,
            wide: Vec::new(),
            discrete: None,
            args,
        });
    }
    if value.get(k::CALL).is_some() {
        bail!("`call` belongs to a track that declares no `property`; this one animates a value");
    }
    if *property == Property::Deform {
        let wide = parse_wide(value, channels)?;
        return Ok(Key {
            time,
            value: Vec4::ZERO,
            call: None,
            ease,
            wide,
            discrete: None,
            args: Vec::new(),
        });
    }
    // A component's string or bool property keys its own value, which no
    // number can stand for.
    if let Property::Component { .. } = property
        && let Some(raw @ (toml::Value::String(_) | toml::Value::Boolean(_))) = value.get(k::VALUE)
    {
        return Ok(Key {
            time,
            value: Vec4::ZERO,
            call: None,
            ease,
            wide: Vec::new(),
            discrete: Some(std::sync::Arc::new(raw.clone())),
            args: Vec::new(),
        });
    }
    Ok(Key {
        time,
        value: parse_value(value, channels)?,
        call: None,
        ease,
        wide: Vec::new(),
        discrete: None,
        args: Vec::new(),
    })
}

/// A deform key: two numbers per vertex, and the arity check that keeps the
/// track square the way [`parse_value`] does for the narrow ones.
///
/// The first key fixes the vertex count and every later key must agree —
/// a clip whose keys disagree would blend a vertex against nothing halfway
/// through, and there is no sensible offset to invent for it.
fn parse_wide(key: &toml::Value, channels: &mut Option<usize>) -> Result<Vec<f32>> {
    let Some(items) = key.get(k::VALUE).and_then(toml::Value::as_array) else {
        bail!("a `{DEFORM}` key needs a `value`: a flat list of [dx, dy] per vertex");
    };
    if items.len() % 2 != 0 {
        bail!(
            "`value` holds {} numbers; a `{DEFORM}` key takes two per vertex",
            items.len()
        );
    }
    if let Some(wanted) = *channels
        && items.len() != wanted
    {
        bail!(
            "`value` holds {} numbers; this track takes {wanted} ({} vertices)",
            items.len(),
            wanted / 2
        );
    }
    *channels = Some(items.len());
    items
        .iter()
        .map(|number| {
            as_f64(number)
                .map(|v| v as f32)
                .ok_or_else(|| anyhow!("`value` holds {}, not a number", number.type_str()))
        })
        .collect()
}

/// A key's numbers, and the arity check that keeps a track square.
///
/// One number or a list of up to four: `radius = 0.5` and
/// `rgba = [1, 0, 0, 1]` are both properties a component can declare, and a
/// transform is always three. The first key of a component track decides how
/// wide the track is and every later key must agree, so a pose never has to
/// guess which channel a missing number was.
fn parse_value(key: &toml::Value, channels: &mut Option<usize>) -> Result<Vec4> {
    let numbers: Vec<&toml::Value> = match key.get(k::VALUE) {
        Some(toml::Value::Array(items)) => items.iter().collect(),
        Some(scalar) if as_f64(scalar).is_some() => vec![scalar],
        Some(other) => bail!(
            "`value` is {}, not a number or a list of numbers",
            other.type_str()
        ),
        None => bail!("a key needs a `value`"),
    };
    match *channels {
        Some(wanted) if numbers.len() != wanted => bail!(
            "`value` holds {} numbers; this track takes {wanted}",
            numbers.len()
        ),
        None if numbers.is_empty() || numbers.len() > 4 => {
            bail!(
                "`value` holds {} numbers; a track takes one to four",
                numbers.len()
            )
        }
        _ => {}
    }
    *channels = Some(numbers.len());
    let mut xyzw = [0.0_f32; 4];
    for (slot, number) in xyzw.iter_mut().zip(numbers) {
        *slot = as_f64(number)
            .ok_or_else(|| anyhow!("`value` holds {}, not a number", number.type_str()))?
            as f32;
    }
    Ok(Vec4::from(xyzw))
}
