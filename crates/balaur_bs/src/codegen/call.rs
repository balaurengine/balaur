use super::Kind;
use super::func::{Addr, FnGen, MemPlace, R, RefPlace, err, show};
use super::lend::Taker;
use super::rt::{load, mem, store};
use crate::Error;
use crate::ast::{Block, Expr, ExprKind, Pos, Stmt, StmtKind, Ty};
use crate::vocabulary::words as vocab;
use crate::vocabulary::words::{builtins, math, methods};
use wasm_encoder::{BlockType, Instruction as I, ValType};

/// The name the host registers a math function under: `log` is its `ln`.
fn host_math_name(function: &str) -> &str {
    if function == math::LOG {
        vocab::math::LN
    } else {
        function
    }
}

pub(crate) fn is_math_builtin(name: &str) -> bool {
    name.strip_prefix("math::").is_some_and(|name| {
        wasm_math(name).is_some()
            || super::MATH
                .iter()
                .any(|(function, _)| *function == host_math_name(name))
    })
}

fn wasm_math(name: &str) -> Option<(I<'static>, usize)> {
    Some(match name {
        vocab::math::SQRT => (I::F64Sqrt, 1),
        vocab::math::ABS => (I::F64Abs, 1),
        vocab::math::FLOOR => (I::F64Floor, 1),
        vocab::math::CEIL => (I::F64Ceil, 1),
        vocab::math::MIN => (I::F64Min, 2),
        vocab::math::MAX => (I::F64Max, 2),
        _ => return None,
    })
}

impl FnGen<'_> {
    /// A function's name as a value: its slot in the module's table.
    pub(crate) fn fn_value(&mut self, name: &str, pos: Pos) -> R<Ty> {
        let sig = &self.g.sigs[name];
        if sig.kind != Kind::Script || sig.owner.is_some() || self.g.lends_to(name) {
            return err(
                pos,
                format!(
                    "only a script's own plain function can be a `fn` value; `{name}` is not one"
                ),
            );
        }
        let slot = self.g.fn_ref(sig.idx, name);
        self.e(I::I32Const(slot as i32));
        // A unit's slots start at its table base.
        if self.g.unit {
            self.emit([I::GlobalGet(super::rt::G_TABLE_BASE), I::I32Add]);
        }
        // copy: a function value's type holds its own signature.
        Ok(Ty::Fn(
            sig.params.clone(),
            Box::new(sig.ret.clone()),
            sig.refs.clone(),
        ))
    }

    // `f(..)` where `f` holds a `fn`: a call through the table.
    fn call_value(&mut self, f: &super::func::LVal, args: &[Expr], pos: Pos, name: &str) -> R<Ty> {
        let Ty::Fn(params, ret, refs) = &f.ty else {
            return err(
                pos,
                format!("`{name}` is a {}, not a function", show(&f.ty)),
            );
        };
        // Called as a script function is, `&mut` arguments stored back; its
        // type says how many it takes, so none is left out.
        let sig = super::Sig {
            idx: 0,
            params: params.clone(),
            refs: refs.clone(),
            ret: (**ret).clone(),
            owner: None,
            kind: Kind::Script,
        };
        let places = self.script_args(&sig, sig.params.len(), args, pos, name)?;
        self.get_raw(f);
        self.spill();
        let (p, r) = self.g.wasm_sig(&sig);
        self.g.calls_indirect.set(true);
        self.e(I::CallIndirect {
            type_index: self.g.type_idx(p, r),
            table_index: 0,
        });
        if let Some(r) = self.store_back(places, &sig.ret) {
            self.get_raw(&r);
        }
        Ok(sig.ret.clone())
    }

    fn host_signature(&self, key: &str) -> Option<&crate::HostSignature> {
        self.g.trap_sites.as_ref()?;
        self.g.host_calls.iter().find(|f| f.key == key)
    }

    /// What the trap lint keeps across a call of the host's `key`.
    fn host_sites(&self, key: &str, pos: Pos) {
        if key == crate::vocabulary::words::host_calls::PATCH_COMPONENTS {
            self.trap_site(pos, crate::trap_lint::Site::CheckedResult);
        }
        if let Some(site) = self
            .host_signature(key)
            .and_then(|f| crate::trap_lint::effect_site(f.effect))
        {
            self.trap_site(pos, site);
        }
        self.live_result(key, pos);
    }

    fn live_result(&self, key: &str, pos: Pos) {
        if self.host_signature(key).is_some_and(|f| f.live_result) {
            self.trap_site(pos, crate::trap_lint::Site::LiveResult);
        }
    }

    fn trap_callee(&self, pos: Pos, key: &str) {
        if let Some(mut sites) = self.recording(pos) {
            sites.callees.insert(pos, key.to_owned());
        }
    }

    pub(crate) fn call(&mut self, name: &str, args: &[Expr], pos: Pos) -> R<Ty> {
        if let Some((ty, fields)) = builtins::constructor(name) {
            self.trap_site(pos, crate::trap_lint::Site::Read);
            self.args(&vec![Ty::Float; fields], args, pos, name)?;
            return Ok(Ty::Struct(ty.into()));
        }
        if let Some(f) = self.lookup(name) {
            return self.call_value(&f, args, pos, name);
        }
        if let Some(ty) = self.assertion(name, args, pos)? {
            return Ok(ty);
        }
        if self.prelude
            && name.starts_with("__")
            && let Some(ty) = self.intrinsic(name, args, pos)?
        {
            return Ok(ty);
        }
        // A script reaches a built-in type's prelude functions as methods only.
        if !self.prelude && crate::prelude::is_method(name) {
            return err(pos, format!("unknown function `{name}`"));
        }
        if let Some((i, n)) = self.native_math(name) {
            self.trap_site(pos, crate::trap_lint::Site::Read);
            self.args(&vec![Ty::Float; n], args, pos, name)?;
            self.e(i);
            return Ok(Ty::Float);
        }
        let sig = self.g.sigs.get(name).ok_or_else(|| Error {
            pos,
            msg: self.no_function(name),
        })?;
        if matches!(sig.kind, Kind::Extern | Kind::Host) {
            self.editors_only(name, pos)?;
        }
        match sig.kind {
            Kind::ExternAsync | Kind::HostAsync | Kind::Async => {
                return err(
                    pos,
                    format!("`{name}` is async: `await {name}(..)` inside an `async fn`"),
                );
            }
            Kind::Extern | Kind::Host => {
                if sig.kind == Kind::Host {
                    self.host_sites(name, pos);
                }
                let borrowed =
                    self.host_args(&sig.params, &args.iter().collect::<Vec<_>>(), pos, name)?;
                self.e(I::Call(sig.idx));
                for b in borrowed {
                    self.release(&b);
                }
            }
            Kind::Script if sig.owner.is_some() => {
                return err(
                    pos,
                    format!("`{name}` is a method: call it as `self.{name}(..)`"),
                );
            }
            Kind::Script if self.g.lends_to(name) => {
                self.trap_callee(pos, name);
                let held =
                    self.prelude_args(&sig.params, &args.iter().collect::<Vec<_>>(), pos, name)?;
                self.spill();
                self.e(I::Call(self.g.callee(name, sig)));
                self.release_all(held);
            }
            Kind::Script => {
                self.trap_callee(pos, name);
                let places = self.script_args(sig, sig.least(), args, pos, name)?;
                self.spill();
                self.e(I::Call(self.g.callee(name, sig)));
                if let Some(r) = self.store_back(places, &sig.ret) {
                    self.get_raw(&r);
                }
            }
        }
        Ok(sig.ret.clone())
    }

    pub(super) fn native_math(&self, name: &str) -> Option<(I<'static>, usize)> {
        let function = name.strip_prefix("math::")?;
        wasm_math(function).or_else(|| {
            self.g
                .imp
                .math
                .get(host_math_name(function))
                .map(|(idx, n)| (I::Call(*idx), *n))
        })
    }

    // Why `name` calls nothing.
    fn no_function(&self, name: &str) -> String {
        match name.split_once("::") {
            Some((_, f)) => self
                .on_a_component(name, f)
                .unwrap_or_else(|| format!("the engine has no `{name}`")),
            None => format!("unknown function `{name}`"),
        }
    }

    /// An engine function only the editor's files may call, from a file that
    /// is not one.
    fn editors_only(&self, name: &str, pos: Pos) -> R<()> {
        let marked = self.g.host_calls.iter().any(|f| f.editor && f.key == name);
        if !marked || self.g.editor {
            return Ok(());
        }
        err(
            pos,
            format!(
                "`{name}` is the editor's: a game's runtime does not have it. Call it from a file under `editor/`"
            ),
        )
    }

    // A module's function that drives a component is called on it.
    fn on_a_component(&self, name: &str, function: &str) -> Option<String> {
        let mut on: Vec<String> = self
            .g
            .host
            .functions
            .iter()
            .filter_map(|host| {
                let (component, op) = host.key.strip_prefix("node.")?.split_once('.')?;
                (op == function).then(|| format!("`node.{component}.{function}(..)`"))
            })
            .collect();
        if on.is_empty() {
            return None;
        }
        on.sort();
        Some(format!(
            "`{name}` is called on its component: {}",
            on.join(" or ")
        ))
    }

    pub(crate) fn method(&mut self, base: &Expr, name: &str, args: &[Expr], pos: Pos) -> R<Ty> {
        // `node.transform.translate(..)`: an operation a component drives is
        // called on that component.
        if let ExprKind::Field(node, comp) = &base.kind
            && let Some(sig) = self.g.sigs.get(&format!("node.{comp}.{name}"))
            && sig.kind == Kind::Host
        {
            self.editors_only(&format!("node.{comp}.{name}"), pos)?;
            if self.type_of(node)? == Ty::Any {
                return err(
                    pos,
                    format!("`{comp}.{name}` on an `any`: read the node with `.as_node()` first"),
                );
            }
            if self.type_of(node)? != Ty::Node {
                return err(
                    pos,
                    format!("`{comp}.{name}` is called on a node's `{comp}`"),
                );
            }
            self.trap_site(pos, crate::trap_lint::Site::NodeComponent);
            self.host_sites(&format!("node.{comp}.{name}"), pos);
            return self.node_call(node, sig, args, pos, name);
        }
        let place = self.place(base)?;
        let bty = match &place {
            Some(lv) => lv.ty.clone(),
            None => self.type_of(base)?,
        };
        match &bty {
            Ty::Array(_) => self.array_method(base, name, args, pos),
            Ty::Str | Ty::Bytes if name == methods::LEN => {
                self.trap_site(pos, crate::trap_lint::Site::Read);
                if bty == Ty::Str {
                    self.trap_site(pos, crate::trap_lint::Site::StringLen);
                }
                self.args(&[], args, pos, vocab::methods::LEN)?;
                self.expr(base)?;
                let t = self.temp(&bty);
                self.set_raw(&t);
                self.emit([
                    I::LocalGet(t.slots[0]),
                    I::I32Load(mem(4, 2)),
                    I::I64ExtendI32U,
                ]);
                self.release(&t);
                Ok(Ty::Int)
            }
            Ty::Str => self.str_method(base, name, args, pos),
            Ty::Bytes => self.bytes_method(base, name, args, pos),
            Ty::Any => self.any_method(base, name, args, pos),
            Ty::Optional(inner) => self.optional_method(base, inner, name, args, pos),
            Ty::Node => self.node_method(base, name, args, pos),
            Ty::Struct(s)
                if crate::maps::is_map(s) && name == methods::DEEP_COPY && args.is_empty() =>
            {
                self.deep_copy(base, pos)
            }
            Ty::Struct(s)
                if crate::maps::is_map(s) && !self.prelude && !crate::maps::is_public(name) =>
            {
                err(
                    pos,
                    format!("no method `{name}` on {}", crate::maps::shown(s)),
                )
            }
            Ty::Struct(s) => {
                if crate::maps::is_map(s) {
                    use crate::trap_lint::Site;
                    match name {
                        methods::HAS => self.trap_site(pos, Site::MapHas),
                        methods::KEYS | methods::LEN | methods::VALUES => {
                            self.trap_site(pos, Site::Read);
                        }
                        methods::REMOVE => self.trap_site(pos, Site::ScriptMemoryWrite),
                        _ => {}
                    }
                }
                self.script_method(base, place, s, name, args, pos)
            }
            _ => err(pos, format!("{} has no methods", show(&bty))),
        }
    }

    /// `map[key]` and `map[key] = value`: the map's own `get` and `set`, which
    /// a script does not call by name.
    pub(crate) fn map_access(&mut self, base: &Expr, name: &str, args: &[Expr], pos: Pos) -> R<Ty> {
        let place = self.place(base)?;
        let bty = match &place {
            Some(lv) => lv.ty.clone(),
            None => self.type_of(base)?,
        };
        let Ty::Struct(s) = bty else {
            return err(pos, format!("{} is no map", show(&bty)));
        };
        self.script_method(base, place, &s, name, args, pos)
    }

    /// Whether this code may call prelude function `key` by name: the prelude
    /// reaches all of its own, a script only those it marks `pub`.
    fn reaches_prelude(&self, key: &str) -> bool {
        self.g.sigs.contains_key(key)
            && (self.prelude || self.g.lazy.get(key).is_some_and(|f| f.public))
    }

    // `v.m(..)` on a class: its pointer, which the call lends and never moves.
    fn script_method(
        &mut self,
        base: &Expr,
        place: Option<super::func::LVal>,
        s: &str,
        name: &str,
        args: &[Expr],
        pos: Pos,
    ) -> R<Ty> {
        let bty = Ty::Struct(s.to_string());
        let key = format!("{s}.{name}");
        let sig = self.g.sigs.get(&key).ok_or(Error {
            pos,
            msg: format!("no method `{name}` on {s}"),
        })?;
        self.may_name(&key, pos)?;
        self.trap_callee(pos, &key);
        if sig.kind == Kind::Async {
            return err(
                pos,
                format!("`{key}` is async: `await self.{name}(..)` inside an `async fn`"),
            );
        }
        // A class is shared, so any expression holding one will do.
        let (lv, held) = if let Some(lv) = place {
            (lv, None)
        } else {
            self.expr(base)?;
            let t = self.temp(&bty);
            self.set_raw(&t);
            (t.clone(), Some(t))
        };
        self.get_raw(&lv);
        if self.g.lends_to(&key) {
            let lent =
                self.prelude_args(&sig.params, &args.iter().collect::<Vec<_>>(), pos, &key)?;
            self.spill();
            self.e(I::Call(sig.idx));
            self.release_all(lent);
            if let Some(t) = held {
                self.release(&t);
            }
            return Ok(sig.ret.clone());
        }
        let places = self.script_args(sig, sig.least(), args, pos, &key)?;
        self.spill();
        self.e(I::Call(sig.idx));
        let ret = self.store_back(places, &sig.ret);
        if let Some(t) = held {
            self.release(&t);
        }
        if let Some(r) = ret {
            self.get_raw(&r);
        }
        Ok(sig.ret.clone())
    }

    /// A script call's arguments, `least` of them at the fewest and the rest
    /// nil. A `&mut` one is a variable or a field, passed as it is, and no
    /// other place the call changes may overlap it: each comes back on its
    /// own and the last stored would win.
    pub(crate) fn script_args(
        &mut self,
        sig: &super::Sig,
        least: usize,
        args: &[Expr],
        pos: Pos,
        name: &str,
    ) -> R<Vec<RefPlace>> {
        self.arg_count(least, sig.params.len(), args.len(), args.last(), pos, name)?;
        let mut places: Vec<RefPlace> = vec![];
        for ((want, by_ref), a) in sig.params.iter().zip(&sig.refs).zip(args) {
            if !by_ref {
                self.expr_as(a, want)?;
                continue;
            }
            let Some(lv) = self.place(a)? else {
                // A field of a class: lent from its object, and stored back.
                if let Some(mp) = self.mem_place(a)?
                    && mp.stable
                {
                    if mp.ty != *want {
                        return err(
                            a.pos,
                            format!("expected {}, got {}", show(want), show(&mp.ty)),
                        );
                    }
                    self.mem_get_raw(&mp);
                    places.push(RefPlace::Mem(mp));
                    continue;
                }
                return err(
                    a.pos,
                    format!("`{name}` changes this argument: pass a variable or a field"),
                );
            };
            if lv.ty != *want {
                return err(
                    a.pos,
                    format!("expected {}, got {}", show(want), show(&lv.ty)),
                );
            }
            let overlaps = |o: &super::func::LVal| o.slots.iter().any(|s| lv.slots.contains(s));
            let locals = places.iter().filter_map(|p| match p {
                RefPlace::Local(l) => Some(l),
                RefPlace::Mem(_) => None,
            });
            if locals.into_iter().any(overlaps) {
                return err(
                    a.pos,
                    format!(
                        "`{name}` would change this twice: it is part of another `&mut` argument"
                    ),
                );
            }
            self.get_raw(&lv);
            places.push(RefPlace::Local(lv));
        }
        for want in &sig.params[args.len()..] {
            self.nil_as(want, pos)?;
        }
        Ok(places)
    }

    /// After a call with `&mut` arguments: the result set aside, each
    /// argument stored back where it came from. The result, if set aside.
    pub(crate) fn store_back(
        &mut self,
        places: Vec<RefPlace>,
        ret: &Ty,
    ) -> Option<super::func::LVal> {
        if places.is_empty() {
            return None;
        }
        let r = self.alloc(ret);
        self.set_raw(&r);
        for p in places.into_iter().rev() {
            match p {
                RefPlace::Local(lv) => self.set_raw(&lv),
                RefPlace::Mem(mp) => {
                    self.mem_set_raw(&mp);
                    if let Some(t) = &mp.release {
                        self.release(t);
                    }
                }
            }
        }
        Some(r)
    }

    // `node.f(a)` is the host's `f(node, a)`.
    fn node_method(&mut self, base: &Expr, name: &str, args: &[Expr], pos: Pos) -> R<Ty> {
        let takes_node = |s: &super::Sig| s.params.first() == Some(&Ty::Node);
        let sig = self
            .g
            .sigs
            .get(name)
            .filter(|s| s.kind == Kind::Extern && takes_node(s));
        let sig = sig.or_else(|| {
            self.g
                .sigs
                .get(&format!("node.{name}"))
                .filter(|s| s.kind == Kind::Host && takes_node(s))
        });
        let sig = sig.ok_or(Error {
            pos,
            msg: format!("no host function `{name}(node: Node, ..)`"),
        })?;
        if sig.kind == Kind::Host {
            let key = format!("node.{name}");
            let (effect, live) = self
                .host_signature(&key)
                .map_or((crate::HostEffect::default(), false), |f| {
                    (f.effect, f.live_receiver)
                });
            for site in crate::trap_lint::node_sites(name, effect, live) {
                self.trap_site(pos, site);
            }
            if name == vocab::host_calls::GET_NODE {
                self.trap_site(pos, crate::trap_lint::Site::NodePath);
            }
            self.live_result(&key, pos);
        }
        self.node_call(base, sig, args, pos, name)
    }

    fn node_call(
        &mut self,
        base: &Expr,
        sig: &super::Sig,
        args: &[Expr],
        pos: Pos,
        name: &str,
    ) -> R<Ty> {
        self.expr(base)?;
        let borrowed = self.host_args(
            &sig.params[1..],
            &args.iter().collect::<Vec<_>>(),
            pos,
            name,
        )?;
        self.e(I::Call(sig.idx));
        for b in borrowed {
            self.release(&b);
        }
        Ok(sig.ret.clone())
    }

    pub(crate) fn any_method(&mut self, base: &Expr, name: &str, args: &[Expr], pos: Pos) -> R<Ty> {
        if !self.reaches_prelude(&format!("any::{name}")) {
            return self.held_method(base, name, args, pos);
        }
        self.prelude_method(vocab::keywords::ANY, base, name, args, pos)
    }

    /// `value.method(..)` on a `str` or an `any`: the prelude's
    /// `str::method(value, ..)`. The receiver is compiled where it is, not
    /// cloned into a call: a clone is a tree `type_of` has not seen, so each
    /// link of a chain would type the whole chain under it again.
    pub(crate) fn prelude_method(
        &mut self,
        ty: &str,
        base: &Expr,
        name: &str,
        args: &[Expr],
        pos: Pos,
    ) -> R<Ty> {
        let key = format!("{ty}::{name}");
        let sig = &self.g.sigs[&key];
        if args.len() + 1 != sig.params.len() {
            return err(
                pos,
                format!(
                    "`{name}` takes {} argument(s), {} given",
                    sig.params.len() - 1,
                    args.len()
                ),
            );
        }
        if ty == vocab::keywords::STR && crate::prelude::is_method(&key) {
            self.trap_site(pos, crate::trap_lint::Site::Read);
            match name {
                vocab::methods::SPLIT => self.trap_site(pos, crate::trap_lint::Site::StringSplit),
                vocab::methods::CHARS => self.trap_site(pos, crate::trap_lint::Site::StringChars),
                _ => {}
            }
        }
        if ty == vocab::keywords::ANY && crate::prelude::is_method(&key) {
            use crate::trap_lint::Site;
            use vocab::methods;
            match name {
                methods::AS_BOOL
                | methods::AS_FLOAT
                | methods::AS_INT
                | methods::AS_NODE
                | methods::AS_STR
                | methods::DEEP_COPY
                | methods::HAS
                | methods::KEYS
                | methods::KIND
                | methods::LEN
                | methods::SORTED
                | methods::TEXT => self.trap_site(pos, Site::Read),
                methods::INSERT | methods::PUSH | methods::REMOVE => {
                    self.trap_site(pos, Site::ScriptMemoryWrite);
                }
                _ => {}
            }
        }
        let all: Vec<&Expr> = std::iter::once(base).chain(args).collect();
        let held = self.lent(&sig.params, &all, Taker::Prelude)?;
        self.spill();
        self.e(I::Call(self.g.callee(&key, sig)));
        self.release_all(held);
        Ok(sig.ret.clone())
    }

    /// A call to prelude function `key` with its arguments on the stack,
    /// each owned: held for the call, which borrows them, and released after.
    pub(crate) fn call_prelude(&mut self, key: &str) -> Ty {
        let sig = &self.g.sigs[key];
        let held: Vec<_> = sig.params.iter().map(|ty| self.alloc(ty)).collect();
        for temp in held.iter().rev() {
            self.set_raw(temp);
        }
        for temp in &held {
            self.get_raw(temp);
        }
        self.spill();
        self.e(I::Call(self.g.callee(key, sig)));
        let heap = held.into_iter().filter(|temp| temp.ty.is_heap()).collect();
        self.release_all(heap);
        sig.ret.clone()
    }

    // A method an `any` lacks: a `T?`'s, read as nil or not. A string's or a
    // node's is named, with the read it wants first.
    fn held_method(&mut self, base: &Expr, name: &str, args: &[Expr], pos: Pos) -> R<Ty> {
        match (name, args.len()) {
            (vocab::methods::UNWRAP, 0) => return self.expr(base),
            (vocab::methods::OR, 1) => {
                self.trap_site(pos, crate::trap_lint::Site::LazyFallback);
                self.expr(base)?;
                let cell = self.temp(&Ty::Any);
                self.set_raw(&cell);
                self.get_raw(&cell);
                self.e(I::I32Eqz);
                self.depth += 1;
                self.e(I::If(BlockType::Result(ValType::I32)));
                self.release(&cell);
                self.expr_as(&args[0], &Ty::Any)?;
                self.e(I::Else);
                self.take_out(&cell);
                self.e(I::End);
                self.depth -= 1;
                return Ok(Ty::Any);
            }
            _ => {}
        }
        if self.g.sigs.contains_key(&format!("str::{name}")) {
            return err(
                pos,
                format!("an `any` has no `{name}`: read it with `.as_str()` first"),
            );
        }
        let takes_node = |sig: &super::Sig| sig.params.first() == Some(&Ty::Node);
        if self.g.sigs.contains_key(&format!("node.{name}"))
            || self.g.sigs.get(name).is_some_and(takes_node)
        {
            return err(
                pos,
                format!("an `any` has no `{name}`: read it with `.as_node()` first"),
            );
        }
        let names: Vec<String> = crate::prelude::methods(vocab::keywords::ANY)
            .into_iter()
            .map(|method| method.0)
            .collect();
        err(
            pos,
            format!("an `any` has `{}`, not `{name}`", names.join("`, `")),
        )
    }

    // `text.contains(needle)` is the prelude's `str::contains(text, needle)`.
    fn str_method(&mut self, base: &Expr, name: &str, args: &[Expr], pos: Pos) -> R<Ty> {
        if !self.g.sigs.contains_key(&format!("str::{name}")) {
            let names: Vec<String> = crate::prelude::methods(vocab::keywords::STR)
                .into_iter()
                .map(|method| method.0)
                .collect();
            return err(
                pos,
                format!("strings have `len`, `{}`, not `{name}`", names.join("`, `")),
            );
        }
        self.prelude_method(vocab::keywords::STR, base, name, args, pos)
    }

    // `data.slice(0, 4)` is the prelude's `bytes::slice(data, 0, 4)`.
    fn bytes_method(&mut self, base: &Expr, name: &str, args: &[Expr], pos: Pos) -> R<Ty> {
        let kind = vocab::keywords::BYTES;
        if !self.g.sigs.contains_key(&format!("{kind}::{name}")) {
            let names: Vec<String> = crate::prelude::methods(kind)
                .into_iter()
                .map(|method| method.0)
                .collect();
            return err(
                pos,
                format!("bytes have `len`, `{}`, not `{name}`", names.join("`, `")),
            );
        }
        self.trap_site(pos, crate::trap_lint::Site::Read);
        self.prelude_method(kind, base, name, args, pos)
    }

    // `extend` and `sort`, written with what a list has already.
    fn list_sugar(&mut self, base: &Expr, name: &str, args: &[Expr], pos: Pos) -> R<Option<Ty>> {
        match (name, args) {
            // `xs.extend(ys)` pushes each of `ys`.
            ("extend", [other]) => {
                let var = format!("#each{}", self.locals.len());
                let push = Expr {
                    kind: ExprKind::Method(
                        Box::new(base.clone()),
                        vocab::methods::PUSH.into(),
                        vec![Expr {
                            kind: ExprKind::Var(var.clone()),
                            pos,
                        }],
                    ),
                    pos,
                };
                let body = Block {
                    stmts: vec![Stmt {
                        kind: StmtKind::Expr(push),
                        pos,
                    }],
                    tail: None,
                };
                let walk = Stmt {
                    kind: StmtKind::ForEach {
                        var,
                        items: other.clone(),
                        body,
                    },
                    pos,
                };
                self.stmt(&walk)?;
                return Ok(Some(Ty::Void));
            }
            (methods::DEEP_COPY, []) => return self.deep_copy(base, pos).map(Some),
            // `xs.sort()` puts the list in order where it is.
            ("sort", []) => {
                self.trap_site(pos, crate::trap_lint::Site::ScriptMemoryWrite);
                let Some(lv) = self.place(base)? else {
                    return err(
                        pos,
                        "`sort` changes its list: call it on a variable or a field",
                    );
                };
                let t = lv.ty.clone();
                self.expr(base)?;
                self.coerce(&t, &Ty::Any, pos)?;
                self.call_prelude("any::sorted");
                self.unbox_any(&t);
                self.set_owned(&lv);
                return Ok(Some(Ty::Void));
            }
            _ => {}
        }
        Ok(None)
    }

    /// `xs.deep_copy()` on a typed list or map: a copy that shares nothing
    /// with the first, made as an `any`'s is and read back as its type.
    fn deep_copy(&mut self, base: &Expr, pos: Pos) -> R<Ty> {
        self.trap_site(pos, crate::trap_lint::Site::Read);
        let t = self.type_of(base)?;
        if let Ty::Struct(name) = &t
            && crate::maps::is_keyed_by_int(name)
        {
            return err(
                pos,
                "`deep_copy` copies a map with `str` keys, as an `any` holds one",
            );
        }
        self.expr(base)?;
        self.coerce(&t, &Ty::Any, pos)?;
        self.call_prelude("any::deep_copy");
        self.unbox_any(&t);
        Ok(t)
    }

    fn array_method(&mut self, base: &Expr, name: &str, args: &[Expr], pos: Pos) -> R<Ty> {
        if let Some(t) = self.list_sugar(base, name, args, pos)? {
            return Ok(t);
        }
        let (a, et, release) = self.array_ref(base, pos)?;
        let esz = self.g.elem_size(&et) as i32;
        let out = match name {
            methods::LEN => {
                self.trap_site(pos, crate::trap_lint::Site::ListLen);
                self.args(&[], args, pos, vocab::methods::LEN)?;
                self.emit([I::LocalGet(a), I::I32Load(mem(4, 2)), I::I64ExtendI32U]);
                Ty::Int
            }
            methods::GET => {
                let [index] = args else {
                    return err(pos, "`get` takes one index");
                };
                self.trap_site(pos, crate::trap_lint::Site::Read);
                self.array_get(a, &et, esz, index, pos)?
            }
            methods::PUSH => {
                self.trap_site(pos, crate::trap_lint::Site::ScriptMemoryWrite);
                if args.len() != 1 {
                    return err(pos, "`push` takes one value");
                }
                self.expr_as(&args[0], &et)?;
                let v = self.alloc(&et);
                self.set_raw(&v);
                self.emit([
                    I::LocalGet(a),
                    I::I32Const(esz),
                    I::Call(self.g.h.arr_reserve),
                ]);
                let addr = self.end_addr(a, esz, 0);
                for (j, (vt, _)) in self.g.slots(&et).into_iter().enumerate() {
                    self.emit([
                        I::LocalGet(addr),
                        I::LocalGet(v.slots[j]),
                        store(vt, 8 * j as u64),
                    ]);
                }
                self.emit([
                    I::LocalGet(a),
                    I::LocalGet(a),
                    I::I32Load(mem(4, 2)),
                    I::I32Const(1),
                    I::I32Add,
                    I::I32Store(mem(4, 2)),
                ]);
                Ty::Void
            }
            methods::POP => {
                self.trap_site(pos, crate::trap_lint::Site::ListPop);
                self.args(&[], args, pos, vocab::methods::POP)?;
                self.emit([
                    I::LocalGet(a),
                    I::I32Load(mem(4, 2)),
                    I::I32Eqz,
                    I::If(BlockType::Empty),
                    I::Unreachable,
                    I::End,
                ]);
                self.emit([
                    I::LocalGet(a),
                    I::LocalGet(a),
                    I::I32Load(mem(4, 2)),
                    I::I32Const(1),
                    I::I32Sub,
                    I::I32Store(mem(4, 2)),
                ]);
                let addr = self.end_addr(a, esz, 0);
                for (j, (vt, _)) in self.g.slots(&et).into_iter().enumerate() {
                    self.emit([I::LocalGet(addr), load(vt, 8 * j as u64)]);
                }
                et.clone()
            }
            methods::INSERT => {
                self.trap_site(pos, crate::trap_lint::Site::ListInsert);
                self.array_insert(a, &et, esz, args, pos)?
            }
            methods::REMOVE => {
                self.trap_site(pos, crate::trap_lint::Site::ListIndex);
                self.array_remove(a, &et, esz, args, pos)?
            }
            _ => {
                return err(
                    pos,
                    format!(
                        "arrays have `len`, `get`, `push`, `pop`, `insert`, `remove`, `extend`, `sort` and `deep_copy`, not `{name}`"
                    ),
                );
            }
        };
        if let Some(r) = release {
            self.release(&r);
        }
        Ok(out)
    }

    // The address just past the last element, plus `extra` elements.
    fn end_addr(&mut self, a: u32, esz: i32, extra: i32) -> u32 {
        let addr = self.local(ValType::I32);
        self.emit([
            I::LocalGet(a),
            I::I32Load(mem(12, 2)),
            I::LocalGet(a),
            I::I32Load(mem(4, 2)),
        ]);
        self.emit([
            I::I32Const(extra),
            I::I32Add,
            I::I32Const(esz),
            I::I32Mul,
            I::I32Add,
            I::LocalSet(addr),
        ]);
        addr
    }

    // Traps unless `i` is below the length, or at it when `room` allows the end.
    fn checked_index(&mut self, a: u32, idx: &Expr, room: bool) -> R<u32> {
        let i = self.index_local(idx)?;
        self.assert_index(a, i, room);
        Ok(i)
    }

    fn assert_index(&mut self, a: u32, i: u32, room: bool) {
        self.emit([
            I::LocalGet(i),
            I::LocalGet(a),
            I::I32Load(mem(4, 2)),
            I::I64ExtendI32U,
            if room { I::I64GtU } else { I::I64GeU },
            I::If(BlockType::Empty),
            I::Unreachable,
            I::End,
        ]);
    }

    // The address of element `i`, kept in a local.
    fn element_at(&mut self, a: u32, i: u32, esz: i32) -> u32 {
        let addr = self.local(ValType::I32);
        self.emit([
            I::LocalGet(a),
            I::I32Load(mem(12, 2)),
            I::LocalGet(i),
            I::I32WrapI64,
            I::I32Const(esz),
            I::I32Mul,
            I::I32Add,
            I::LocalSet(addr),
        ]);
        addr
    }

    // `(len - i - skip) * esz` bytes: what lies after the gap being opened or closed.
    fn tail_bytes(&mut self, a: u32, i: u32, esz: i32, skip: i32) {
        self.emit([
            I::LocalGet(a),
            I::I32Load(mem(4, 2)),
            I::LocalGet(i),
            I::I32WrapI64,
            I::I32Sub,
            I::I32Const(skip),
            I::I32Sub,
            I::I32Const(esz),
            I::I32Mul,
        ]);
    }

    fn bump_len(&mut self, a: u32, by: i32) {
        self.emit([
            I::LocalGet(a),
            I::LocalGet(a),
            I::I32Load(mem(4, 2)),
            I::I32Const(by),
            I::I32Add,
            I::I32Store(mem(4, 2)),
        ]);
    }

    fn array_get(&mut self, a: u32, et: &Ty, esz: i32, index: &Expr, pos: Pos) -> R<Ty> {
        let i = self.index_local(index)?;
        let optional = Ty::Optional(Box::new(et.clone()));
        let results = self
            .g
            .slots(&optional)
            .into_iter()
            .map(|(slot, _)| slot)
            .collect();
        self.emit([
            I::LocalGet(i),
            I::LocalGet(a),
            I::I32Load(mem(4, 2)),
            I::I64ExtendI32U,
            I::I64LtU,
            I::If(BlockType::FunctionType(self.g.type_idx(vec![], results))),
        ]);
        let addr = self.element_at(a, i, esz);
        self.mem_read(&MemPlace {
            addr: Addr::Local(addr),
            ty: et.clone(),
            off: 0,
            release: None,
            stable: false,
        });
        self.e(I::I32Const(1));
        self.e(I::Else);
        self.nil_as(&optional, pos)?;
        self.e(I::End);
        Ok(optional)
    }

    // `xs.insert(i, v)`: what was at `i` and after moves up one.
    fn array_insert(&mut self, a: u32, et: &Ty, esz: i32, args: &[Expr], pos: Pos) -> R<Ty> {
        if args.len() != 2 {
            return err(pos, "`insert` takes an index and a value");
        }
        let i = self.checked_index(a, &args[0], true)?;
        self.expr_as(&args[1], et)?;
        // The value can resize the same array before we open the gap.
        self.assert_index(a, i, true);
        let v = self.alloc(et);
        self.set_raw(&v);
        self.emit([
            I::LocalGet(a),
            I::I32Const(esz),
            I::Call(self.g.h.arr_reserve),
        ]);
        let at = self.element_at(a, i, esz);
        self.emit([
            I::LocalGet(at),
            I::I32Const(esz),
            I::I32Add,
            I::LocalGet(at),
        ]);
        self.tail_bytes(a, i, esz, 0);
        self.e(I::MemoryCopy {
            src_mem: 0,
            dst_mem: 0,
        });
        for (j, (vt, _)) in self.g.slots(et).into_iter().enumerate() {
            self.emit([
                I::LocalGet(at),
                I::LocalGet(v.slots[j]),
                store(vt, 8 * j as u64),
            ]);
        }
        self.bump_len(a, 1);
        Ok(Ty::Void)
    }

    // `xs.remove(i)`: the element leaves the array to the caller, and what was
    // after it moves down one.
    fn array_remove(&mut self, a: u32, et: &Ty, esz: i32, args: &[Expr], pos: Pos) -> R<Ty> {
        if args.len() != 1 {
            return err(pos, "`remove` takes an index");
        }
        let i = self.checked_index(a, &args[0], false)?;
        let at = self.element_at(a, i, esz);
        for (j, (vt, _)) in self.g.slots(et).into_iter().enumerate() {
            self.emit([I::LocalGet(at), load(vt, 8 * j as u64)]);
        }
        let v = self.alloc(et);
        self.set_raw(&v);
        self.emit([
            I::LocalGet(at),
            I::LocalGet(at),
            I::I32Const(esz),
            I::I32Add,
        ]);
        self.tail_bytes(a, i, esz, 1);
        self.e(I::MemoryCopy {
            src_mem: 0,
            dst_mem: 0,
        });
        self.bump_len(a, -1);
        self.get_raw(&v);
        Ok(et.clone())
    }
}
