//! The neutral value type crossing the engine/script boundary.

use crate::vocabulary::words;
use anyhow::{Result, bail};

const BOOL: &str = "bool";
const NUMBER: &str = "number";
const STRING: &str = "string";

/// A value a script can pass or receive.
///
/// Deliberately small and closed: every backend must represent all of it, and
/// a closed set means a type confusion is a caught error rather than silent
/// corruption. Vectors and colours are variants rather than lists because they
/// are the hot types and boxing them is what makes scripting slow.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Value {
    Nil,
    Bool(bool),
    Int(i64),
    Num(f64),
    Str(String),
    /// A binary payload: a websocket frame, and later a datagram. Separate
    /// from `Str` because a frame's bytes need not be UTF-8.
    Bytes(Vec<u8>),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Color([f32; 4]),
    /// An affine transform's columns, glam's `Affine2::to_cols_array`: the
    /// two axes, then the origin.
    Transform2d([f32; 6]),
    /// The three axes, then the origin, as glam's `Affine3A::to_cols_array`.
    Transform3d([f32; 12]),
    /// A node, as `hecs::Entity::to_bits()`. Kept opaque so this crate
    /// depends on nothing.
    Node(u64),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
    /// Several return values, not a list of one.
    ///
    /// A binding may hand back more than one thing, as a widget hands back
    /// its text and whether it changed. A tuple return becomes this; a `Vec`
    /// still becomes a `List`.
    Many(Vec<Value>),
}

impl Value {
    /// A string value from anything that spells one.
    ///
    /// The constructor rather than the variant, for a call site handing
    /// `Value::Str` to `map` or `map_or` over something that is not already a
    /// `String`.
    pub fn text(text: impl Into<String>) -> Self {
        Self::Str(text.into())
    }

    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Nil => "nil",
            Self::Bool(_) => BOOL,
            Self::Int(_) => "int",
            Self::Num(_) => NUMBER,
            Self::Str(_) => STRING,
            Self::Bytes(_) => "bytes",
            Self::Vec2(_) => "vec2",
            Self::Vec3(_) => "vec3",
            Self::Color(_) => "color",
            Self::Transform2d(_) => "transform2d",
            Self::Transform3d(_) => "transform3d",
            Self::Node(_) => words::value::NODE,
            Self::List(_) => "list",
            Self::Map(_) => "map",
            Self::Many(_) => "several values",
        }
    }
}

/// A call's arguments as the backend holds them, each read as the binding
/// asks for it: a number, a flag or a node crosses with no value built for
/// it, a string is borrowed, and only an argument of another kind becomes a
/// [`Value`]. A backend answers `None` for an argument not of that kind.
pub trait Args {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn int(&self, _index: usize) -> Option<i64> {
        None
    }
    fn num(&self, _index: usize) -> Option<f64> {
        None
    }
    fn flag(&self, _index: usize) -> Option<bool> {
        None
    }
    fn node(&self, _index: usize) -> Option<u64> {
        None
    }
    fn text(&self, _index: usize) -> Option<&str> {
        None
    }
    /// The argument whatever its kind, lent where the backend holds it
    /// built; `None` where it does not, or past the last.
    fn lent(&self, _index: usize) -> Option<&Value> {
        None
    }
    /// Missing, or nil.
    fn is_nil(&self, index: usize) -> bool;
    /// The argument told to `out` where the backend holds it, with no value
    /// built; `false` where it cannot, and [`Args::value`] reads it.
    fn walk(&self, _index: usize, _out: &mut dyn crate::Walk) -> bool {
        false
    }
    /// The argument whatever its kind, moved out where the backend holds it
    /// built: a second read of it may find nil. Nil past the last.
    fn value(&mut self, index: usize) -> Value;
}

/// Values a backend built, read as [`Args`].
pub struct Values<'a>(pub &'a [Value]);

impl Args for Values<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn int(&self, index: usize) -> Option<i64> {
        match self.0.get(index) {
            Some(Value::Int(number)) => Some(*number),
            _ => None,
        }
    }
    fn num(&self, index: usize) -> Option<f64> {
        match self.0.get(index) {
            Some(Value::Num(number)) => Some(*number),
            _ => None,
        }
    }
    fn flag(&self, index: usize) -> Option<bool> {
        match self.0.get(index) {
            Some(Value::Bool(flag)) => Some(*flag),
            _ => None,
        }
    }
    fn node(&self, index: usize) -> Option<u64> {
        match self.0.get(index) {
            Some(Value::Node(bits)) => Some(*bits),
            _ => None,
        }
    }
    fn text(&self, index: usize) -> Option<&str> {
        match self.0.get(index) {
            Some(Value::Str(text)) => Some(text),
            _ => None,
        }
    }
    fn lent(&self, index: usize) -> Option<&Value> {
        self.0.get(index)
    }
    fn is_nil(&self, index: usize) -> bool {
        matches!(self.0.get(index), None | Some(Value::Nil))
    }
    fn value(&mut self, index: usize) -> Value {
        // copy: the caller keeps the values it built.
        self.0.get(index).cloned().unwrap_or(Value::Nil)
    }
}

/// One positional argument.
pub trait FromArg: Sized {
    fn from_arg(v: Option<&Value>) -> Result<Self>;

    /// Argument `index` where the backend holds it. A type with a cheaper read
    /// than a whole value says so.
    fn read(args: &mut dyn Args, index: usize) -> Result<Self> {
        read_with(args, index, Self::from_arg)
    }
}

/// Argument `index` read by `from_arg`: borrowed where the backend lends it,
/// else moved out, and `None` past the last.
fn read_with<T>(
    args: &mut dyn Args,
    index: usize,
    from_arg: impl FnOnce(Option<&Value>) -> Result<T>,
) -> Result<T> {
    if index >= args.len() {
        return from_arg(None);
    }
    if let Some(v) = args.lent(index) {
        return from_arg(Some(v));
    }
    from_arg(Some(&args.value(index)))
}

/// One positional argument as a binding is handed it: owned, or for `&str`
/// lent for the call, valid until the binding re-enters the script.
pub trait Lend {
    type Lent<'a>;
    /// What a first pass reads out, in order, before any argument is lent.
    type Held;
    fn hold(args: &mut dyn Args, index: usize) -> Result<Self::Held>;
    fn lend(held: Self::Held, args: &dyn Args, index: usize) -> Result<Self::Lent<'_>>;
}

impl<T: FromArg> Lend for T {
    type Lent<'a> = T;
    type Held = T;
    fn hold(args: &mut dyn Args, index: usize) -> Result<T> {
        T::read(args, index)
    }
    fn lend(held: T, _: &dyn Args, _: usize) -> Result<T> {
        Ok(held)
    }
}

/// Argument `index` as text where the backend holds it.
fn text_of(args: &dyn Args, index: usize) -> Option<&str> {
    args.text(index).or_else(|| match args.lent(index) {
        Some(Value::Str(text)) => Some(text),
        _ => None,
    })
}

impl Lend for &str {
    type Lent<'a> = &'a str;
    type Held = ();
    fn hold(args: &mut dyn Args, index: usize) -> Result<()> {
        if text_of(args, index).is_some() {
            return Ok(());
        }
        let other = (index < args.len()).then(|| args.value(index));
        Err(want(other.as_ref(), STRING))
    }
    fn lend((): (), args: &dyn Args, index: usize) -> Result<&str> {
        text_of(args, index).ok_or_else(|| want(args.lent(index), STRING))
    }
}

/// A missing or nil argument is `None`; anything else must be text.
impl Lend for Option<&str> {
    type Lent<'a> = Option<&'a str>;
    type Held = bool;
    fn hold(args: &mut dyn Args, index: usize) -> Result<bool> {
        if args.is_nil(index) {
            return Ok(false);
        }
        <&str>::hold(args, index).map(|()| true)
    }
    fn lend(given: bool, args: &dyn Args, index: usize) -> Result<Option<&str>> {
        given.then(|| <&str>::lend((), args, index)).transpose()
    }
}

/// A whole argument list. Implemented for one argument and for tuples (one
/// argument each, positionally).
pub trait FromArgs {
    type Lent<'a>;
    fn read_args(args: &mut dyn Args) -> Result<Self::Lent<'_>>;

    /// The same from values a caller built, for a list that lends nothing.
    fn from_args(args: &[Value]) -> Result<Self>
    where
        Self: for<'a> FromArgs<Lent<'a> = Self> + Sized,
    {
        Self::read_args(&mut Values(args))
    }
}

/// A Rust value a script can hold.
pub trait IntoValue {
    fn into_value(self) -> Value;
}

fn want(v: Option<&Value>, expected: &str) -> anyhow::Error {
    v.map_or_else(
        || anyhow::anyhow!("expected {expected}, got no argument"),
        |v| anyhow::anyhow!("expected {expected}, got {}", v.type_name()),
    )
}

macro_rules! num_arg {
    ($($t:ty),*) => { $(
        impl FromArg for $t {
            fn from_arg(v: Option<&Value>) -> Result<Self> {
                match v {
                    Some(Value::Num(n)) => Ok(*n as Self),
                    Some(Value::Int(i)) => Ok(*i as Self),
                    other => Err(want(other, "number")),
                }
            }
            fn read(args: &mut dyn Args, index: usize) -> Result<Self> {
                match (args.num(index), args.int(index)) {
                    (Some(number), _) => Ok(number as Self),
                    (_, Some(whole)) => Ok(whole as Self),
                    _ => read_with(args, index, Self::from_arg),
                }
            }
        }
        impl IntoValue for $t {
            #[allow(clippy::cast_lossless, reason = "f32 to f64 widens; f64 is identity")]
            fn into_value(self) -> Value { Value::Num(self as f64) }
        }
    )* };
}
num_arg!(f32, f64);

macro_rules! int_arg {
    ($($t:ty),*) => { $(
        impl FromArg for $t {
            fn from_arg(v: Option<&Value>) -> Result<Self> {
                match v {
                    Some(Value::Int(i)) => Self::try_from(*i)
                        .map_err(|_| anyhow::anyhow!("{i} is out of range for {}", stringify!($t))),
                    Some(Value::Num(n)) => Ok(*n as Self),
                    other => Err(want(other, "integer")),
                }
            }
            fn read(args: &mut dyn Args, index: usize) -> Result<Self> {
                match (args.int(index), args.num(index)) {
                    (Some(whole), _) => Self::try_from(whole)
                        .map_err(|_| anyhow::anyhow!("{whole} is out of range for {}", stringify!($t))),
                    (_, Some(number)) => Ok(number as Self),
                    _ => read_with(args, index, Self::from_arg),
                }
            }
        }
        impl IntoValue for $t {
            // The neutral integer is i64; u64/usize past i64::MAX are not a
            // value a script can hold anyway.
            #[allow(clippy::cast_lossless, clippy::cast_possible_wrap)]
            fn into_value(self) -> Value { Value::Int(self as i64) }
        }
    )* };
}
int_arg!(i32, i64, u32, u64, usize);

impl FromArg for bool {
    fn from_arg(v: Option<&Value>) -> Result<Self> {
        match v {
            Some(Value::Bool(b)) => Ok(*b),
            other => Err(want(other, BOOL)),
        }
    }
    fn read(args: &mut dyn Args, index: usize) -> Result<Self> {
        match args.flag(index) {
            Some(flag) => Ok(flag),
            None => read_with(args, index, Self::from_arg),
        }
    }
}

impl FromArg for String {
    fn from_arg(v: Option<&Value>) -> Result<Self> {
        match v {
            Some(Value::Str(s)) => Ok(s.clone()),
            other => Err(want(other, STRING)),
        }
    }
    fn read(args: &mut dyn Args, index: usize) -> Result<Self> {
        match args.text(index) {
            Some(text) => Ok(text.to_string()),
            None => read_with(args, index, Self::from_arg),
        }
    }
}

/// A node handle, opaque here and re-hydrated by the backend.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct NodeId(pub u64);

impl FromArg for NodeId {
    fn from_arg(v: Option<&Value>) -> Result<Self> {
        match v {
            Some(Value::Node(bits)) => Ok(Self(*bits)),
            other => Err(want(other, words::value::NODE)),
        }
    }
    fn read(args: &mut dyn Args, index: usize) -> Result<Self> {
        match args.node(index) {
            Some(bits) => Ok(Self(bits)),
            None => read_with(args, index, Self::from_arg),
        }
    }
}

impl FromArg for Value {
    fn from_arg(v: Option<&Value>) -> Result<Self> {
        Ok(v.cloned().unwrap_or(Value::Nil))
    }
    fn read(args: &mut dyn Args, index: usize) -> Result<Self> {
        Ok(args.value(index))
    }
}

/// A missing or nil argument is `None`; anything else must convert.
impl<T: FromArg> FromArg for Option<T> {
    fn from_arg(v: Option<&Value>) -> Result<Self> {
        match v {
            None | Some(Value::Nil) => Ok(None),
            some => T::from_arg(some).map(Some),
        }
    }
    fn read(args: &mut dyn Args, index: usize) -> Result<Self> {
        if args.is_nil(index) {
            return Ok(None);
        }
        T::read(args, index).map(Some)
    }
}

impl IntoValue for bool {
    fn into_value(self) -> Value {
        Value::Bool(self)
    }
}
impl IntoValue for String {
    fn into_value(self) -> Value {
        Value::Str(self)
    }
}
impl IntoValue for &str {
    fn into_value(self) -> Value {
        Value::Str(self.into())
    }
}
impl IntoValue for NodeId {
    fn into_value(self) -> Value {
        Value::Node(self.0)
    }
}
impl IntoValue for Value {
    fn into_value(self) -> Value {
        self
    }
}
impl IntoValue for () {
    fn into_value(self) -> Value {
        Value::Nil
    }
}
impl<T: IntoValue> IntoValue for Option<T> {
    fn into_value(self) -> Value {
        self.map_or(Value::Nil, IntoValue::into_value)
    }
}
impl<T: IntoValue> IntoValue for Vec<T> {
    fn into_value(self) -> Value {
        Value::List(self.into_iter().map(IntoValue::into_value).collect())
    }
}

impl FromArgs for () {
    type Lent<'a> = ();
    fn read_args(_: &mut dyn Args) -> Result<()> {
        Ok(())
    }
}

/// A single argument consumes the first.
impl<T: Lend> FromArgs for T {
    type Lent<'a> = T::Lent<'a>;
    fn read_args(args: &mut dyn Args) -> Result<T::Lent<'_>> {
        let held = T::hold(args, 0)?;
        T::lend(held, args, 0)
    }
}

/// Tuples map positionally: element `n` reads argument `n`. Every argument
/// is read out before any is lent, as a read may move one out.
macro_rules! tuple_args {
    ($($n:tt $name:ident),+) => {
        impl<$($name: Lend),+> FromArgs for ($($name,)+) {
            type Lent<'a> = ($($name::Lent<'a>,)+);
            #[allow(non_snake_case, reason = "the macro binds the type-parameter idents")]
            fn read_args(args: &mut dyn Args) -> Result<Self::Lent<'_>> {
                let ($($name,)+) = ($($name::hold(args, $n)?,)+);
                let args: &dyn Args = args;
                Ok(($($name::lend($name, args, $n)?,)+))
            }
        }
        impl<$($name: IntoValue),+> IntoValue for ($($name,)+) {
            #[allow(non_snake_case, reason = "the macro binds the type-parameter idents")]
            fn into_value(self) -> Value {
                let ($($name,)+) = self;
                Value::Many(vec![$($name.into_value()),+])
            }
        }
    };
}
tuple_args!(0 A);
tuple_args!(0 A, 1 B);
tuple_args!(0 A, 1 B, 2 C);
tuple_args!(0 A, 1 B, 2 C, 3 D);
tuple_args!(0 A, 1 B, 2 C, 3 D, 4 E);
tuple_args!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F);
tuple_args!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G);
tuple_args!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H);
tuple_args!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H, 8 I);
tuple_args!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H, 8 I, 9 J);
tuple_args!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H, 8 I, 9 J, 10 K);
tuple_args!(0 A, 1 B, 2 C, 3 D, 4 E, 5 F, 6 G, 7 H, 8 I, 9 J, 10 K, 11 L);

/// A wrong argument count is a bug in the binding, not in the script.
pub fn expect_arity(args: &[Value], n: usize, name: &str) -> Result<()> {
    if args.len() == n {
        Ok(())
    } else {
        bail!("{name} takes {n} arguments, got {}", args.len())
    }
}
