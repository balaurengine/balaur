// What a program must hold before any code is made: every type it names
// exists, no struct holds itself, and each field default is a literal.

use super::func::{FnGen, R, err, show};
use crate::FieldDefaults;
use crate::Literal;
use crate::ast::{Expr, ExprKind, Pos, Program, Ty};
use crate::vocabulary::words::builtins;
use crate::{Compiled, Error, HostApi, Options};
use std::collections::HashMap;

pub(super) fn consts(prog: &Program, host: &HostApi) -> R<HashMap<String, Expr>> {
    let mut out = HashMap::new();
    for (n, v) in &host.constants {
        let kind = match v {
            Literal::Int(x) => ExprKind::Int(*x),
            Literal::Float(x) => ExprKind::Float(*x),
            Literal::Bool(b) => ExprKind::Bool(*b),
            Literal::Str(t) => ExprKind::Str(t.clone()),
            Literal::Vec2(values) => ExprKind::Call(
                builtins::VEC2.into(),
                values
                    .iter()
                    .map(|value| Expr {
                        kind: ExprKind::Float(*value),
                        pos: Pos::default(),
                    })
                    .collect(),
            ),
        };
        let pos = Pos::default();
        out.insert(n.clone(), Expr { kind, pos });
    }
    for (n, e) in &prog.consts {
        let literal = matches!(
            e.kind,
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Str(_)
        ) || matches!(&e.kind, ExprKind::Unary(_, inner) if matches!(inner.kind, ExprKind::Int(_) | ExprKind::Float(_)));
        if !literal {
            return err(e.pos, format!("const `{n}` must be a literal"));
        }
        if !n.contains("::") {
            out.insert(format!("{}::{n}", crate::modules::ROOT), e.clone());
        }
        out.insert(n.clone(), e.clone());
    }
    Ok(out)
}

pub(crate) fn unknown_type(t: &Ty, names: &[&String]) -> Option<String> {
    match t {
        Ty::Struct(s) if !names.contains(&s) => Some(s.clone()),
        Ty::Array(e) | Ty::Optional(e) => unknown_type(e, names),
        Ty::Fn(params, ret, _) => params
            .iter()
            .chain(std::iter::once(&**ret))
            .find_map(|p| unknown_type(p, names)),
        _ => None,
    }
}

pub(super) fn check_callable_binding(name: &str, ty: &Ty, pos: Pos) -> R<()> {
    if matches!(ty, Ty::Fn(..)) && builtins::constructor(name).is_some() {
        return err(pos, format!("`{name}` names a built-in function"));
    }
    Ok(())
}

// Every type a signature names is a struct the program has; a `let`'s is
// checked where it is compiled.
pub(crate) fn check_types(prog: &Program) -> R<()> {
    let names: Vec<&String> = prog.structs.iter().map(|(n, _)| n).collect();
    let unknown = |t: &Ty, pos| match unknown_type(t, &names) {
        Some(u) => err(pos, format!("unknown type `{u}`")),
        None => Ok(()),
    };
    for x in &prog.externs {
        for p in &x.params {
            unknown(&p.ty, p.pos)?;
            if p.by_ref {
                return err(p.pos, "the engine takes no `&mut` parameter");
            }
        }
        unknown(&x.ret, x.pos)?;
    }
    for f in &prog.fns {
        if let Some(owner) = &f.owner
            && !names.contains(&owner)
        {
            return err(
                f.pos,
                format!("`impl {owner}` names no class: declare `class {owner}`"),
            );
        }
        if let Some(owner) = &f.owner
            && !prog.classes.contains(owner)
        {
            return err(
                f.pos,
                format!(
                    "`impl {owner}`: a struct has no methods; make it a `class`, or write a function that takes it"
                ),
            );
        }
        for p in &f.params {
            unknown(&p.ty, p.pos)?;
            check_callable_binding(&p.name, &p.ty, p.pos)?;
            if p.by_ref && f.is_async {
                return err(
                    p.pos,
                    "an `async fn` takes no `&mut` parameter: its caller runs on while it waits",
                );
            }
        }
        unknown(&f.ret, f.pos)?;
    }
    Ok(())
}

// Whether a `t` holds a `target` inline: through value structs, and through
// `T?` too unless `optional_breaks`. A class field is a pointer, as is an array.
fn holds(
    t: &Ty,
    target: &str,
    prog: &Program,
    optional_breaks: bool,
    seen: &mut Vec<String>,
) -> bool {
    match t {
        Ty::Optional(inner) if !optional_breaks => {
            holds(inner, target, prog, optional_breaks, seen)
        }
        Ty::Struct(s) if s == target => true,
        Ty::Struct(s) if prog.classes.contains(s) || seen.contains(s) => false,
        Ty::Struct(s) => {
            seen.push(s.clone());
            prog.structs
                .iter()
                .find(|(n, _)| n == s)
                .is_some_and(|(_, fs)| {
                    fs.iter()
                        .any(|p| holds(&p.ty, target, prog, optional_breaks, seen))
                })
        }
        _ => false,
    }
}

// What in `t` a scene cannot write, through lists, `T?`, a map's entries, an
// enum's payloads and a record's `pub` fields. Another class is a node a
// scene names by its path, so nothing of it is written here.
fn unwritable(t: &Ty, prog: &Program, seen: &mut Vec<String>) -> Option<&'static str> {
    match t {
        Ty::Any => Some("an `any`"),
        Ty::Fn(..) => Some("a `fn`"),
        Ty::Array(inner) | Ty::Optional(inner) | Ty::Map(_, inner) => unwritable(inner, prog, seen),
        Ty::Struct(s) if seen.contains(s) => None,
        Ty::Struct(s) => {
            let fields = &prog.structs.iter().find(|(n, _)| n == s)?.1;
            // A typed map and an enum are held as classes too: every slot of
            // them is written, where another class is a node named by path.
            let whole =
                crate::maps::is_map(s) || fields.iter().any(|f| f.name == crate::enums::TAG);
            if !whole && prog.classes.contains(s) {
                return None;
            }
            seen.push(s.clone());
            fields
                .iter()
                .filter(|f| whole || f.public)
                .find_map(|f| unwritable(&f.ty, prog, seen))
        }
        _ => None,
    }
}

pub(crate) fn check_structs(prog: &Program) -> R<()> {
    let names: Vec<&String> = prog.structs.iter().map(|(n, _)| n).collect();
    let at = crate::ast::Pos { line: 1, col: 1 };
    for (n, fields) in &prog.structs {
        let class = prog.classes.contains(n);
        for f in fields {
            // A class's `pub` fields are what a scene writes; a struct that
            // is only ever a value, a hook's reply, keeps any `pub` field.
            if class
                && f.public
                && let Some(what) = unwritable(&f.ty, prog, &mut vec![])
            {
                // A linked class's field is at a line of its own file.
                let file = prog
                    .class_origin
                    .iter()
                    .find(|(c, _)| c == n)
                    .map_or(String::new(), |(_, key)| format!("in {key}: "));
                return err(
                    f.pos,
                    format!(
                        "{file}`{}` is `pub`, so a scene may set it, but a scene cannot write {what}; make it `internal`",
                        f.name
                    ),
                );
            }
            if let Some(u) = unknown_type(&f.ty, &names) {
                return err(
                    at,
                    format!("struct {n}: unknown type `{u}` for field `{}`", f.name),
                );
            }
            if holds(&f.ty, n, prog, class, &mut vec![]) {
                let fix = if class {
                    format!("make it `{n}?`")
                } else {
                    "put it in an array, or make it a class".to_string()
                };
                return err(
                    at,
                    format!("struct {n} contains itself through `{}`; {fix}", f.name),
                );
            }
        }
    }
    Ok(())
}

// Field defaults are literals, checked against the field's type.
pub(crate) fn defaults(prog: &Program) -> R<Vec<(String, FieldDefaults)>> {
    let mut out = vec![];
    for (name, fields) in &prog.structs {
        let mut declared = vec![];
        for f in fields {
            let Some(e) = &f.default else { continue };
            let lit = match (&e.kind, &f.ty) {
                (ExprKind::Int(v), Ty::Int) => Literal::Int(*v),
                (ExprKind::Int(v), Ty::Float) => Literal::Float(*v as f64),
                (ExprKind::Float(v), Ty::Float) => Literal::Float(*v),
                (ExprKind::Bool(v), Ty::Bool) => Literal::Bool(*v),
                (ExprKind::Str(v), Ty::Str) => Literal::Str(v.clone()),
                (ExprKind::Unary(crate::ast::UnOp::Neg, inner), Ty::Int | Ty::Float) => {
                    match (&inner.kind, &f.ty) {
                        (ExprKind::Int(v), Ty::Int) => Literal::Int(-v),
                        (ExprKind::Int(v), Ty::Float) => Literal::Float(-(*v as f64)),
                        (ExprKind::Float(v), Ty::Float) => Literal::Float(-v),
                        _ => {
                            return err(
                                e.pos,
                                format!(
                                    "the default of `{}` must be a {} literal",
                                    f.name,
                                    show(&f.ty)
                                ),
                            );
                        }
                    }
                }
                _ => {
                    return err(
                        e.pos,
                        format!(
                            "the default of `{}` must be a {} literal",
                            f.name,
                            show(&f.ty)
                        ),
                    );
                }
            };
            declared.push((f.name.clone(), f.public, lit));
        }
        if !declared.is_empty() {
            out.push((name.clone(), declared));
        }
    }
    Ok(out)
}

pub(crate) fn lints(prog: &Program, options: &Options) -> Vec<Error> {
    let Ok(g) = super::layout(prog, options) else {
        return vec![];
    };
    let mut found = vec![];
    if super::emit_fns(&g, prog, options.debug, Some(&mut found)).is_err() || !found.is_empty() {
        return vec![];
    }
    let mut lints = g.lints.take();
    lints.sort_by_key(|e| (e.pos.line, e.pos.col));
    lints.dedup_by_key(|e| e.pos);
    lints
}

pub(crate) fn script_lints(
    prog: &Program,
    options: &Options,
    src: &str,
    rules: &[String],
) -> Vec<crate::ScriptLint> {
    let Ok(mut g) = super::layout(prog, options) else {
        return vec![];
    };
    g.trap_sites = Some(std::cell::RefCell::default());
    let mut errors = vec![];
    if super::emit_fns(&g, prog, false, Some(&mut errors)).is_err() || !errors.is_empty() {
        return vec![];
    }
    let sites = g.trap_sites.take().unwrap_or_default().into_inner();
    let effects = crate::trap_lint::effects::summaries(prog, &g.host_calls);
    let needs = crate::trap_lint::effects::needs(prog, &g.host_calls, &sites.callees);
    crate::trap_lint::check(
        src,
        rules,
        &sites,
        &crate::script_class(&options.path),
        &effects,
        &needs,
        options.scenes.as_deref(),
    )
}

/// Every function's error, as [`errors`] finds them, or the module
/// with the lints [`lints`] would find: one pass for the three.
pub(crate) fn checked(
    prog: &Program,
    options: &Options,
) -> Result<(Compiled, Vec<Error>), Vec<Error>> {
    let g = super::layout(prog, options).map_err(|e| vec![e])?;
    let defaults = defaults(prog).map_err(|e| vec![e])?;
    let imported = super::imports(&g, prog, options);
    let mut found = vec![];
    let out = match super::emit_fns(&g, prog, options.debug, Some(&mut found)) {
        Ok(_) if !found.is_empty() => return Err(found),
        Ok(out) => out,
        Err(e) => {
            found.push(e);
            return Err(found);
        }
    };
    let mut lints = g.lints.take();
    lints.sort_by_key(|e| (e.pos.line, e.pos.col));
    lints.dedup_by_key(|e| e.pos);
    let compiled =
        super::assemble(&g, prog, options, defaults, imported, out).map_err(|e| vec![e])?;
    Ok((compiled, lints))
}

pub(crate) fn errors(prog: &Program, options: &Options) -> Vec<Error> {
    let g = match super::layout(prog, options) {
        Ok(g) => g,
        Err(e) => return vec![e],
    };
    if let Err(e) = defaults(prog) {
        return vec![e];
    }
    let mut found = vec![];
    if let Err(e) = super::emit_fns(&g, prog, options.debug, Some(&mut found)) {
        found.push(e);
    }
    found
}

impl FnGen<'_> {
    pub(crate) fn recording(
        &self,
        pos: Pos,
    ) -> Option<std::cell::RefMut<'_, crate::trap_lint::Sites>> {
        let sites = self.g.trap_sites.as_ref()?;
        (!self.prelude && self.module.is_empty() && pos.line > 0).then(|| sites.borrow_mut())
    }

    pub(crate) fn trap_site(&self, pos: Pos, site: crate::trap_lint::Site) {
        if let Some(mut sites) = self.recording(pos) {
            sites.checks.insert((pos, site));
        }
    }

    pub(crate) fn trap_constant(&self, pos: Pos, value: &Expr) {
        if let Some(mut sites) = self.recording(pos) {
            sites.constants.insert(pos, value.clone());
        }
    }

    /// `got` went where `want` goes: a plain value in a `T?` is never nil.
    pub(crate) fn trap_never_nil(&self, got: &Ty, want: &Ty, pos: Pos) {
        if matches!(want, Ty::Optional(_))
            && !matches!(got, Ty::Optional(_) | Ty::Any | Ty::Node | Ty::Void)
        {
            self.trap_site(pos, crate::trap_lint::Site::NeverNil);
        }
    }
}
