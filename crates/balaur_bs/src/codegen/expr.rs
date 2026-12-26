use super::Site;
use super::func::{FnGen, LVal, Mode, R, any_read, err, op_text, show, vector_fn};
use super::lend::Taker;
use super::rt::{load, mem, store};
use crate::Error;
use crate::ast::{BinOp, Block, Expr, ExprKind, Part, Pos, StmtKind, Ty, UnOp};
use crate::vocabulary::words;
use wasm_encoder::{BlockType, Instruction as I, ValType};

impl FnGen<'_> {
    pub(crate) fn expr(&mut self, e: &Expr) -> R<Ty> {
        Ok(match &e.kind {
            ExprKind::Int(v) => {
                self.e(I::I64Const(*v));
                Ty::Int
            }
            ExprKind::Float(v) => {
                self.e(I::F64Const((*v).into()));
                Ty::Float
            }
            ExprKind::Bool(b) => {
                self.e(I::I32Const(i32::from(*b)));
                Ty::Bool
            }
            ExprKind::Str(s) => {
                let at = self.g.str_addr(s);
                self.emit(at);
                Ty::Str
            }
            ExprKind::Nil => {
                return err(
                    e.pos,
                    "`nil` needs the type it stands for: `let x: T? = nil`",
                );
            }
            ExprKind::Interp(parts) => {
                self.interp(parts)?;
                Ty::Str
            }
            ExprKind::Var(n) if self.lookup(n).is_none() && self.g.consts.contains_key(n) => {
                let c = self.g.consts[n].clone();
                self.trap_constant(e.pos, &c);
                self.expr(&c)?
            }
            ExprKind::Var(n) if self.lookup(n).is_none() && self.g.sigs.contains_key(n) => {
                self.fn_value(n, e.pos)?
            }
            ExprKind::Index(arr, idx) if self.type_of(arr).ok() == Some(Ty::Any) => {
                let by = if self.type_of(idx)? == Ty::Str {
                    "#get"
                } else {
                    "#at"
                };
                self.prelude_method(
                    words::keywords::ANY,
                    arr,
                    by,
                    std::slice::from_ref(&**idx),
                    e.pos,
                )?
            }
            ExprKind::Field(base, f) if self.type_of(base).ok() == Some(Ty::Any) => {
                return err(
                    e.pos,
                    format!("an `any` has no fields: read the key as `[\"{f}\"]`"),
                );
            }
            ExprKind::Var(_) | ExprKind::SelfRef | ExprKind::Field(..) | ExprKind::Index(..) => {
                self.read(e)?
            }
            ExprKind::Bin(op, a, b) => self.binary(*op, a, b, e.pos)?,
            ExprKind::Unary(op, a) => self.unary(*op, a, e.pos)?,
            ExprKind::Call(name, args) => self.call(name, args, e.pos)?,
            ExprKind::Method(base, name, args) => {
                self.dropped_property_call(base, name, args, e.pos)?;
                self.method(base, name, args, e.pos)?
            }
            ExprKind::StructLit(s, fields) => self.struct_lit(s, fields, e.pos)?,
            ExprKind::ArrayLit(items) => self.array_lit(items, None, e.pos)?,
            ExprKind::MapLit(_) => {
                return err(
                    e.pos,
                    "a map literal is typed by where it goes: `let ages: { str: int } = { \"ada\": 36 };`",
                );
            }
            ExprKind::ArrayRepeat(v, n) => self.array_repeat(v, n)?,
            ExprKind::If(c, then, els) => self.if_expr(c, then, els.as_ref(), e.pos)?,
            ExprKind::Block(b) => {
                self.scopes.push(vec![]);
                let t = self.block_body(b)?;
                self.scopes.pop();
                t
            }
            ExprKind::Match(..) => unreachable!("`enums::lower` makes a `match` a block"),
            ExprKind::Cast(a, to) => self.cast(a, to, e.pos)?,
            ExprKind::Await(_) => {
                return err(
                    e.pos,
                    "`await` goes in an `async fn`, as a statement, a `let` or an assignment",
                );
            }
            ExprKind::Resumed(ty, site) => self.resumed(ty, *site, e.pos)?,
        })
    }

    // A variable, a field or an element: a retained copy of what is there.
    fn read(&mut self, e: &Expr) -> R<Ty> {
        // `map[key]`: its value, nil for a missing key.
        if let ExprKind::Index(base, key) = &e.kind
            && self.map_class(base).is_some()
        {
            return self.map_access(
                base,
                words::methods::GET,
                std::slice::from_ref(&**key),
                e.pos,
            );
        }
        if let Some((node, get, _, ty)) = self.component_access(e)? {
            self.trap_site(e.pos, crate::trap_lint::Site::NodeComponent);
            self.expr(&node)?;
            self.host_call(&get);
            return Ok(ty);
        }
        if let Some(lv) = self.place(e)? {
            self.get_owned(&lv);
            return Ok(lv.ty);
        }
        if let Some(mp) = self.mem_place(e)? {
            self.mem_read(&mp);
            if let Some(r) = &mp.release {
                self.release(r);
            }
            return Ok(mp.ty);
        }
        let ExprKind::Field(base, f) = &e.kind else {
            return err(e.pos, "this cannot be read");
        };
        self.script_unwanted(e, e.pos)?;
        let bt = self.expr(base)?;
        let tmp = self.temp(&bt);
        self.set_raw(&tmp);
        if self.g.is_class(&bt).is_some() {
            let mp = self.object_place(tmp.slots[0], &bt, f, None, e.pos)?;
            self.mem_read(&mp);
            self.release(&tmp);
            return Ok(mp.ty);
        }
        let lv = self.field_of(&tmp, f, e.pos)?;
        self.get_owned(&lv);
        self.release(&tmp);
        Ok(lv.ty)
    }

    fn unary(&mut self, op: UnOp, a: &Expr, pos: Pos) -> R<Ty> {
        let mark = self.code.len();
        let t = self.expr(a)?;
        match (op, &t) {
            (UnOp::Neg, Ty::Int) => {
                self.code.insert(mark, I::I64Const(0));
                self.e(I::I64Sub);
            }
            (UnOp::Neg, Ty::Float) => self.e(I::F64Neg),
            (UnOp::Not, Ty::Bool) => self.e(I::I32Eqz),
            (UnOp::BitNot, Ty::Int) => self.emit([I::I64Const(-1), I::I64Xor]),
            (UnOp::Neg, Ty::Any) => {
                return err(
                    pos,
                    "cannot negate an `any`: read it with `.as_float()` or `.as_int()`",
                );
            }
            (UnOp::Not, Ty::Any) => {
                return err(
                    pos,
                    "`!` needs a bool, not an `any`: read it with `.as_bool()`",
                );
            }
            (UnOp::Neg, _) => return err(pos, format!("cannot negate {}", show(&t))),
            (UnOp::Not, _) => return err(pos, format!("`!` needs a bool, got {}", show(&t))),
            (UnOp::BitNot, Ty::Any) => {
                return err(
                    pos,
                    "`~` needs an int, not an `any`: read it with `.as_int()`",
                );
            }
            (UnOp::BitNot, _) => return err(pos, format!("`~` needs an int, got {}", show(&t))),
        }
        Ok(t)
    }

    fn field_value(
        &self,
        s: &str,
        f: &str,
        t: &Ty,
        fields: &[(String, Expr)],
        pos: Pos,
    ) -> R<Expr> {
        if let Some((_, given)) = fields.iter().find(|(n, _)| n == f) {
            return Ok(given.clone());
        }
        let declared = self
            .g
            .field_defaults
            .get(s)
            .and_then(|defaults| defaults.iter().find(|(n, _)| n == f));
        match declared {
            Some((_, Some(default))) => Ok(default.clone()),
            Some((_, None)) => err(pos, format!("missing required field `{f}` of {s}")),
            None if matches!(t, Ty::Optional(_) | Ty::Any) => Ok(Expr {
                kind: ExprKind::Nil,
                pos,
            }),
            None => err(
                pos,
                format!("missing field `{f}` of {s}: name it, or declare its default in {s}"),
            ),
        }
    }

    fn struct_lit(&mut self, s: &str, fields: &[(String, Expr)], pos: Pos) -> R<Ty> {
        // The converter a vector comes out of an `any` by writes one this way.
        if !self.prelude
            && let Some(made) = vector_fn(s)
        {
            return err(
                pos,
                format!("a {s} is written `{made}(..)`, not `{s} {{ .. }}`"),
            );
        }
        let decl = self.g.structs.get(s).cloned().ok_or(Error {
            pos,
            msg: format!("unknown struct `{s}`"),
        })?;
        if let Some((f, _)) = fields
            .iter()
            .find(|(f, _)| !decl.iter().any(|(n, _)| n == f))
        {
            let names: Vec<String> = decl.iter().map(|(n, _)| format!("`{n}`")).collect();
            return err(
                pos,
                format!("struct {s} has no field `{f}`; it has {}", names.join(", ")),
            );
        }
        for (f, _) in fields {
            self.may_name(&format!("{s}.{f}"), pos)?;
        }
        let ty = Ty::Struct(s.to_string());
        // A class's fields go into a new object, counted once for its holder.
        let obj = self.g.is_class(&ty).is_some().then(|| {
            let size = super::OBJ_HEADER as i32 + 8 * self.g.object_slots(s).len() as i32;
            let obj = self.local(ValType::I32);
            self.emit([
                I::I32Const(size),
                I::Call(self.g.h.alloc),
                I::LocalTee(obj),
                I::I32Const(1),
                I::I32Store(mem(0, 2)),
            ]);
            obj
        });
        let mut off = super::OBJ_HEADER;
        for (f, t) in &decl {
            let fe = self.field_value(s, f, t, fields, pos)?;
            self.expr_as(&fe, t)?;
            if let Some(obj) = obj {
                let v = self.alloc(t);
                self.set_raw(&v);
                for (j, (vt, _)) in self.g.slots(t).into_iter().enumerate() {
                    self.emit([
                        I::LocalGet(obj),
                        I::LocalGet(v.slots[j]),
                        store(vt, off + 8 * j as u64),
                    ]);
                }
                off += 8 * v.slots.len() as u64;
            }
        }
        if let Some(obj) = obj {
            self.e(I::LocalGet(obj));
        }
        Ok(ty)
    }

    fn cast(&mut self, a: &Expr, to: &Ty, pos: Pos) -> R<Ty> {
        let from = self.expr(a)?;
        match (&from, to) {
            (x, y) if x == y => {}
            (Ty::Int, Ty::Float) => self.e(I::F64ConvertI64S),
            (Ty::Float, Ty::Int) => self.e(I::I64TruncSatF64S),
            (Ty::Bool, Ty::Int) => self.e(I::I64ExtendI32U),
            _ => return err(pos, format!("cannot cast {} as {}", show(&from), show(to))),
        }
        Ok(to.clone())
    }

    // What a finished `await` gives back: the host's resolved value, or the result
    // the child fn left in its frame, which is freed once read.
    fn resumed(&mut self, ty: &Ty, site: u32, pos: Pos) -> R<Ty> {
        match self.sites.get(&site).cloned() {
            Some(Site::Host) => {
                let f = match ty {
                    Ty::Int | Ty::Node => self.g.imp.await_i64,
                    Ty::Float => self.g.imp.await_f64,
                    Ty::Bool => self.g.imp.await_i32,
                    Ty::Str | Ty::Bytes | Ty::Array(_) | Ty::Any => self.g.imp.await_heap,
                    Ty::Void => return Ok(Ty::Void),
                    Ty::Map(..) => unreachable!("a map type is made its class before code is made"),
                    Ty::Struct(_) | Ty::Optional(_) | Ty::Fn(..) => {
                        return err(
                            pos,
                            format!("a host `await` cannot return {} yet", show(ty)),
                        );
                    }
                };
                let Mode::Poll { handle, .. } = self.mode else {
                    return err(pos, "`await` outside an async fn");
                };
                self.emit([I::LocalGet(handle), I::Call(f)]);
            }
            Some(Site::Script { child }) => {
                for (j, (vt, _)) in self.g.slots(ty).into_iter().enumerate() {
                    self.emit([I::LocalGet(child), load(vt, 8 + 8 * j as u64)]);
                }
                self.emit([I::LocalGet(child), I::Call(self.g.h.free)]);
            }
            None => return err(pos, "internal: an await site was never started"),
        }
        Ok(ty.clone())
    }

    fn array_repeat(&mut self, v: &Expr, n: &Expr) -> R<Ty> {
        let nt = self.expr(n)?;
        if nt != Ty::Int {
            return err(n.pos, format!("an array length is int, not {}", show(&nt)));
        }
        self.e(I::I32WrapI64);
        let count = self.local(ValType::I32);
        self.e(I::LocalTee(count));
        let et = self.expr(v)?;
        let val = self.alloc(&et);
        self.set_raw(&val);
        let esz = self.g.elem_size(&et) as i32;
        self.emit([I::I32Const(esz), I::Call(self.g.h.arr_new)]);
        let arr = self.local(ValType::I32);
        self.e(I::LocalSet(arr));
        let i = self.local(ValType::I32);
        // In a loop the local still holds the last fill's count.
        self.emit([I::I32Const(0), I::LocalSet(i)]);
        let brk = self.open(I::Block(BlockType::Empty));
        let top = self.open(I::Loop(BlockType::Empty));
        self.emit([
            I::LocalGet(i),
            I::LocalGet(count),
            I::I32GeU,
            I::BrIf(self.depth - brk),
        ]);
        for (j, (vt, heap)) in self.g.slots(&et).into_iter().enumerate() {
            self.emit([
                I::LocalGet(arr),
                I::I32Load(mem(12, 2)),
                I::LocalGet(i),
                I::I32Const(esz),
                I::I32Mul,
                I::I32Add,
                I::LocalGet(val.slots[j]),
            ]);
            if heap.is_some() {
                self.e(I::Call(self.g.h.retain));
            }
            self.e(store(vt, 8 * j as u64));
        }
        self.emit([I::LocalGet(i), I::I32Const(1), I::I32Add, I::LocalSet(i)]);
        self.br(top);
        self.close();
        self.close();
        // Each copy took a reference; the value gives its own back.
        for (s, (_, heap)) in val.slots.iter().copied().zip(self.g.slots(&et)) {
            if let Some(h) = heap {
                self.emit([I::LocalGet(s), I::Call(self.g.dec_fn(&h))]);
            }
        }
        self.e(I::LocalGet(arr));
        Ok(Ty::Array(Box::new(et)))
    }

    pub(crate) fn array_lit(&mut self, items: &[Expr], want: Option<&Ty>, pos: Pos) -> R<Ty> {
        let et = match (items.first(), want) {
            (_, Some(t)) => t.clone(),
            (Some(_), None) => {
                // A map literal is typed by the other elements, and an `any`
                // beside elements of another kind.
                let typed: Vec<&Expr> = items
                    .iter()
                    .filter(|item| !matches!(item.kind, ExprKind::MapLit(_)))
                    .collect();
                let Some(first) = typed.first() else {
                    return self.type_of(&items[0]);
                };
                let mut et = self.type_of(first)?;
                if typed.len() < items.len()
                    && !matches!(et, Ty::Any)
                    && self.map_class(first).is_none()
                {
                    et = Ty::Any;
                }
                // Elements of more than one kind make a list of anys.
                for item in &typed[1..] {
                    let t = self.type_of(item)?;
                    if t != et && !matches!((&et, &t), (Ty::Float, Ty::Int)) {
                        et = if matches!((&et, &t), (Ty::Int, Ty::Float)) {
                            Ty::Float
                        } else {
                            Ty::Any
                        };
                    }
                }
                et
            }
            (None, None) => return err(pos, "`[]` needs a type: `let a: [float] = [];`"),
        };
        let esz = self.g.elem_size(&et) as usize;
        self.emit([
            I::I32Const(items.len() as i32),
            I::I32Const(esz as i32),
            I::Call(self.g.h.arr_new),
        ]);
        let arr = self.local(ValType::I32);
        self.e(I::LocalSet(arr));
        for (k, item) in items.iter().enumerate() {
            self.expr_as(item, &et)?;
            let tmp = self.alloc(&et);
            self.set_raw(&tmp);
            for (j, (vt, _)) in self.g.slots(&et).into_iter().enumerate() {
                self.emit([
                    I::LocalGet(arr),
                    I::I32Load(mem(12, 2)),
                    I::LocalGet(tmp.slots[j]),
                    store(vt, (k * esz + 8 * j) as u64),
                ]);
            }
        }
        self.e(I::LocalGet(arr));
        Ok(Ty::Array(Box::new(et)))
    }

    // The type `e` would have, with nothing emitted.
    pub(crate) fn type_of(&mut self, e: &Expr) -> R<Ty> {
        let at = (std::ptr::from_ref(e) as usize, e.pos.line, e.pos.col);
        // Generated code has no line, and its clones reuse each other's
        // addresses, so only a position tells two expressions apart.
        let known = e.pos.line > 0;
        if known && let Some(t) = self.typed.get(&at) {
            return Ok(t.clone());
        }
        let marks = (
            self.code.len(),
            self.locals.len(),
            self.owned.len(),
            self.patches.len(),
        );
        let t = self.expr(e);
        self.code.truncate(marks.0);
        self.locals.truncate(marks.1);
        self.owned.truncate(marks.2);
        self.patches.truncate(marks.3);
        if known && let Ok(t) = &t {
            self.typed.insert(at, t.clone());
        }
        t
    }

    fn interp(&mut self, parts: &[Part]) -> R<()> {
        if parts.is_empty() {
            let at = self.g.str_addr("");
            self.emit(at);
        }
        for (k, part) in parts.iter().enumerate() {
            match part {
                Part::Text(s) => {
                    let at = self.g.str_addr(s);
                    self.emit(at);
                }
                Part::Value(v) => {
                    let t = self.expr(v)?;
                    self.stringify(&t, v.pos)?;
                }
            }
            if k > 0 {
                self.e(I::Call(self.g.h.concat));
            }
        }
        Ok(())
    }

    pub(crate) fn stringify(&mut self, t: &Ty, pos: Pos) -> R<()> {
        match t {
            Ty::Str => {}
            Ty::Int | Ty::Node => self.e(I::Call(self.g.h.str_of_i64)),
            Ty::Float => self.e(I::Call(self.g.h.str_of_f64)),
            Ty::Bool => {
                let (yes, no) = (
                    self.g.str_addr(words::keywords::TRUE),
                    self.g.str_addr(words::keywords::FALSE),
                );
                self.e(I::If(BlockType::Result(ValType::I32)));
                self.emit(yes);
                self.e(I::Else);
                self.emit(no);
                self.e(I::End);
            }
            // A list, struct, `bytes` or `T?`: what its `any` says of it.
            Ty::Array(_) | Ty::Struct(_) | Ty::Optional(_) | Ty::Bytes => {
                self.box_any(t);
                self.stringify(&Ty::Any, pos)?;
            }
            // What `.text()` says of it.
            Ty::Any => {
                self.call_prelude("any::text");
            }
            _ => {
                return err(
                    pos,
                    format!("{} has no text form; print its fields", show(t)),
                );
            }
        }
        Ok(())
    }

    fn branch(&mut self, b: &Block) -> R<(Ty, Vec<I<'static>>)> {
        let mark = self.code.len();
        self.scopes.push(vec![]);
        let t = self.block_body(b)?;
        self.scopes.pop();
        Ok((t, self.code.drain(mark..).collect()))
    }

    fn if_expr(&mut self, c: &Expr, then: &Block, els: Option<&Block>, pos: Pos) -> R<Ty> {
        // `if c { x } else { nil }`, `{ [] }` or `{ { "k": v } }`: the other
        // branch says what `nil`, `[]` or the map stands for.
        if let Some(e) = els
            && is_open(then) != is_open(e)
        {
            let (open, other) = if is_open(then) { (then, e) } else { (e, then) };
            let t = self.type_of(&Expr {
                kind: ExprKind::If(Box::new(c.clone()), other.clone(), Some(other.clone())),
                pos,
            })?;
            // Beside a branch that gives nothing, `nil` is nothing too.
            if t == Ty::Void && is_nil(open) {
                let empty = Block::default();
                let (a, b) = if is_open(then) {
                    (&empty, e)
                } else {
                    (then, &empty)
                };
                return self.if_expr(c, a, Some(b), pos);
            }
            let want = match t {
                Ty::Any | Ty::Optional(_) => t,
                Ty::Array(_) if !is_nil(open) => t,
                t if is_map_lit(open) => t,
                t => Ty::Optional(Box::new(t)),
            };
            self.if_as(c, then, els, &want, pos)?;
            return Ok(want);
        }
        self.expr_as(c, &Ty::Bool)?;
        self.depth += 1;
        let (tt, mut then_code) = self.branch(then)?;
        let (et, mut else_code) = match els {
            Some(b) => self.branch(b)?,
            None => (Ty::Void, vec![]),
        };
        self.depth -= 1;
        if els.is_none() && tt != Ty::Void {
            return err(
                pos,
                "an `if` without `else` has no value; end the block with `;` or add `else`",
            );
        }
        // A branch that leaves has whatever type the other gives: it never
        // hands a value to the `if`.
        let (tt, et) = match els {
            Some(e) if tt != et && et == Ty::Void && leaves(e) => {
                else_code.push(I::Unreachable);
                (tt.clone(), tt)
            }
            Some(_) if tt != et && tt == Ty::Void && leaves(then) => {
                then_code.push(I::Unreachable);
                (et.clone(), et)
            }
            _ => (tt, et),
        };
        let ty = match (&tt, &et) {
            (Ty::Int, Ty::Float) => {
                then_code.push(I::F64ConvertI64S);
                Ty::Float
            }
            (Ty::Float, Ty::Int) => {
                else_code.push(I::F64ConvertI64S);
                Ty::Float
            }
            _ if els.is_some() && tt != et => {
                return err(
                    pos,
                    format!(
                        "the branches of this `if` differ: {} and {}",
                        show(&tt),
                        show(&et)
                    ),
                );
            }
            _ => tt,
        };
        let flat: Vec<ValType> = self.g.slots(&ty).into_iter().map(|(v, _)| v).collect();
        let bt = match flat.len() {
            0 => BlockType::Empty,
            1 => BlockType::Result(flat[0]),
            _ => BlockType::FunctionType(self.g.type_idx(vec![], flat)),
        };
        self.e(I::If(bt));
        self.code.extend(then_code);
        if els.is_some() {
            self.e(I::Else);
            self.code.extend(else_code);
        }
        self.e(I::End);
        Ok(ty)
    }

    fn logic(&mut self, op: BinOp, a: &Expr, b: &Expr) -> R<Ty> {
        self.expr_as(a, &Ty::Bool).map_err(|e| Error {
            pos: e.pos,
            msg: format!("`{}` needs bools: {}", op_text(op), e.msg),
        })?;
        self.open(I::If(BlockType::Result(ValType::I32)));
        if op == BinOp::Or {
            self.emit([I::I32Const(1), I::Else]);
        }
        self.expr_as(b, &Ty::Bool).map_err(|e| Error {
            pos: e.pos,
            msg: format!("`{}` needs bools: {}", op_text(op), e.msg),
        })?;
        if op == BinOp::And {
            self.emit([I::Else, I::I32Const(0)]);
        }
        self.close();
        Ok(Ty::Bool)
    }

    fn binary(&mut self, op: BinOp, a: &Expr, b: &Expr, pos: Pos) -> R<Ty> {
        if matches!(op, BinOp::And | BinOp::Or) {
            return self.logic(op, a, b);
        }
        if matches!(op, BinOp::Eq | BinOp::Ne) {
            match (&a.kind, &b.kind) {
                (_, ExprKind::Nil) => return self.nil_compare(a, op, pos),
                (ExprKind::Nil, _) => return self.nil_compare(b, op, pos),
                _ => {}
            }
            if let Ok(ty @ (Ty::Str | Ty::Bytes)) = self.type_of(a)
                && self.type_of(b).ok().as_ref() == Some(&ty)
            {
                return self.str_compare(op, a, b, &ty);
            }
        }
        let mut ta = self.expr(a)?;
        let mark = self.code.len();
        let mut tb = self.expr(b)?;
        let plain = |t: &Ty| {
            matches!(
                t,
                Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Bytes | Ty::Node
            )
        };
        // `==` asks whether the `any` holds that value, so nil is no `false`
        // and no `""`: both are compared as values. Anything but `==` wants the
        // `any` read first.
        let mixed = (ta == Ty::Any && plain(&tb)) || (tb == Ty::Any && plain(&ta));
        if mixed && matches!(op, BinOp::Eq | BinOp::Ne) {
            return self.equal_as_values(op, &ta, &tb, pos);
        }
        let boxed = |t: &Ty| matches!(t, Ty::Array(_) | Ty::Struct(_) | Ty::Optional(_));
        if ta == Ty::Any || tb == Ty::Any {
            if (ta == tb || boxed(&ta) || boxed(&tb)) && matches!(op, BinOp::Eq | BinOp::Ne) {
                return self.equal_as_values(op, &ta, &tb, pos);
            }
            let read =
                any_read(if ta == Ty::Any { &tb } else { &ta }).unwrap_or(words::methods::AS_FLOAT);
            return err(
                pos,
                format!(
                    "`{}` on an `any`: read it first, as with `.{read}()`",
                    op_text(op)
                ),
            );
        }
        if op.is_bitwise() && (ta != Ty::Int || tb != Ty::Int) {
            return err(
                pos,
                format!(
                    "`{}` takes two ints, got {} and {}",
                    op_text(op),
                    show(&ta),
                    show(&tb)
                ),
            );
        }
        if ta == Ty::Int && tb == Ty::Float {
            self.code.insert(mark, I::F64ConvertI64S);
            ta = Ty::Float;
        } else if ta == Ty::Float && tb == Ty::Int {
            self.e(I::F64ConvertI64S);
            tb = Ty::Float;
        }
        if matches!(op, BinOp::Eq | BinOp::Ne) && ta == tb && boxed(&ta) && self.compares_flat(&ta)
        {
            return Ok(self.flat_compare(op, &ta));
        }
        // Lists, and structs holding one, are equal as values: both boxed and compared.
        if matches!(op, BinOp::Eq | BinOp::Ne) && (boxed(&ta) || boxed(&tb)) {
            return self.equal_as_values(op, &ta, &tb, pos);
        }
        if ta != tb {
            return err(
                pos,
                format!("cannot combine {} and {}", show(&ta), show(&tb)),
            );
        }
        if matches!(ta, Ty::Str | Ty::Bytes) && matches!(op, BinOp::Eq | BinOp::Ne) {
            return Ok(self.str_compare_owned(op, &ta));
        }
        let (i, out) = self.operator(op, &ta).ok_or(Error {
            pos,
            msg: format!("`{}` is not defined on {}", op_text(op), show(&ta)),
        })?;
        if ta == Ty::Int && matches!(op, BinOp::Div | BinOp::Rem) {
            self.trap_site(pos, crate::trap_lint::Site::IntegerDivision);
        }
        self.e(i);
        Ok(out)
    }

    // The two values on the stack, `a` under `b`, boxed and compared.
    fn equal_as_values(&mut self, op: BinOp, ta: &Ty, tb: &Ty, pos: Pos) -> R<Ty> {
        let b = self.temp(tb);
        self.set_raw(&b);
        self.coerce(ta, &Ty::Any, pos)?;
        self.take_out(&b);
        self.coerce(tb, &Ty::Any, pos)?;
        self.call_prelude("any::#equals");
        if op == BinOp::Ne {
            self.e(I::I32Eqz);
        }
        Ok(Ty::Bool)
    }

    pub(crate) fn operator(&self, op: BinOp, t: &Ty) -> Option<(I<'static>, Ty)> {
        use BinOp::{
            Add, BitAnd, BitOr, BitXor, Div, Eq, Ge, Gt, Le, Lt, Mul, Ne, Rem, Shl, Shr, Sub,
        };
        Some(match (t, op) {
            (Ty::Str, Add) => (I::Call(self.g.h.concat), Ty::Str),
            (Ty::Bytes, Add) => (I::Call(self.g.h.concat), Ty::Bytes),
            (Ty::Int, Add) => (I::I64Add, Ty::Int),
            (Ty::Int, Sub) => (I::I64Sub, Ty::Int),
            (Ty::Int, Mul) => (I::I64Mul, Ty::Int),
            (Ty::Int, Div) => (I::I64DivS, Ty::Int),
            (Ty::Int, Rem) => (I::I64RemS, Ty::Int),
            (Ty::Int, BitAnd) => (I::I64And, Ty::Int),
            (Ty::Int, BitOr) => (I::I64Or, Ty::Int),
            (Ty::Int, BitXor) => (I::I64Xor, Ty::Int),
            // wasm takes the count's low six bits, so every engine agrees past 63.
            (Ty::Int, Shl) => (I::I64Shl, Ty::Int),
            (Ty::Int, Shr) => (I::I64ShrS, Ty::Int),
            (Ty::Int | Ty::Node, Eq) => (I::I64Eq, Ty::Bool),
            (Ty::Int | Ty::Node, Ne) => (I::I64Ne, Ty::Bool),
            (Ty::Int, Lt) => (I::I64LtS, Ty::Bool),
            (Ty::Int, Le) => (I::I64LeS, Ty::Bool),
            (Ty::Int, Gt) => (I::I64GtS, Ty::Bool),
            (Ty::Int, Ge) => (I::I64GeS, Ty::Bool),
            (Ty::Float, Add) => (I::F64Add, Ty::Float),
            (Ty::Float, Sub) => (I::F64Sub, Ty::Float),
            (Ty::Float, Mul) => (I::F64Mul, Ty::Float),
            (Ty::Float, Div) => (I::F64Div, Ty::Float),
            (Ty::Float, Eq) => (I::F64Eq, Ty::Bool),
            (Ty::Float, Ne) => (I::F64Ne, Ty::Bool),
            (Ty::Float, Lt) => (I::F64Lt, Ty::Bool),
            (Ty::Float, Le) => (I::F64Le, Ty::Bool),
            (Ty::Float, Gt) => (I::F64Gt, Ty::Bool),
            (Ty::Float, Ge) => (I::F64Ge, Ty::Bool),
            (Ty::Bool, Eq) => (I::I32Eq, Ty::Bool),
            (Ty::Bool, Ne) => (I::I32Ne, Ty::Bool),
            _ => return None,
        })
    }

    pub(crate) fn args(&mut self, want: &[Ty], args: &[Expr], pos: Pos, what: &str) -> R<()> {
        if want.len() != args.len() {
            return err(
                pos,
                format!(
                    "`{what}` takes {} argument(s), {} given",
                    want.len(),
                    args.len()
                ),
            );
        }
        for (w, a) in want.iter().zip(args) {
            self.expr_as(a, w)?;
        }
        Ok(())
    }

    // From `least` arguments to `most`. A last `nil` the call may leave out is
    // a lint: `set_script(nil)`, the only argument, says what it does, and no
    // argument at all would not.
    pub(crate) fn arg_count(
        &mut self,
        least: usize,
        most: usize,
        given: usize,
        last_arg: Option<&Expr>,
        pos: Pos,
        what: &str,
    ) -> R<()> {
        if given < least || given > most {
            let takes = if least == most {
                most.to_string()
            } else {
                format!("{least} to {most}")
            };
            return err(
                pos,
                format!("`{what}` takes {takes} argument(s), {given} given"),
            );
        }
        if !self.prelude
            && given > least.max(1)
            && let Some(nil) = last_arg.filter(|a| matches!(a.kind, ExprKind::Nil))
        {
            self.g.lints.borrow_mut().push(Error {
                pos: nil.pos,
                msg: format!("leave this `nil` out: `{what}` reads a missing argument as nil"),
            });
        }
        Ok(())
    }

    // A host call borrows every argument: each is released once it returns.
    // Trailing `T?` and `any` parameters may be left out, and are nil.
    pub(crate) fn host_args(
        &mut self,
        want: &[Ty],
        args: &[&Expr],
        pos: Pos,
        what: &str,
    ) -> R<Vec<LVal>> {
        self.lent_args(want, args, pos, what, Taker::Engine)
    }

    /// A prelude function's or a map method's arguments, which it borrows only
    /// the strings, lists and `any`s of.
    pub(crate) fn prelude_args(
        &mut self,
        want: &[Ty],
        args: &[&Expr],
        pos: Pos,
        what: &str,
    ) -> R<Vec<LVal>> {
        self.lent_args(want, args, pos, what, Taker::Prelude)
    }

    fn lent_args(
        &mut self,
        want: &[Ty],
        args: &[&Expr],
        pos: Pos,
        what: &str,
        taker: Taker,
    ) -> R<Vec<LVal>> {
        self.arg_count(
            crate::least(want),
            want.len(),
            args.len(),
            args.last().copied(),
            pos,
            what,
        )?;
        let held = self.lent(want, args, taker)?;
        for w in &want[args.len()..] {
            self.nil_as(w, pos)?;
        }
        Ok(held)
    }
}

// A block that is only `nil`.
fn is_nil(b: &Block) -> bool {
    b.stmts.is_empty() && matches!(b.tail.as_deref().map(|e| &e.kind), Some(ExprKind::Nil))
}

/// A block that ends in `return`, `break` or `continue`.
fn leaves(b: &Block) -> bool {
    b.tail.is_none()
        && matches!(
            b.stmts.last().map(|s| &s.kind),
            Some(StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue)
        )
}

// A block that is only `nil` or `[]`: its type comes from where it goes.
fn is_open(b: &Block) -> bool {
    is_nil(b)
        || (b.stmts.is_empty()
            && matches!(b.tail.as_deref().map(|e| &e.kind), Some(ExprKind::ArrayLit(items)) if items.is_empty()))
        || is_map_lit(b)
}

// A branch that is a map literal, which the other branch types.
fn is_map_lit(b: &Block) -> bool {
    b.stmts.is_empty()
        && matches!(
            b.tail.as_deref().map(|e| &e.kind),
            Some(ExprKind::MapLit(_))
        )
}
