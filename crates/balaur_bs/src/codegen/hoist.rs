// A counted loop that indexes arrays by its own variable runs a copy without
// bounds checks once one test at the top puts every index in range: on an
// interpreter the check and the header loads are most of an access.

use super::func::{FnGen, LVal, R};
use crate::ast::{Block, Expr, ExprKind, Part, Pos, Stmt, StmtKind, Ty};
use crate::trap_lint::Site;
use crate::vocabulary::words;
use wasm_encoder::{BlockType, Instruction as I, ValType};

/// Inside an unchecked copy: the loop variable, each array's data pointer,
/// and the variable times each element size, worked out once an iteration.
pub(crate) struct Fast {
    pub var: u32,
    pub arrays: Vec<(u32, u32)>,
    bounded: Option<u32>,
    pub scaled: Vec<(i32, u32)>,
}

/// What a body does that decides whether its arrays can be hoisted.
struct Scan<'f, 'g> {
    fg: &'f FnGen<'g>,
    var: String,
    var_slot: u32,
    arrays: Vec<(u32, Ty)>,
    roots: Vec<String>,
    bound: Vec<String>,
    ok: bool,
    // Hoisting has a runtime fallback. A lint proof only keeps facts through known local writes.
    writes: Option<Vec<String>>,
    counter_changed: bool,
}

impl Scan<'_, '_> {
    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
        if let Some(t) = &b.tail {
            self.expr(t);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::Let { name, init, .. } => {
                self.bound.push(name.clone());
                self.expr(init);
            }
            StmtKind::Assign { target, value, .. } => {
                self.assign(target);
                self.expr(value);
            }
            StmtKind::Expr(e) | StmtKind::Return(Some(e)) => self.expr(e),
            StmtKind::While { cond, body } => {
                self.expr(cond);
                self.block(body);
            }
            StmtKind::Loop(body) => self.block(body),
            StmtKind::ForRange {
                var,
                from,
                to,
                body,
            } => {
                self.bound.push(var.clone());
                self.expr(from);
                self.expr(to);
                self.block(body);
            }
            StmtKind::ForEach { var, items, body } => {
                self.bound.push(var.clone());
                self.expr(items);
                self.block(body);
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }

    // Writing the loop variable or an array itself (not one of its elements)
    // could move what the check vouched for.
    fn assign(&mut self, target: &Expr) {
        let place = self.fg.place(target);
        self.counter_changed |= self.is_counter(target);
        if let Some(writes) = &mut self.writes {
            if let (ExprKind::Var(name), Ok(Some(lv))) = (&target.kind, &place)
                && matches!(lv.ty, Ty::Int | Ty::Float | Ty::Bool | Ty::Str)
            {
                if !writes.contains(name) {
                    writes.push(name.clone());
                }
            } else {
                self.writes = None;
            }
        }
        match place {
            Ok(Some(lv)) => {
                let hits = |s: &u32| *s == self.var_slot || self.arrays.iter().any(|(a, _)| a == s);
                if lv.slots.iter().any(hits) || matches!(lv.ty, Ty::Array(_) | Ty::Struct(_)) {
                    self.ok = false;
                }
            }
            Ok(None) => self.expr(target),
            Err(_) => self.ok = false,
        }
    }

    fn is_counter(&self, expr: &Expr) -> bool {
        matches!(&expr.kind, ExprKind::Var(name) if name == &self.var)
    }

    fn reads_length(&mut self, base: &Expr, name: &str, args: &[Expr]) -> bool {
        if name != words::methods::LEN || !args.is_empty() {
            return false;
        }
        let Ok(Some(place)) = self.fg.place(base) else {
            return false;
        };
        let builtin = match place.ty {
            Ty::Array(_) | Ty::Any | Ty::Str => true,
            Ty::Struct(name) => crate::maps::is_map(&name),
            _ => false,
        };
        if builtin && let Some(name) = root(base) {
            self.roots.push(name);
        }
        builtin
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            // A call could resize an array through another reference to it.
            ExprKind::Call(name, args) => {
                self.counter_changed |= args.iter().any(|arg| self.is_counter(arg));
                if words::builtins::constructor(name).is_none()
                    && self.fg.native_math(name).is_none()
                {
                    self.writes = None;
                    self.ok = false;
                }
                for a in args {
                    self.expr(a);
                }
            }
            ExprKind::Method(base, name, args) => {
                if !self.reads_length(base, name, args) {
                    self.counter_changed |=
                        self.is_counter(base) || args.iter().any(|arg| self.is_counter(arg));
                    self.writes = None;
                    self.ok = false;
                }
                self.expr(base);
                for arg in args {
                    self.expr(arg);
                }
            }
            ExprKind::Await(_) | ExprKind::Resumed(..) => {
                self.ok = false;
                self.writes = None;
                self.counter_changed = true;
            }
            ExprKind::Index(arr, idx) => {
                if matches!(&idx.kind, ExprKind::Var(v) if *v == self.var)
                    && let Ok(Some(LVal {
                        ty: Ty::Array(et),
                        slots,
                    })) = self.fg.place(arr)
                {
                    if !self.arrays.iter().any(|(a, _)| *a == slots[0]) {
                        self.arrays.push((slots[0], *et));
                    }
                    if let Some(root) = root(arr) {
                        self.roots.push(root);
                    }
                }
                self.expr(arr);
                self.expr(idx);
            }
            ExprKind::Bin(_, a, b) | ExprKind::ArrayRepeat(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Unary(_, a) | ExprKind::Cast(a, _) | ExprKind::Field(a, _) => self.expr(a),
            ExprKind::Interp(parts) => {
                for p in parts {
                    if let Part::Value(v) = p {
                        self.expr(v);
                    }
                }
            }
            ExprKind::StructLit(_, fields) => fields.iter().for_each(|(_, v)| self.expr(v)),
            ExprKind::ArrayLit(items) => items.iter().for_each(|v| self.expr(v)),
            ExprKind::MapLit(entries) => entries.iter().for_each(|(key, value)| {
                self.expr(key);
                self.expr(value);
            }),
            ExprKind::If(c, t, el) => {
                self.expr(c);
                self.block(t);
                if let Some(b) = el {
                    self.block(b);
                }
            }
            ExprKind::Block(b) => self.block(b),
            ExprKind::Match(..) => unreachable!("`enums::lower` makes a `match` a block"),
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Nil
            | ExprKind::Str(_)
            | ExprKind::Var(_)
            | ExprKind::SelfRef => {}
        }
    }
}

/// The variable an array expression starts from: `xs` in `xs`, `self` in `self.xs`.
fn root(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Var(n) => Some(n.clone()),
        ExprKind::SelfRef => Some(words::keywords::SELF.into()),
        ExprKind::Field(b, _) => root(b),
        _ => None,
    }
}

impl FnGen<'_> {
    pub(crate) fn foreach_writes(&self, var: &str, item: &LVal, body: &Block, pos: Pos) {
        if self.g.trap_sites.is_some() && !item.slots.is_empty() {
            self.hoistable(var, item, body, None, pos);
        }
    }

    /// The arrays `body` indexes by the loop variable `i`, when nothing in it
    /// can resize one. A debug build keeps one copy of each statement.
    fn hoistable(
        &self,
        var: &str,
        i: &LVal,
        body: &Block,
        bounded: Option<u32>,
        pos: Pos,
    ) -> (Vec<(u32, i32)>, Option<u32>) {
        if self.g.imp.dbg_probe != u32::MAX {
            return (vec![], None);
        }
        let mut scan = Scan {
            fg: self,
            var: var.to_string(),
            var_slot: i.slots[0],
            arrays: vec![],
            roots: vec![],
            bound: vec![],
            ok: true,
            writes: self.g.trap_sites.as_ref().map(|_| Vec::new()),
            counter_changed: false,
        };
        scan.block(body);
        // A binding can change the receiver or callable the scan resolved.
        let shadowed = scan
            .bound
            .iter()
            .any(|n| *n == scan.var || scan.roots.contains(n));
        if !scan.counter_changed {
            self.trap_site(pos, Site::StableLoopCounter);
        }
        let bounded = bounded.filter(|_| scan.writes.is_some());
        if !shadowed
            && let Some(sites) = &self.g.trap_sites
            && let Some(writes) = scan.writes
            && !self.prelude
            && self.module.is_empty()
            && pos.line > 0
        {
            sites.borrow_mut().loop_writes.insert(pos, writes);
        }
        if !scan.ok || shadowed {
            return (vec![], None);
        }
        let arrays = scan
            .arrays
            .into_iter()
            .map(|(slot, et)| (slot, self.g.elem_size(&et) as i32))
            .collect();
        (arrays, bounded)
    }

    pub(crate) fn lint_loop_bound(&self, from: &Expr, to: &Expr) -> R<Option<u32>> {
        if let Some(sites) = &self.g.trap_sites
            && matches!(from.kind, ExprKind::Int(start) if start >= 0)
            && sites.borrow().checks.contains(&(to.pos, Site::ListLen))
            && let ExprKind::Method(base, name, args) = &to.kind
            && name == words::methods::LEN
            && args.is_empty()
            && let Some(place) = self.place(base)?
            && matches!(place.ty, Ty::Array(_))
        {
            return Ok(Some(place.slots[0]));
        }
        Ok(None)
    }

    /// `for i in from..to { body }` with `i` and `end` set: the unchecked copy
    /// behind a test that every hoisted array is at least `end` long.
    pub(crate) fn counted_loop(
        &mut self,
        var: &str,
        i: &LVal,
        end: u32,
        body: &Block,
        bounded: Option<u32>,
        pos: Pos,
    ) -> R<()> {
        let (arrays, bounded) = self.hoistable(var, i, body, bounded, pos);
        if arrays.is_empty() {
            return self.count(i, end, body);
        }
        self.emit([I::LocalGet(i.slots[0]), I::I64Const(0), I::I64GeS]);
        for (a, _) in &arrays {
            self.emit([
                I::LocalGet(end),
                I::LocalGet(*a),
                I::I32Load(super::rt::mem(4, 2)),
                I::I64ExtendI32U,
                I::I64LeS,
                I::I32And,
            ]);
        }
        self.open(I::If(BlockType::Empty));
        let mut fast = Fast {
            var: i.slots[0],
            bounded,
            arrays: vec![],
            scaled: vec![],
        };
        for (a, esz) in arrays {
            let data = self.local(ValType::I32);
            self.emit([
                I::LocalGet(a),
                I::I32Load(super::rt::mem(12, 2)),
                I::LocalSet(data),
            ]);
            fast.arrays.push((a, data));
            if !fast.scaled.iter().any(|(e, _)| *e == esz) {
                let l = self.local(ValType::I32);
                fast.scaled.push((esz, l));
            }
        }
        self.fast.push(fast);
        let unchecked = self.count(i, end, body);
        self.fast.pop();
        unchecked?;
        self.e(I::Else);
        self.count(i, end, body)?;
        self.close();
        Ok(())
    }

    /// At the top of an unchecked iteration: the variable times each size.
    pub(crate) fn scale_index(&mut self) {
        let Some(fast) = self.fast.last() else {
            return;
        };
        let (var, scaled) = (fast.var, fast.scaled.clone());
        for (esz, l) in scaled {
            self.emit([
                I::LocalGet(var),
                I::I32WrapI64,
                I::I32Const(esz),
                I::I32Mul,
                I::LocalSet(l),
            ]);
        }
    }

    /// `arr[idx]`'s data pointer and scaled index, inside an unchecked copy.
    pub(crate) fn fast_element(&self, arr: &Expr, idx: &Expr) -> Option<(u32, u32, bool)> {
        let fast = self.fast.last()?;
        let Ok(Some(i)) = self.place(idx) else {
            return None;
        };
        let Ok(Some(a)) = self.place(arr) else {
            return None;
        };
        if i.slots[0] != fast.var {
            return None;
        }
        let Ty::Array(et) = &a.ty else {
            return None;
        };
        let esz = self.g.elem_size(et) as i32;
        let data = fast.arrays.iter().find(|(slot, _)| *slot == a.slots[0])?.1;
        let scaled = fast.scaled.iter().find(|(e, _)| *e == esz)?.1;
        Some((data, scaled, fast.bounded == Some(a.slots[0])))
    }
}
