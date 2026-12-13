//! What a script function can do to its caller's facts, from the linked
//! program: write script lists, maps or objects, or free a node.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ast::{Block, Expr, ExprKind, FnDecl, Part, Program, StmtKind, Ty};
use crate::vocabulary::words::{builtins, hooks, host_calls, methods};
use crate::{HostEffect, HostSignature, Pos};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct Effects {
    /// A list, map or object the caller can reach may change.
    pub writes: bool,
    /// A node may be freed, or the call does what the checker cannot see.
    pub frees: bool,
}

impl Effects {
    const ALL: Self = Self {
        writes: true,
        frees: true,
    };
    const WRITES: Self = Self {
        writes: true,
        frees: false,
    };

    /// A host call reaches no script list, map or object: it only frees, or runs a script.
    fn of_host(effect: HostEffect) -> Self {
        match effect {
            HostEffect::Reads | HostEffect::External | HostEffect::Draws | HostEffect::Changes => {
                Self::default()
            }
            HostEffect::Frees => Self {
                writes: false,
                frees: true,
            },
            HostEffect::Calls => Self::ALL,
        }
    }

    fn join(&mut self, other: Self) {
        self.writes |= other.writes;
        self.frees |= other.frees;
    }
}

/// The prelude's methods that only read their receiver.
const READ_METHODS: &[&str] = &[
    methods::AS_BOOL,
    methods::AS_FLOAT,
    methods::AS_INT,
    methods::AS_NODE,
    methods::AS_STR,
    methods::BYTES,
    methods::CHAR_AT,
    methods::CHARS,
    methods::CONTAINS,
    methods::DEEP_COPY,
    methods::ENDS_WITH,
    methods::FIND,
    methods::GET,
    methods::HAS,
    methods::KEYS,
    methods::KIND,
    methods::LEN,
    methods::OR,
    methods::PARSE_FLOAT,
    methods::PARSE_INT,
    methods::REPLACE,
    methods::SLICE,
    methods::SORTED,
    methods::SPLIT,
    methods::SPLIT_ONCE,
    methods::SPLIT_WORDS,
    methods::STARTS_WITH,
    methods::TEXT,
    methods::TO_LOWER,
    methods::TO_UPPER,
    methods::TRIM,
    methods::UNWRAP,
    methods::VALUES,
    methods::VALUES_IN_ORDER,
    methods::WITHOUT_MARKS,
];

const WRITE_METHODS: &[&str] = &[
    methods::INSERT,
    methods::POP,
    methods::PUSH,
    methods::REMOVE,
    methods::SET,
];

/// Each function's effects, by the key a call resolves to.
pub(crate) fn summaries(program: &Program, host: &[HostSignature]) -> FxHashMap<String, Effects> {
    let host: FxHashMap<&str, HostEffect> = host
        .iter()
        .map(|function| (function.key.as_str(), function.effect))
        .collect();
    let functions: Vec<&FnDecl> = program
        .fns
        .iter()
        .chain(program.lazy.iter().map(|f| &**f))
        .collect();
    let mut by_name: FxHashMap<&str, Vec<String>> = FxHashMap::default();
    for function in &functions {
        if function.owner.is_some() {
            by_name
                .entry(function.name.as_str())
                .or_default()
                .push(function.key());
        }
    }
    let plain: FxHashSet<&str> = functions
        .iter()
        .filter(|function| function.owner.is_none() && !function.is_async)
        .map(|function| function.name.as_str())
        .collect();
    let mut direct = FxHashMap::default();
    let mut edges: FxHashMap<String, Vec<String>> = FxHashMap::default();
    for function in &functions {
        let key = function.key();
        let mut walk = Walk {
            owner: function.owner.as_deref(),
            by_name: &by_name,
            plain: &plain,
            host: &host,
            effects: Effects::default(),
            calls: vec![],
            locals: function
                .params
                .iter()
                .map(|param| param.name.as_str())
                .collect(),
        };
        if function.params.iter().any(|param| param.by_ref) {
            walk.effects = Effects::ALL;
        }
        walk.block(&function.body);
        edges.insert(key.clone(), walk.calls);
        direct.insert(key, walk.effects);
    }
    let mut summary = direct.clone();
    loop {
        let mut changed = false;
        for (key, callees) in &edges {
            let mut effects = summary[key];
            for callee in callees {
                effects.join(summary.get(callee).copied().unwrap_or(Effects::ALL));
            }
            if effects != summary[key] {
                summary.insert(key.clone(), effects);
                changed = true;
            }
        }
        if !changed {
            return summary;
        }
    }
}

struct Walk<'a> {
    owner: Option<&'a str>,
    by_name: &'a FxHashMap<&'a str, Vec<String>>,
    plain: &'a FxHashSet<&'a str>,
    host: &'a FxHashMap<&'a str, HostEffect>,
    effects: Effects,
    calls: Vec<String>,
    locals: Vec<&'a str>,
}

impl<'a> Walk<'a> {
    fn block(&mut self, block: &'a Block) {
        for stmt in &block.stmts {
            match &stmt.kind {
                StmtKind::Let { name, init, .. } => {
                    self.expr(init);
                    self.locals.push(name);
                }
                StmtKind::Assign { target, value, .. } => {
                    self.expr(value);
                    if let ExprKind::Var(name) = &target.kind
                        && self.locals.contains(&name.as_str())
                    {
                        continue;
                    }
                    self.effects.join(Effects::WRITES);
                    self.place(target);
                }
                StmtKind::Expr(value) => self.expr(value),
                StmtKind::Return(value) => {
                    if let Some(value) = value {
                        self.expr(value);
                    }
                }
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
                    ..
                } => {
                    self.expr(from);
                    self.expr(to);
                    self.locals.push(var);
                    self.block(body);
                }
                StmtKind::ForEach { var, items, body } => {
                    self.expr(items);
                    self.locals.push(var);
                    self.block(body);
                }
                StmtKind::Break | StmtKind::Continue => {}
            }
        }
        if let Some(tail) = &block.tail {
            self.expr(tail);
        }
    }

    /// The parts of an assigned place that are evaluated, not written.
    fn place(&mut self, target: &'a Expr) {
        match &target.kind {
            ExprKind::Field(base, _) => self.place(base),
            ExprKind::Index(base, key) => {
                self.place(base);
                self.expr(key);
            }
            _ => {}
        }
    }

    fn expr(&mut self, expr: &'a Expr) {
        match &expr.kind {
            ExprKind::Call(name, args) => {
                self.exprs(args);
                self.call(name);
            }
            ExprKind::Method(base, name, args) => {
                self.expr(base);
                self.exprs(args);
                self.method(base, name);
            }
            ExprKind::Await(_) | ExprKind::Resumed(..) => self.effects.join(Effects::ALL),
            ExprKind::If(cond, yes, no) => {
                self.expr(cond);
                self.block(yes);
                if let Some(no) = no {
                    self.block(no);
                }
            }
            ExprKind::Block(block) => self.block(block),
            ExprKind::Match(subject, arms) => {
                self.expr(subject);
                for arm in arms {
                    self.expr(&arm.body);
                }
            }
            ExprKind::Bin(_, left, right)
            | ExprKind::Index(left, right)
            | ExprKind::ArrayRepeat(left, right) => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::Unary(_, value) | ExprKind::Cast(value, _) | ExprKind::Field(value, _) => {
                self.expr(value);
            }
            ExprKind::ArrayLit(values) => self.exprs(values),
            ExprKind::StructLit(_, fields) => {
                for (_, value) in fields {
                    self.expr(value);
                }
            }
            ExprKind::MapLit(rows) => {
                for (key, value) in rows {
                    self.expr(key);
                    self.expr(value);
                }
            }
            ExprKind::Interp(parts) => {
                for part in parts {
                    if let Part::Value(value) = part {
                        self.expr(value);
                    }
                }
            }
            _ => {}
        }
    }

    fn exprs(&mut self, values: &'a [Expr]) {
        for value in values {
            self.expr(value);
        }
    }

    fn call(&mut self, name: &str) {
        if self.plain.contains(name) {
            self.calls.push(name.to_owned());
        } else if builtins::constructor(name).is_none() {
            let effect = self.host.get(name).copied().unwrap_or_default();
            self.effects.join(Effects::of_host(effect));
        }
    }

    /// A method is the receiver's: a script class's by that name, a node's,
    /// a component's or the prelude's. A name none of them has is unknown.
    fn method(&mut self, base: &'a Expr, name: &str) {
        if matches!(base.kind, ExprKind::SelfRef)
            && let Some(owner) = self.owner
        {
            self.calls.push(format!("{owner}.{name}"));
            return;
        }
        let on_component = match &base.kind {
            ExprKind::Field(_, component) => {
                self.host.get(format!("node.{component}.{name}").as_str())
            }
            _ => None,
        };
        let host = on_component.or_else(|| self.host.get(format!("node.{name}").as_str()));
        let script = self.by_name.get(name);
        if let Some(effect) = host {
            self.effects.join(Effects::of_host(*effect));
        } else if WRITE_METHODS.contains(&name) {
            self.effects.join(Effects::WRITES);
        } else if !READ_METHODS.contains(&name) && script.is_none() {
            self.effects.join(Effects::ALL);
            return;
        }
        if let Some(candidates) = script {
            self.calls.extend(candidates.iter().cloned());
        }
    }
}

/// What a function needs of a `Node` parameter it uses before checking it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Need {
    /// A node read comes first: anything but nil.
    Set,
    /// A write, a component or an unknown method comes first: a live node.
    Live,
}

/// Each function's `Node` parameters that its body uses before checking them,
/// by parameter index. Its callers are held to them instead of the function.
/// Passing the parameter on first hands down the callee's need, so the needs
/// are found again until no function's changes.
pub(crate) fn needs(
    program: &Program,
    host: &[HostSignature],
    callees: &FxHashMap<Pos, String>,
) -> FxHashMap<String, Vec<(usize, Need)>> {
    let host: FxHashMap<&str, bool> = host
        .iter()
        .map(|function| (function.key.as_str(), function.live_receiver))
        .collect();
    let mut known = FxHashMap::default();
    for _ in 0..NEED_PASSES {
        let mut out = FxHashMap::default();
        for function in program.fns.iter().chain(program.lazy.iter().map(|f| &**f)) {
            let needs: Vec<(usize, Need)> = function
                .params
                .iter()
                .enumerate()
                .filter(|(_, param)| param.ty == Ty::Node && !param.by_ref)
                .filter_map(|(at, param)| {
                    let first = FirstUse {
                        name: &param.name,
                        host: &host,
                        callees,
                        known: &known,
                    };
                    match first.block(&function.body)? {
                        Use::Needs(need) => Some((at, need)),
                        Use::Other => None,
                    }
                })
                .collect();
            if !needs.is_empty() {
                out.insert(function.key(), needs);
            }
        }
        if out == known {
            break;
        }
        known = out;
    }
    known
}

/// A chain of functions each passing a node on is rarely deeper than this.
const NEED_PASSES: usize = 16;

/// The first place a parameter is evaluated, where it is: a node operation
/// on it, or anything else.
#[derive(Clone, Copy)]
enum Use {
    Needs(Need),
    Other,
}

/// Finds a parameter's first use; `None` where the code does not mention it.
struct FirstUse<'a> {
    name: &'a str,
    /// Each host function, and whether its receiver must be live.
    host: &'a FxHashMap<&'a str, bool>,
    /// The script function each call resolved to.
    callees: &'a FxHashMap<Pos, String>,
    /// The needs found by the last pass.
    known: &'a FxHashMap<String, Vec<(usize, Need)>>,
}

impl FirstUse<'_> {
    fn block(&self, block: &Block) -> Option<Use> {
        for stmt in &block.stmts {
            let found = match &stmt.kind {
                StmtKind::Let { init, .. } => self.expr(init),
                StmtKind::Assign { target, value, .. } => {
                    if matches!(&target.kind, ExprKind::Var(name) if name == self.name) {
                        self.expr(value).or(Some(Use::Other))
                    } else {
                        self.expr(target).or_else(|| self.expr(value))
                    }
                }
                StmtKind::Expr(value) | StmtKind::Return(Some(value)) => self.expr(value),
                StmtKind::While { cond, body } => self.expr(cond).or_else(|| self.block(body)),
                StmtKind::Loop(body) => self.block(body),
                StmtKind::ForRange { from, to, body, .. } => self
                    .expr(from)
                    .or_else(|| self.expr(to))
                    .or_else(|| self.block(body)),
                StmtKind::ForEach { items, body, .. } => {
                    self.expr(items).or_else(|| self.block(body))
                }
                StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => None,
            };
            if found.is_some() {
                return found;
            }
        }
        block.tail.as_deref().and_then(|tail| self.expr(tail))
    }

    fn is_param(&self, expr: &Expr) -> bool {
        matches!(&expr.kind, ExprKind::Var(name) if name == self.name)
    }

    /// A branch that checks the parameter first keeps the check with the function.
    fn branches(found: impl IntoIterator<Item = Option<Use>>) -> Option<Use> {
        let mut need = None;
        for one in found.into_iter().flatten() {
            match one {
                Use::Other => return Some(Use::Other),
                Use::Needs(Need::Live) => need = Some(Need::Live),
                Use::Needs(Need::Set) => {
                    need.get_or_insert(Need::Set);
                }
            }
        }
        need.map(Use::Needs)
    }

    fn method(&self, name: &str) -> Use {
        if name == host_calls::IS_VALID {
            return Use::Other;
        }
        // A method the host does not name is unknown: the strictest need.
        match self.host.get(format!("node.{name}").as_str()) {
            Some(false) => Use::Needs(Need::Set),
            _ => Use::Needs(Need::Live),
        }
    }

    /// A call's arguments: the parameter passed on bare takes the callee's
    /// need, unless a later argument uses it first.
    fn arguments(&self, call: Pos, args: &[Expr]) -> Option<Use> {
        let needs = self
            .callees
            .get(&call)
            .and_then(|callee| self.known.get(callee));
        let mut passed = None;
        for (at, arg) in args.iter().enumerate() {
            if self.is_param(arg) && passed.is_none() {
                let need = needs.and_then(|needs| {
                    needs
                        .iter()
                        .find(|(index, _)| *index == at)
                        .map(|(_, need)| *need)
                });
                passed = Some(need.map_or(Use::Other, Use::Needs));
                continue;
            }
            if let Some(found) = self.expr(arg) {
                return Some(found);
            }
        }
        passed
    }

    fn exprs<'e>(&self, values: impl IntoIterator<Item = &'e Expr>) -> Option<Use> {
        values.into_iter().find_map(|value| self.expr(value))
    }

    fn expr(&self, expr: &Expr) -> Option<Use> {
        match &expr.kind {
            ExprKind::Var(name) if name == self.name => Some(Use::Other),
            ExprKind::Method(base, name, args) => {
                if self.is_param(base) {
                    return Some(self.method(name));
                }
                if let ExprKind::Field(node, _) = &base.kind
                    && self.is_param(node)
                {
                    return Some(Use::Needs(Need::Live));
                }
                self.expr(base).or_else(|| self.arguments(expr.pos, args))
            }
            ExprKind::Field(base, _) => match &base.kind {
                ExprKind::Field(node, _) if self.is_param(node) => Some(Use::Needs(Need::Live)),
                _ => self.expr(base),
            },
            ExprKind::If(cond, yes, no) => self.expr(cond).or_else(|| {
                Self::branches([self.block(yes), no.as_ref().and_then(|no| self.block(no))])
            }),
            ExprKind::Match(subject, arms) => self
                .expr(subject)
                .or_else(|| Self::branches(arms.iter().map(|arm| self.expr(&arm.body)))),
            ExprKind::Block(block) => self.block(block),
            ExprKind::Call(_, values) => self.arguments(expr.pos, values),
            ExprKind::ArrayLit(values) => self.exprs(values),
            ExprKind::Bin(_, left, right)
            | ExprKind::Index(left, right)
            | ExprKind::ArrayRepeat(left, right) => self.expr(left).or_else(|| self.expr(right)),
            ExprKind::Unary(_, value) | ExprKind::Cast(value, _) | ExprKind::Await(value) => {
                self.expr(value)
            }
            ExprKind::StructLit(_, fields) => self.exprs(fields.iter().map(|(_, value)| value)),
            ExprKind::MapLit(rows) => rows
                .iter()
                .find_map(|(key, value)| self.expr(key).or_else(|| self.expr(value))),
            ExprKind::Interp(parts) => self.exprs(parts.iter().filter_map(|part| match part {
                Part::Value(value) => Some(value),
                Part::Text(_) => None,
            })),
            _ => None,
        }
    }
}

/// The engine sets a script's `node` and frees the object with it, so the
/// field is live in the class's methods unless the file reassigns it.
pub(super) fn sits_on_a_node(program: &Program, class: &str) -> bool {
    program.classes.iter().any(|name| name == class)
        && program.structs.iter().any(|(name, fields)| {
            name == class
                && fields
                    .iter()
                    .any(|field| field.name == hooks::NODE_FIELD && field.ty == Ty::Node)
        })
        && !program
            .fns
            .iter()
            .any(|function| assigns_self_node(&function.body))
}

fn assigns_self_node(block: &Block) -> bool {
    block.stmts.iter().any(|stmt| match &stmt.kind {
        StmtKind::Assign { target, value, .. } => {
            matches!(&target.kind, ExprKind::Field(base, name)
                if matches!(base.kind, ExprKind::SelfRef) && name == hooks::NODE_FIELD)
                || expr_assigns_self_node(value)
        }
        StmtKind::Let { init: value, .. } | StmtKind::Expr(value) => expr_assigns_self_node(value),
        StmtKind::Return(value) => value.as_ref().is_some_and(expr_assigns_self_node),
        StmtKind::While { cond, body } => expr_assigns_self_node(cond) || assigns_self_node(body),
        StmtKind::Loop(body) => assigns_self_node(body),
        StmtKind::ForRange { from, to, body, .. } => {
            expr_assigns_self_node(from) || expr_assigns_self_node(to) || assigns_self_node(body)
        }
        StmtKind::ForEach { items, body, .. } => {
            expr_assigns_self_node(items) || assigns_self_node(body)
        }
        StmtKind::Break | StmtKind::Continue => false,
    }) || block.tail.as_deref().is_some_and(expr_assigns_self_node)
}

fn expr_assigns_self_node(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::If(cond, yes, no) => {
            expr_assigns_self_node(cond)
                || assigns_self_node(yes)
                || no.as_ref().is_some_and(assigns_self_node)
        }
        ExprKind::Block(block) => assigns_self_node(block),
        ExprKind::Match(subject, arms) => {
            expr_assigns_self_node(subject)
                || arms.iter().any(|arm| expr_assigns_self_node(&arm.body))
        }
        ExprKind::Bin(_, left, right)
        | ExprKind::Index(left, right)
        | ExprKind::ArrayRepeat(left, right) => {
            expr_assigns_self_node(left) || expr_assigns_self_node(right)
        }
        ExprKind::Unary(_, value)
        | ExprKind::Cast(value, _)
        | ExprKind::Await(value)
        | ExprKind::Field(value, _) => expr_assigns_self_node(value),
        ExprKind::Call(_, args) | ExprKind::ArrayLit(args) => {
            args.iter().any(expr_assigns_self_node)
        }
        ExprKind::Method(base, _, args) => {
            expr_assigns_self_node(base) || args.iter().any(expr_assigns_self_node)
        }
        ExprKind::StructLit(_, fields) => fields
            .iter()
            .any(|(_, value)| expr_assigns_self_node(value)),
        ExprKind::MapLit(rows) => rows
            .iter()
            .any(|(key, value)| expr_assigns_self_node(key) || expr_assigns_self_node(value)),
        ExprKind::Interp(parts) => parts
            .iter()
            .any(|part| matches!(part, Part::Value(value) if expr_assigns_self_node(value))),
        _ => false,
    }
}
