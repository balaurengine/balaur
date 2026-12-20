//! A runtime's values crossing into and out of module memory: encoding a
//! value as the raw slots a type takes, the defaults, taking a value back
//! out, and releasing what it held.

#[allow(
    clippy::wildcard_imports,
    reason = "a part of the module above, split for length"
)]
use super::*;
use engine::Raws;
use values::Part;

impl Runtime {
    // The module's own copy of `v`: strings and arrays are allocated in it.
    pub(super) fn encode(&mut self, ty: &Ty, v: &Value) -> Result<Raws, RunError> {
        Ok(match (ty, v) {
            (Ty::Str, Value::Str(s)) => smallvec::smallvec![Raw::I32(self.str_of(s)? as i32)],
            (Ty::Bytes, Value::Bytes(b)) => {
                smallvec::smallvec![Raw::I32(self.packed_of(b)? as i32)]
            }
            (Ty::Array(et), Value::Array(items)) => {
                smallvec::smallvec![Raw::I32(self.array_of(et, items.iter())? as i32)]
            }
            (Ty::Any, Value::Held(p)) => {
                // A constant's count is below one and stays so.
                let count = if *p == 0 {
                    0
                } else {
                    rd32(&Live(&*self.wasm), *p as usize) as i32
                };
                if count >= 1 {
                    self.wasm.write(*p as usize, &(count + 1).to_le_bytes());
                }
                smallvec::smallvec![Raw::I32(*p as i32)]
            }
            (_, Value::Held(_)) => {
                return fail(format!(
                    "a held `any` is handed only to an `any`, not a {}",
                    show(ty)
                ));
            }
            (Ty::Any, v) => {
                let cell = values::any_cell(v, |part| match part {
                    Part::Packed(b) => self.packed_of(b),
                    Part::List(items) => self.array_of(&Ty::Any, items.iter()),
                    Part::Keys(entries) => {
                        let mut bytes = Vec::with_capacity(entries.len() * 8);
                        for (key, _) in entries {
                            bytes.extend(Raw::I32(self.str_of(key)? as i32).bytes());
                        }
                        self.array_with(entries.len(), &bytes)
                    }
                    Part::Values(entries) => {
                        self.array_of(&Ty::Any, entries.iter().map(|(_, v)| v))
                    }
                })?;
                let Some((tag, payload)) = cell else {
                    return Ok(smallvec::smallvec![Raw::I32(0)]);
                };
                smallvec::smallvec![Raw::I32(
                    self.written(&values::cell_bytes(tag, payload))? as i32
                )]
            }
            (Ty::Struct(class), Value::Node(node)) if self.meta.is_class(class) => {
                let Some(pointer) = self.script_at(class, *node) else {
                    return fail(format!("node {node} runs no `{class}`"));
                };
                smallvec::smallvec![Raw::I32(pointer)]
            }
            (Ty::Optional(inner), Value::Node(node)) if matches!(&**inner, Ty::Struct(class) if self.meta.is_class(class)) =>
            {
                let Ty::Struct(class) = &**inner else {
                    return Ok(Raws::from_vec(values::zero(&self.meta, ty)));
                };
                match self.script_at(class, *node) {
                    Some(pointer) => smallvec::smallvec![Raw::I32(pointer), Raw::I32(1)],
                    None => Raws::from_vec(values::zero(&self.meta, ty)),
                }
            }
            (Ty::Fn(..), Value::Int(id)) => {
                smallvec::smallvec![Raw::I32(self.wasm.fn_slot(*id).cast_signed())]
            }
            (Ty::Optional(_), Value::Void) => Raws::from_vec(values::zero(&self.meta, ty)),
            (Ty::Optional(t), v) => {
                let mut raw = self.encode(t, v)?;
                raw.push(Raw::I32(1));
                raw
            }
            (Ty::Struct(s), Value::Struct(_, fields)) => {
                self.encode_struct(s, |n| fields.iter().find(|(k, _)| k == n).map(|(_, v)| v))?
            }
            _ => Raws::from_vec(
                values::encode_plain(&self.meta, ty, v).map_err(|_| RunError {
                    msg: format!("{v:?} is not a {}", show(ty)),
                    line: None,
                })?,
            ),
        })
    }

    // The script object `node` runs when it is a `class`, counted once more
    // for the parameter that takes it: what `node.script` answers.
    fn script_at(&mut self, class: &str, node: i64) -> Option<i32> {
        let file = self.meta.class_file(class)?.to_string();
        let own = class.rsplit("::").next().unwrap_or(class);
        let find = self.host.borrow().script_finder()?;
        let pointer = find(node, &file, own).filter(|pointer| *pointer != 0)?;
        let at = pointer as u32 as usize;
        let count = rd32(&Live(&*self.wasm), at);
        self.wasm.write(at, &(count + 1).to_le_bytes());
        Some(pointer)
    }

    // A struct of `s`, each field from `field` or else its declared default;
    // a class is made an object holding them.
    pub(super) fn encode_struct<'v>(
        &mut self,
        s: &str,
        field: impl Fn(&str) -> Option<&'v Value>,
    ) -> Result<Raws, RunError> {
        let meta = Arc::clone(&self.meta);
        let mut raw = Raws::new();
        for (n, t) in meta.fields(s).unwrap_or(&[]) {
            if let Some(fv) = field(n) {
                raw.extend(self.encode(t, fv)?);
                continue;
            }
            let declared = meta
                .defaults(s)
                .iter()
                .find(|(k, _, _)| k == n)
                .map(|(_, _, l)| literal(l));
            match declared {
                Some(fv) => raw.extend(self.encode(t, &fv)?),
                None => raw.extend(self.default_of(t)?),
            }
        }
        if meta.is_class(s) {
            return Ok(smallvec::smallvec![self.object_of(s, &raw)?]);
        }
        Ok(raw)
    }

    // `bytes` in a block of their own: allocated and written in one go, with
    // nothing zeroed first that is written over at once.
    fn written(&mut self, bytes: &[u8]) -> Result<u32, RunError> {
        let p = self.alloc_unzeroed(bytes.len() as u32)?;
        self.wasm.write(p as usize, bytes);
        Ok(p)
    }

    fn str_of(&mut self, s: &str) -> Result<u32, RunError> {
        self.packed_of(s.as_bytes())
    }

    // A `str` and a `bytes` are laid out alike: a count, a length, the bytes.
    fn packed_of(&mut self, b: &[u8]) -> Result<u32, RunError> {
        let p = self.alloc_unzeroed((8 + b.len()) as u32)?;
        self.wasm.write(p as usize, &values::str_header(b.len()));
        self.wasm.write(p as usize + 8, b);
        Ok(p)
    }

    // An array of `et`, its items encoded into one buffer and written once,
    // not a write a slot.
    fn array_of<'a>(
        &mut self,
        et: &Ty,
        items: impl ExactSizeIterator<Item = &'a Value>,
    ) -> Result<u32, RunError> {
        let len = items.len();
        let esz = 8 * width(&self.meta, et);
        let mut bytes = Vec::with_capacity(len * esz);
        for (i, it) in items.enumerate() {
            for raw in self.encode(et, it)? {
                bytes.extend(raw.bytes());
            }
            bytes.resize((i + 1) * esz, 0);
        }
        self.array_with(len, &bytes)
    }

    // An array of `len` items whose slots are `bytes`, and its header.
    fn array_with(&mut self, len: usize, bytes: &[u8]) -> Result<u32, RunError> {
        let data = if len == 0 { 0 } else { self.written(bytes)? };
        self.written(&values::array_header(len, data))
    }

    // A class object holding `raw`, counted once for its holder.
    pub(super) fn object_of(&mut self, s: &str, raw: &[Raw]) -> Result<Raw, RunError> {
        let p = self.alloc(values::object_size(&self.meta, s) as u32)?;
        let mut b = 1i32.to_le_bytes().to_vec();
        b.extend([0; 4]);
        b.extend(raw.iter().flat_map(|r| r.bytes()));
        self.wasm.write(p as usize, &b);
        Ok(Raw::I32(p as i32))
    }

    pub(super) fn default_of(&mut self, ty: &Ty) -> Result<Raws, RunError> {
        match ty {
            Ty::Str => self.encode(ty, &Value::Str(String::new())),
            Ty::Bytes => self.encode(ty, &Value::Bytes(vec![])),
            Ty::Array(_) => self.encode(ty, &Value::Array(vec![])),
            // A class is never null: a field of one starts as its defaults.
            Ty::Struct(s) if self.meta.is_class(s) => {
                self.encode(ty, &Value::Struct(smol_str::SmolStr::new(s), vec![]))
            }
            Ty::Struct(s) if has_heap(&self.meta, ty) => {
                let meta = Arc::clone(&self.meta);
                let mut raw = Raws::new();
                for (_, t) in meta.fields(s).unwrap_or(&[]) {
                    raw.extend(self.default_of(t)?);
                }
                Ok(raw)
            }
            _ => Ok(Raws::from_vec(zero(&self.meta, ty))),
        }
    }

    // Reads a returned value and gives its references back.
    pub(super) fn take(&mut self, ty: &Ty, raw: &[Raw]) -> Value {
        let v = decode(&self.meta, &Live(&*self.wasm), ty, raw);
        if has_heap(&self.meta, ty) {
            self.release(ty, raw);
        }
        v
    }

    pub(super) fn release(&mut self, ty: &Ty, raw: &[Raw]) {
        for part in self.release_plan(ty).iter() {
            let r = raw[part.slot];
            match &part.dec {
                // The module's `dec` frees only the last count; any other the
                // host counts down here, without a call.
                Some(name) => match r.i32() {
                    0 => {}
                    p => match rd32(&Live(&*self.wasm), p as u32 as usize) as i32 {
                        1 => {
                            let _ = self.invoke(name, &[r], 0);
                        }
                        n if n > 1 => self.wasm.write(p as u32 as usize, &(n - 1).to_le_bytes()),
                        _ => {}
                    },
                },
                // No release export for the type: nothing in the module keeps one, so
                // the host made it; strings and plain arrays have no children to release.
                None => self.release_flat(&part.ty, r.i32()),
            }
        }
    }

    // What letting go of a `ty` releases, slot by slot: worked out once per
    // type, since the host lets go of a script's copy after every call.
    pub(super) fn release_plan(&mut self, ty: &Ty) -> Rc<[host::Release]> {
        // A struct by its name; any other type by how it is spelled, which no
        // struct's name can be.
        let key: std::borrow::Cow<'_, str> = match ty {
            Ty::Struct(name) => name.as_str().into(),
            _ => show(ty).into(),
        };
        let unit = self.unit;
        if let Some(plan) = self
            .host
            .borrow()
            .releases
            .get(unit)
            .and_then(|releases| releases.get(&*key))
        {
            return Rc::clone(plan);
        }
        let plan: Rc<[host::Release]> = slots(&self.meta, ty)
            .into_iter()
            .enumerate()
            .filter_map(|(slot, (_, heap))| {
                let ty = heap?;
                let name = format!("{}{}", words::DEC, show(&ty));
                let dec = self.wasm.has_func_in(unit, &name).then_some(name);
                Some(host::Release { slot, ty, dec })
            })
            .collect();
        let mut host = self.host.borrow_mut();
        if host.releases.len() <= unit {
            host.releases.resize_with(unit + 1, Default::default);
        }
        host.releases[unit].insert(key.into_owned(), Rc::clone(&plan));
        plan
    }

    pub(super) fn release_flat(&mut self, ty: &Ty, p: i32) {
        if p == 0 {
            return;
        }
        if let Ty::Struct(s) = ty {
            let live = Live(&*self.wasm);
            if rd32(&live, p as usize) != 1 {
                // Someone else holds it too: one count less.
                let n = rd32(&live, p as usize) as i32;
                if n > 1 {
                    self.wasm.write(p as usize, &(n - 1).to_le_bytes());
                }
                return;
            }
            let meta = Arc::clone(&self.meta);
            let mut at = p as usize + values::OBJ_HEADER;
            let mut fields = vec![];
            for (_, t) in meta.fields(s).unwrap_or(&[]) {
                let raw: Vec<Raw> = slots(&meta, t)
                    .iter()
                    .enumerate()
                    .map(|(j, (sl, _))| slot_at(&live, *sl, at + 8 * j))
                    .collect();
                at += 8 * raw.len();
                fields.push((t, raw));
            }
            for (t, raw) in fields {
                self.release(t, &raw);
            }
            let _ = self.invoke(words::FREE, &[Raw::I32(p)], 0);
            return;
        }
        if let Ty::Array(et) = ty {
            let live = Live(&*self.wasm);
            let (len, data) = (rd32(&live, p as usize + 4), rd32(&live, p as usize + 12));
            let esz = 8 * width(&self.meta, et) as u32;
            let elements: Vec<Vec<Raw>> = (0..len)
                .map(|i| {
                    slots(&self.meta, et)
                        .iter()
                        .enumerate()
                        .map(|(j, (s, _))| slot_at(&live, *s, (data + i * esz) as usize + 8 * j))
                        .collect()
                })
                .collect();
            for raw in elements {
                self.release(et, &raw);
            }
            if data != 0 {
                let _ = self.invoke(words::FREE, &[Raw::I32(data as i32)], 0);
            }
        }
        let _ = self.invoke(words::FREE, &[Raw::I32(p)], 0);
    }
}
