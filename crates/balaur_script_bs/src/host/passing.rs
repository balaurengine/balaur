//! `node.call` into a script of the same instance: each `any` argument handed
//! on as the value the caller holds, so a list the hearer changes is the
//! caller's list. A call into another instance copies, as before.

use std::rc::{Rc, Weak};

use balaur_bs::Ty;
use balaur_bs::runtime::{Bound, COPY_ARGS, CallArgs, Value as L};
use balaur_core::Engine;
use balaur_script::{NodeId, Value};

use super::{BsHost, Inner, Place};
use crate::convert::{from_neutral, from_neutral_owned, into_neutral};

/// The node operation's first two arguments, before what it passes on.
const PASSED_FROM: usize = 2;

/// What the instance at `place` binds each engine function to: `node.call`
/// passing its arguments on where it can, the rest as [`crate::bind`] binds them.
pub(super) fn binder(
    engine: Engine,
    registry: Rc<crate::api::Registry>,
    host: Weak<Inner>,
    place: Place,
) -> impl Fn(&str, &Ty) -> Result<Bound, String> + 'static {
    move |key, ret| {
        let bound = crate::bind(&engine, &registry, key, ret)?;
        if crate::node_ops::op_name(key) != Some(crate::node_ops::CALL) {
            return Ok(bound);
        }
        let (host, ret, structs) = (host.clone(), ret.clone(), registry.structs());
        Ok(Rc::new(move |args: &mut dyn CallArgs| {
            let Some(inner) = host.upgrade() else {
                return bound(args);
            };
            match (BsHost { inner }).passed(place, args) {
                Passed::Ran(out) => Ok(from_neutral_owned(
                    out.unwrap_or(Value::Nil),
                    &ret,
                    &*structs,
                )),
                Passed::Copied => Err(COPY_ARGS.to_string()),
                Passed::Read => bound(args),
            }
        }))
    }
}

enum Passed {
    /// What the method answered; nil for no such method.
    Ran(Option<Value>),
    /// The call reads its arguments out and is made again.
    Copied,
    /// They were read out already.
    Read,
}

impl BsHost {
    fn passed(&self, place: Place, args: &mut dyn CallArgs) -> Passed {
        // Each of the call's `any` slots is held, nil or not, unless read out.
        if args.held_any(PASSED_FROM).is_none() {
            return Passed::Read;
        }
        let (Some(node), Some(method)) = (args.node(0), args.text(1)) else {
            return Passed::Copied;
        };
        let Some((file, inst)) = self.instance(NodeId(node.cast_unsigned())) else {
            return Passed::Copied;
        };
        // An async method may start later, after the caller let its value go.
        let Some(info) = file
            .method(method)
            .filter(|info| file.place == place && !info.is_async)
        else {
            return Passed::Copied;
        };
        let meta = &*file.compiled.meta;
        // copy: the method name outlives the arguments it was read from.
        let method = method.to_owned();
        let passed: Vec<L> = info
            .params
            .iter()
            .enumerate()
            .map(|(at, ty)| match args.held_any(PASSED_FROM + at) {
                Some(held) if *ty == Ty::Any => L::Held(held),
                Some(held) => {
                    from_neutral(&into_neutral(file.home.reentry.read_held(held)), ty, meta)
                }
                None => from_neutral(&Value::Nil, ty, meta),
            })
            .collect();
        let ran = self.run_typed(&file, &inst, &method, &passed, None);
        Passed::Ran(self.report(ran))
    }
}
