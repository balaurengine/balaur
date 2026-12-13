//! A value told item by item, for a call that reads an argument once and
//! keeps nothing of it: a backend walks it where it lies, with no copy built.

use crate::Value;

/// What a walk tells, in order: a list's or a map's items between it and its
/// [`Walk::end`], a map's each after its [`Walk::key`].
pub trait Walk {
    fn nil(&mut self);
    fn flag(&mut self, b: bool);
    fn int(&mut self, n: i64);
    fn num(&mut self, x: f64);
    fn node(&mut self, id: u64);
    fn text(&mut self, s: &str);
    fn bytes(&mut self, b: &[u8]);
    fn list(&mut self);
    fn map(&mut self);
    fn key(&mut self, key: &str);
    fn end(&mut self);
    /// A value no walk tells item by item: several values at once.
    fn other(&mut self, value: &Value);
}

/// A value already built, told as a backend tells one where it lies.
pub fn walk_value(value: &Value, out: &mut dyn Walk) {
    let numbers = |out: &mut dyn Walk, numbers: &[f32]| {
        out.list();
        for n in numbers {
            out.num(f64::from(*n));
        }
        out.end();
    };
    match value {
        Value::Nil => out.nil(),
        Value::Bool(b) => out.flag(*b),
        Value::Int(n) => out.int(*n),
        Value::Num(x) => out.num(*x),
        Value::Str(s) => out.text(s),
        Value::Bytes(b) => out.bytes(b),
        Value::Node(id) => out.node(*id),
        Value::Vec2(a) => numbers(out, a),
        Value::Vec3(a) => numbers(out, a),
        Value::Color(a) => numbers(out, a),
        Value::Transform2d(a) => numbers(out, a),
        Value::Transform3d(a) => numbers(out, a),
        Value::List(items) => {
            out.list();
            for item in items {
                walk_value(item, out);
            }
            out.end();
        }
        Value::Map(pairs) => {
            out.map();
            for (key, item) in pairs {
                out.key(key);
                walk_value(item, out);
            }
            out.end();
        }
        Value::Many(_) => out.other(value),
    }
}
