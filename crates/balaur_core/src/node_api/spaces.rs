//! A node's points and rotation between its own space and the world's.

use anyhow::{Result, anyhow, bail};
use balaur_script::Value;
use glamx::{EulerRot, Quat, Vec3};

use super::{floats, global, local_position, node, placed_under};
use crate::engine::Engine;
use crate::scene::{GlobalTransform, Transform};
use crate::vocabulary::keys as k;

const X: &str = "x";
const Y: &str = "y";
const Z: &str = "z";
const W: &str = "w";

fn point_at(args: &[Value], call: &str) -> Result<Vec3> {
    match args.get(1) {
        Some(Value::Vec3(v)) => Ok(Vec3::from_array(*v)),
        other => bail!("{call} takes the point as a Vec3, got {other:?}"),
    }
}

pub(super) fn to_global(eng: &Engine, args: &[Value]) -> Result<Value> {
    let point = point_at(args, "to_global")?;
    global(eng, args, |g| {
        let placed = g.mul(&Transform {
            position: point,
            ..Transform::default()
        });
        Value::Vec3(placed.position.to_array())
    })
}

pub(super) fn to_local(eng: &Engine, args: &[Value]) -> Result<Value> {
    let point = point_at(args, "to_local")?;
    global(eng, args, |g| {
        Value::Vec3(local_position(g, point, Quat::IDENTITY).to_array())
    })
}

pub(super) fn global_transform_2d(eng: &Engine, args: &[Value]) -> Result<Value> {
    global(eng, args, |g| {
        let m = g.affine_2d();
        Value::Transform2d([
            m.x_axis.x, m.x_axis.y, m.y_axis.x, m.y_axis.y, m.z_axis.x, m.z_axis.y,
        ])
    })
}

pub(super) fn global_transform_3d(eng: &Engine, args: &[Value]) -> Result<Value> {
    global(eng, args, |g| {
        let (x, y, z) = axes(g);
        let mut out = [0.0; 12];
        for (at, column) in [x, y, z, g.position].iter().enumerate() {
            out[at * 3..at * 3 + 3].copy_from_slice(&column.to_array());
        }
        Value::Transform3d(out)
    })
}

/// The world axes, scaled: a 2D pose's shear is in its basis, which the
/// rotation and the scale alone would leave out.
fn axes(g: &GlobalTransform) -> (Vec3, Vec3, Vec3) {
    let z = g.rotation * (Vec3::Z * g.scale.z);
    if g.skew == 0.0 {
        return (
            g.rotation * (Vec3::X * g.scale.x),
            g.rotation * (Vec3::Y * g.scale.y),
            z,
        );
    }
    let m = g.affine_2d();
    (
        m.x_axis.truncate().extend(0.0),
        m.y_axis.truncate().extend(0.0),
        z,
    )
}

pub(super) fn global_rotation(eng: &Engine, args: &[Value]) -> Result<Value> {
    global(eng, args, |g| {
        let q = g.rotation;
        Value::Map(vec![
            (X.into(), Value::Num(f64::from(q.x))),
            (Y.into(), Value::Num(f64::from(q.y))),
            (Z.into(), Value::Num(f64::from(q.z))),
            (W.into(), Value::Num(f64::from(q.w))),
        ])
    })
}

pub(super) fn set_global_rotation(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let Some(Value::Map(fields)) = args.get(1) else {
        bail!("set_global_rotation takes a quat::Quat");
    };
    let part = |key: &str| -> Result<f32> {
        #[allow(clippy::cast_possible_truncation, reason = "a rotation is f32")]
        match fields.iter().find(|(name, _)| name == key).map(|(_, v)| v) {
            Some(Value::Num(n)) => Ok(*n as f32),
            #[allow(clippy::cast_precision_loss, reason = "a rotation is f32")]
            Some(Value::Int(n)) => Ok(*n as f32),
            _ => Err(anyhow!("set_global_rotation: the rotation has no `{key}`")),
        }
    };
    let asked = Quat::from_xyzw(part(X)?, part(Y)?, part(Z)?, part(W)?);
    if !asked.is_finite() || asked.length() == 0.0 {
        bail!("set_global_rotation: {asked} is no rotation");
    }
    let wanted = asked.normalize();
    let (above, _) = placed_under(eng, e);
    let (z, y, x) = (above.rotation.inverse() * wanted).to_euler(EulerRot::ZYX);
    crate::components::set_property(
        eng,
        e,
        crate::transform::COMPONENT,
        k::ROTATION_EULER,
        &floats(Vec3::new(x, y, z)),
    )?;
    Ok(Value::Nil)
}
