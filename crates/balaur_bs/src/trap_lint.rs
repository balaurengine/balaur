use crate::HostEffect;
use crate::ast::{BinOp, Block, Expr, ExprKind, Part, Pos, Program, Stmt, StmtKind, Ty, UnOp};
use crate::vocabulary::words::{hooks, host_calls};
pub(crate) mod effects;
mod facts;
#[cfg(test)]
mod tests;
use effects::Need;
use facts::{State, Term};

const OPTIONAL_UNWRAP: &str = "optional-unwrap";
const MAP_UPDATE: &str = "missing-map-key";
const LIST_BOUNDS: &str = "list-bounds";
const INTEGER_DIVISION: &str = "integer-division";
const INVALID_NODE: &str = "invalid-node";
const IGNORED_RESULT: &str = "ignored-failure-result";
/// A node path spelled by a plain name or `..`, which a rearranged scene
/// breaks without a word.
pub const PLAIN_NODE_PATH: &str = "plain-node-path";
const STALE_EXPECTATION: &str = "unfulfilled-lint-expectation";
const EXPECT: &str = "// expect-lint ";
const UNIQUE_MARK: char = '%';
const UP: &str = "..";
const HERE: &str = ".";
const ROOTED: char = '/';

/// Rule IDs accepted by `[check] script_lints`.
pub const SCRIPT_LINT_RULES: &[&str] = &[
    OPTIONAL_UNWRAP,
    MAP_UPDATE,
    LIST_BOUNDS,
    INTEGER_DIVISION,
    INVALID_NODE,
    IGNORED_RESULT,
    PLAIN_NODE_PATH,
];

/// A node path's steps, `.` left out.
pub fn node_path_steps(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|step| !step.is_empty() && *step != HERE)
}

/// The first step of a node path that is not `%Name`: a plain name, or `..`.
#[must_use]
pub fn plain_step(path: &str) -> Option<&str> {
    node_path_steps(path).find(|step| !step.starts_with(UNIQUE_MARK))
}

/// What [`PLAIN_NODE_PATH`] says of `path`, whose `step` is a plain name or `..`.
#[must_use]
pub fn plain_node_path_message(path: &str, step: &str) -> String {
    if step == UP {
        format!(
            "`{path}` climbs to a parent with `..`; mark the node it wants `unique = true` in its scene and reach it as `%Name`"
        )
    } else {
        format!(
            "`{path}` reaches {step} by its plain name; mark the node `unique = true` in its scene and reach it as `%{step}`"
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptLint {
    pub pos: Pos,
    pub code: &'static str,
    /// The operation fails on every path that reaches this site.
    pub definite: bool,
    /// Wrong whatever runs: an error, not a warning.
    pub error: bool,
    pub message: std::borrow::Cow<'static, str>,
}

impl ScriptLint {
    /// What to show beside the rule ID in an editor or at a prompt.
    #[must_use]
    pub fn detail(&self) -> String {
        if self.definite {
            format!("will fail here: {}", self.message)
        } else {
            self.message.to_string()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Site {
    OptionalUnwrap,
    MapUpdate,
    MapSet,
    MapLiteral,
    LocalFieldWrite,
    ScriptMemoryWrite,
    MapHas,
    ListIndex,
    BoundedLoopIndex,
    StableLoopCounter,
    ListInsert,
    ListPop,
    ListLen,
    ListBinding,
    StringSplit,
    StringChars,
    StringLen,
    IntegerDivision,
    NodeValid,
    NodePresence,
    LiveNodeRead,
    /// A node read: it needs a handle that is not nil, and proves nothing more.
    NodeRead,
    FreeNode,
    NodeMethod,
    /// A node method with effects the checker cannot name.
    NodeCall,
    /// A host call that may free nodes but runs no script.
    HostFrees,
    /// A host call whose node is live.
    LiveResult,
    /// A host call that takes a node path.
    NodePath,
    NodeComponent,
    CheckedResult,
    Read,
    LazyFallback,
}

#[derive(Default)]
pub(crate) struct Sites {
    pub checks: rustc_hash::FxHashSet<(Pos, Site)>,
    /// The script function or method a call at this place resolves to.
    pub callees: rustc_hash::FxHashMap<Pos, String>,
    pub constants: rustc_hash::FxHashMap<Pos, Expr>,
}

/// What the checker does at a call of the host's node method `name`. Every
/// one but `is_valid` ends the call on a nil handle, and one with a `live`
/// receiver ends it on a freed handle too.
pub(crate) fn node_sites(name: &str, effect: HostEffect, live: bool) -> Vec<Site> {
    match name {
        host_calls::IS_VALID => return vec![Site::NodeValid, Site::Read],
        host_calls::HAS_COMPONENT | host_calls::HAS_TAG => {
            return vec![Site::NodePresence, Site::Read, Site::NodeRead];
        }
        host_calls::FREE => return vec![Site::FreeNode, Site::NodeRead],
        host_calls::PATCH_COMPONENT => return vec![Site::CheckedResult, Site::NodeMethod],
        _ => {}
    }
    if !live {
        return [Some(Site::NodeRead), effect_site(effect)]
            .into_iter()
            .flatten()
            .collect();
    }
    match effect {
        HostEffect::Reads | HostEffect::External => vec![Site::LiveNodeRead, Site::Read],
        HostEffect::Draws | HostEffect::Changes => vec![Site::NodeMethod],
        HostEffect::Frees => vec![Site::NodeCall, Site::HostFrees],
        HostEffect::Calls => vec![Site::NodeCall],
    }
}

/// What a host call with `effect` keeps: none means it forgets everything.
pub(crate) fn effect_site(effect: HostEffect) -> Option<Site> {
    match effect {
        HostEffect::Reads | HostEffect::External | HostEffect::Draws | HostEffect::Changes => {
            Some(Site::Read)
        }
        HostEffect::Frees => Some(Site::HostFrees),
        HostEffect::Calls => None,
    }
}

/// `class` is the script class the file declares, named after it.
pub(crate) fn check(
    src: &str,
    rules: &[String],
    sites: &Sites,
    class: &str,
    effects: &rustc_hash::FxHashMap<String, effects::Effects>,
    needs: &rustc_hash::FxHashMap<String, Vec<(usize, Need)>>,
    scenes: Option<&[crate::BoundScene]>,
) -> Vec<ScriptLint> {
    let Ok(program) = crate::parse::parse(src) else {
        return vec![];
    };
    let mut check = Check {
        sites,
        rules,
        found: vec![],
        self_node: false,
        effects,
        needs,
        scenes: scenes.filter(|scenes| !scenes.is_empty()),
        quiet: 0,
        loops: vec![],
    };
    let script = sits_on_a_node(&program, class);
    for function in &program.fns {
        check.self_node = script && function.owner.as_deref() == Some(class);
        let mut state = State::default();
        if check.self_node {
            state.pin_self_node();
            state.trust_scene();
        }
        for (at, need) in needs.get(&function.key()).into_iter().flatten() {
            let param = Term::Name(function.params[*at].name.clone());
            match need {
                Need::Set => state.assume_present(param, true),
                Need::Live => state.assume_valid(param, true),
            }
        }
        check.block(&function.body, &mut state);
    }
    let mut found = std::mem::take(&mut check.found);
    for (line, text) in (1u32..).zip(src.lines()) {
        let Some(expected) = text.trim_start().strip_prefix(EXPECT) else {
            continue;
        };
        let (rule, reason) = expected
            .split_once(char::is_whitespace)
            .unwrap_or((expected, ""));
        let pos = Pos { line, col: 1 };
        if !SCRIPT_LINT_RULES.contains(&rule) || reason.trim().is_empty() {
            found.push(ScriptLint {
                pos,
                code: STALE_EXPECTATION,
                definite: false,
                error: false,
                message: "expected a script lint rule ID followed by a reason".into(),
            });
        } else if check.enabled(rule) {
            let before = found.len();
            found.retain(|one| one.definite || one.code != rule || one.pos.line != line + 1);
            if found.len() == before {
                found.push(ScriptLint {
                    pos,
                    code: STALE_EXPECTATION,
                    definite: false,
                    error: false,
                    message: "the expected lint did not fire on the following line".into(),
                });
            }
        }
    }
    found.sort_by_key(|one| (one.pos.line, one.pos.col, one.code));
    found.dedup();
    found
}

/// The engine sets a script's `node` and frees the object with it, so the
/// field is live in the class's methods unless the file reassigns it.
fn sits_on_a_node(program: &Program, class: &str) -> bool {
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

fn local_field_root(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Var(name) => Some(name),
        ExprKind::Field(base, _) => local_field_root(base),
        _ => None,
    }
}

struct Check<'a> {
    sites: &'a Sites,
    rules: &'a [String],
    found: Vec<ScriptLint>,
    /// This function is a method of a script whose `node` stays put.
    self_node: bool,
    effects: &'a rustc_hash::FxHashMap<String, effects::Effects>,
    /// What each function needs of its node parameters, checked where it is called.
    needs: &'a rustc_hash::FxHashMap<String, Vec<(usize, Need)>>,
    /// The nodes under each scene node binding this script, when known.
    scenes: Option<&'a [crate::BoundScene]>,
    /// Inside a loop's quiet passes: findings are not kept.
    quiet: u32,
    /// Where each enclosing loop's `continue`s and `break`s leave from.
    loops: Vec<Loop>,
}

/// A loop's exits, gathered as its body is walked.
#[derive(Default)]
struct Loop {
    continues: Option<State>,
    breaks: Option<State>,
}

/// A loop whose facts have not settled by then keeps none.
const LOOP_PASSES: usize = 8;

impl Check<'_> {
    fn enabled(&self, rule: &str) -> bool {
        self.rules.iter().any(|enabled| enabled == rule)
    }

    fn site(&self, at: &Expr, site: Site) -> bool {
        self.sites.checks.contains(&(at.pos, site))
    }

    fn finding(
        &mut self,
        pos: Pos,
        code: &'static str,
        safe: Option<bool>,
        message: impl Into<std::borrow::Cow<'static, str>>,
    ) {
        if safe != Some(true) && self.quiet == 0 && self.enabled(code) {
            self.found.push(ScriptLint {
                pos,
                code,
                definite: safe == Some(false),
                error: false,
                message: message.into(),
            });
        }
    }

    /// The path from `self.node` that `node` stands at, where the code says.
    fn scene_path(&self, state: &State, node: &Expr) -> Option<String> {
        match &node.kind {
            ExprKind::Var(name) => state.scene_path(name),
            ExprKind::Method(base, name, args)
                if name == host_calls::GET_NODE && self.site(node, Site::NodeRead) =>
            {
                let [arg] = args.as_slice() else {
                    return None;
                };
                let Some(Term::Str(path)) = Term::resolved_text(arg, self.sites) else {
                    return None;
                };
                let plain = path.split('/').all(|part| {
                    !part.is_empty() && part != "." && part != ".." && !part.starts_with('%')
                });
                if !plain {
                    return None;
                }
                let base = self.scene_path(state, base)?;
                Some(if base.is_empty() {
                    path
                } else {
                    format!("{base}/{path}")
                })
            }
            _ if self.self_node
                && Term::of(node).is_some_and(|term| facts::is_self_node(&term)) =>
            {
                Some(String::new())
            }
            _ => None,
        }
    }

    /// A spelled node path that steps by a plain name or `..`, or that reads a
    /// `%Name` from `self.node` a scene binding this script does not mark unique.
    fn node_path(&mut self, state: &State, base: &Expr, path: &Expr) {
        let Some(Term::Str(text)) = Term::resolved_text(path, self.sites) else {
            return;
        };
        // A path joined by `+` is placed at its first part, not at the operator.
        let mut first = path;
        while let ExprKind::Bin(_, left, _) = &first.kind {
            first = left;
        }
        if let Some(step) = plain_step(&text) {
            let message = plain_node_path_message(&text, step);
            self.finding(first.pos, PLAIN_NODE_PATH, None, message);
            return;
        }
        if text.starts_with(ROOTED)
            || self.quiet > 0
            || !self.enabled(PLAIN_NODE_PATH)
            || self.scene_path(state, base).as_deref() != Some("")
        {
            return;
        }
        let Some(name) = node_path_steps(&text)
            .next()
            .and_then(|step| step.strip_prefix(UNIQUE_MARK))
        else {
            return;
        };
        let lacking = self.scenes.and_then(|scenes| {
            scenes.iter().find(|scene| {
                scene
                    .uniques
                    .as_ref()
                    .is_some_and(|names| !names.contains(name))
            })
        });
        if let Some(scene) = lacking {
            self.found.push(ScriptLint {
                pos: first.pos,
                code: PLAIN_NODE_PATH,
                definite: false,
                error: true,
                message: format!("`%{name}` names no unique node of {}", scene.scene).into(),
            });
        }
    }

    /// A child every binding scene puts under `self.node`, while nothing has freed nodes.
    fn scene_child(&self, state: &State, node: &Expr) -> bool {
        state.scene_trusted()
            && self.scenes.is_some_and(|scenes| {
                self.scene_path(state, node).is_some_and(|path| {
                    !path.is_empty() && scenes.iter().all(|scene| scene.paths.contains(&path))
                })
            })
    }

    /// A receiver finding's message: which scene lacks the path, where one does.
    fn receiver_message(
        &self,
        state: &State,
        node: &Expr,
        otherwise: &'static str,
    ) -> std::borrow::Cow<'static, str> {
        let missing = self.scenes.and_then(|scenes| {
            let path = self.scene_path(state, node).filter(|path| !path.is_empty())?;
            let scene = scenes.iter().find(|scene| !scene.paths.contains(&path))?;
            Some(format!(
                "{} has no `{path}` under the node binding this script: check the handle if the script adds it",
                scene.scene
            ))
        });
        missing.map_or(otherwise.into(), Into::into)
    }

    fn block(&mut self, block: &Block, state: &mut State) {
        for stmt in &block.stmts {
            if !state.reachable {
                return;
            }
            self.stmt(stmt, state);
        }
        if state.reachable
            && let Some(tail) = &block.tail
        {
            self.expr(tail, state);
        }
        for stmt in &block.stmts {
            if let StmtKind::Let { name, .. } = &stmt.kind {
                state.forget(name);
            }
        }
    }

    fn stmt(&mut self, stmt: &Stmt, state: &mut State) {
        match &stmt.kind {
            StmtKind::Let { name, init, .. } => {
                self.expr(init, state);
                let path = self.scene_path(state, init);
                let live = self.site(init, Site::LiveResult) || self.scene_child(state, init);
                state.bind(name, init, self.site(init, Site::MapLiteral), self.sites);
                if live {
                    state.assume_valid(Term::Name(name.clone()), true);
                }
                if let Some(path) = path {
                    state.at_scene_path(name, path);
                }
            }
            StmtKind::Assign { target, op, value } => {
                self.assign(stmt.pos, target, *op, value, state);
            }
            StmtKind::Expr(expr) => {
                if self.site(expr, Site::CheckedResult) {
                    self.finding(
                        expr.pos,
                        IGNORED_RESULT,
                        None,
                        "check the result of this operation for failure",
                    );
                }
                self.expr(expr, state);
            }
            StmtKind::While { cond, body } => {
                *state = self.repeat(
                    state,
                    None,
                    |check, head| {
                        let (entered, left) = check.condition(cond, head.clone());
                        (entered, Some(left))
                    },
                    body,
                );
            }
            StmtKind::ForRange {
                var,
                from,
                to,
                body,
            } => self.counted_loop(stmt.pos, var, from, to, body, state),
            StmtKind::ForEach { var, items, body } => {
                self.expr(items, state);
                state.forget(var);
                *state = self.repeat(
                    state,
                    None,
                    |_, head| {
                        let mut entered = head.clone();
                        entered.forget(var);
                        (entered, Some(head.clone()))
                    },
                    body,
                );
            }
            StmtKind::Loop(body) => {
                *state = self.repeat(state, None, |_, head| (head.clone(), None), body);
            }
            StmtKind::Return(value) => {
                if let Some(value) = value {
                    self.expr(value, state);
                }
                state.reachable = false;
            }
            StmtKind::Break | StmtKind::Continue => {
                if let Some(frame) = self.loops.last_mut() {
                    let exits = if matches!(stmt.kind, StmtKind::Break) {
                        &mut frame.breaks
                    } else {
                        &mut frame.continues
                    };
                    *exits = Some(match exits.take() {
                        Some(earlier) => earlier.join(state.clone()),
                        None => state.clone(),
                    });
                }
                state.reachable = false;
            }
        }
    }

    /// A loop: its head keeps the facts every pass through `body` keeps,
    /// found by walking it quietly until they settle, then once aloud.
    /// `enter` gives the state a pass starts in and the state that leaves the
    /// loop at its head, if any does. `marker` is a fact the body keeps or not.
    fn repeat(
        &mut self,
        state: &State,
        marker: Option<&dyn Fn(&mut State)>,
        enter: impl Fn(&mut Self, &State) -> (State, Option<State>),
        body: &Block,
    ) -> State {
        let mut head = state.clone();
        if let Some(mark) = marker {
            mark(&mut head);
        }
        self.quiet += 1;
        let mut settled = false;
        for _ in 0..LOOP_PASSES {
            let back = self.pass(&head, &enter, body).0;
            let next = head.clone().join(back);
            settled = next.same_facts(&head);
            head = next;
            if settled {
                break;
            }
        }
        self.quiet -= 1;
        if !settled {
            head.clear();
        }
        let (_, left, breaks) = self.pass(&head, &enter, body);
        match (left, breaks) {
            (Some(left), Some(breaks)) => left.join(breaks),
            (Some(left), None) => left,
            (None, Some(breaks)) => breaks,
            (None, None) => State::unreachable(),
        }
    }

    /// One pass through a loop's body from `head`: the state that comes back
    /// to the head, the state that leaves at it, and the one `break` leaves with.
    fn pass(
        &mut self,
        head: &State,
        enter: &impl Fn(&mut Self, &State) -> (State, Option<State>),
        body: &Block,
    ) -> (State, Option<State>, Option<State>) {
        let (mut entered, left) = enter(self, head);
        self.loops.push(Loop::default());
        self.block(body, &mut entered);
        let frame = self.loops.pop().unwrap_or_default();
        let back = match frame.continues {
            Some(continued) => entered.join(continued),
            None => entered,
        };
        (back, left, frame.breaks)
    }

    fn counted_loop(
        &mut self,
        pos: Pos,
        var: &str,
        from: &Expr,
        to: &Expr,
        body: &Block,
        state: &mut State,
    ) {
        self.expr(from, state);
        let (minimum, _) = state.integer_bounds(from, self.sites);
        self.expr(to, state);
        let (_, limit) = state.integer_bounds(to, self.sites);
        // The end is measured once; it bounds the counter while the body keeps that length.
        let measured = Term::relation_operand(to, self.sites)
            .filter(|length| self.site(to, Site::ListLen) && !length.names(var));
        let starts_at_from = self.sites.checks.contains(&(pos, Site::StableLoopCounter));
        state.forget(var);
        let depth = self.loops.len();
        let mark = measured
            .clone()
            .map(|length| move |head: &mut State| head.mark_loop_end(length.clone(), depth));
        *state = self.repeat(
            state,
            mark.as_ref().map(|mark| mark as &dyn Fn(&mut State)),
            |_, head| {
                let mut entered = head.clone();
                entered.forget(var);
                let kept = measured
                    .clone()
                    .filter(|length| head.loop_end_kept(length, depth));
                entered.range(var, minimum, limit, kept, starts_at_from);
                (entered, Some(head.clone()))
            },
            body,
        );
        if let Some(length) = &measured {
            state.unmark_loop_end(length, depth);
        }
    }

    fn assign(
        &mut self,
        pos: Pos,
        target: &Expr,
        op: Option<BinOp>,
        value: &Expr,
        state: &mut State,
    ) {
        if self.site(target, Site::NodeComponent)
            && let ExprKind::Field(component, _) = &target.kind
            && let ExprKind::Field(node, _) = &component.kind
        {
            self.assign_component(target, node, op, value, pos, state);
            return;
        }
        self.expr(target, state);
        if self.sites.checks.contains(&(pos, Site::MapUpdate)) {
            self.finding(
                pos,
                MAP_UPDATE,
                state.present(target),
                "map update needs an existing key",
            );
        }
        let before_value = state.writes;
        self.expr(value, state);
        if self.sites.checks.contains(&(pos, Site::IntegerDivision)) {
            self.division(pos, op, target, value, state);
        }
        if let ExprKind::Var(name) = &target.kind {
            if op.is_none() {
                let path = self.scene_path(state, value);
                let live = self.site(value, Site::LiveResult) || self.scene_child(state, value);
                state.bind(name, value, self.site(value, Site::MapLiteral), self.sites);
                if live {
                    state.assume_valid(Term::Name(name.clone()), true);
                }
                if let Some(path) = path {
                    state.at_scene_path(name, path);
                }
            } else {
                state.forget(name);
            }
        } else if self.sites.checks.contains(&(pos, Site::LocalFieldWrite))
            && let Some(place) = Term::of(target)
        {
            state.write_place(&place, false);
        } else if self.sites.checks.contains(&(pos, Site::LocalFieldWrite))
            && let Some(name) = local_field_root(target)
        {
            state.forget(name);
        } else {
            let same_key = before_value == state.writes;
            let map_set = self.sites.checks.contains(&(pos, Site::MapSet));
            let memory = self.sites.checks.contains(&(pos, Site::ScriptMemoryWrite));
            if memory
                && !map_set
                && let Some(place) = Term::of(target)
            {
                state.write_place(&place, true);
            } else if map_set || memory {
                state.write_heap(true);
            } else {
                state.clear();
            }
            if same_key && map_set {
                state.record_presence(target, true);
            }
        }
    }

    fn assign_component(
        &mut self,
        target: &Expr,
        node: &Expr,
        op: Option<BinOp>,
        value: &Expr,
        pos: Pos,
        state: &mut State,
    ) {
        self.expr(node, state);
        let captured = self.valid(state, node);
        let before = state.effects;
        if op.is_some() {
            self.expr(target, state);
        }
        self.expr(value, state);
        if !state.reachable {
            return;
        }
        if self.sites.checks.contains(&(pos, Site::IntegerDivision)) {
            self.division(pos, op, target, value, state);
        }
        // The setter still has the original handle if the right side changes a local.
        let safe = captured.filter(|valid| !valid || before == state.effects);
        if op.is_none() || safe != captured {
            self.finding(
                target.pos,
                INVALID_NODE,
                safe,
                "component write needs a valid node after evaluating the value",
            );
        }
        // A write changes the node alone: events from it arrive next frame.
        if let Some(node) = Term::of(node) {
            Self::survived(state, node, safe == Some(false));
        }
    }

    fn expr(&mut self, expr: &Expr, state: &mut State) {
        if !state.reachable {
            return;
        }
        match &expr.kind {
            ExprKind::If(cond, yes, no) => {
                let (mut yes_state, mut no_state) = self.condition(cond, state.clone());
                self.block(yes, &mut yes_state);
                if let Some(no) = no {
                    self.block(no, &mut no_state);
                }
                *state = yes_state.join(no_state);
            }
            ExprKind::Bin(BinOp::And | BinOp::Or, ..) => {
                let (yes, no) = self.condition(expr, state.clone());
                *state = yes.join(no);
            }
            ExprKind::Bin(op, left, right) => {
                self.expr(left, state);
                self.expr(right, state);
                if self.site(expr, Site::IntegerDivision) {
                    self.division(expr.pos, Some(*op), left, right, state);
                }
            }
            ExprKind::Index(base, index) => {
                self.expr(base, state);
                let before_index = state.writes;
                self.expr(index, state);
                if self.site(expr, Site::ListIndex) && !self.site(expr, Site::BoundedLoopIndex) {
                    if before_index == state.writes {
                        self.list_index(expr.pos, base, index, state);
                        state.after_list_read(base, index, self.sites);
                    } else {
                        self.finding(
                            expr.pos,
                            LIST_BOUNDS,
                            None,
                            "list access needs an index from zero up to the list length",
                        );
                    }
                }
            }
            ExprKind::Method(base, _, args) => self.method(expr, base, args, state),
            ExprKind::Field(base, _) => {
                self.expr(base, state);
                let definite = self.component(expr, base, state);
                if self.site(expr, Site::NodeComponent)
                    && let Some(node) = Self::component_node(base).and_then(Term::of)
                {
                    Self::survived(state, node, definite);
                }
            }
            ExprKind::Call(_, args) => {
                self.arguments(expr, args, state);
                if self.site(expr, Site::HostFrees) {
                    state.forget_nodes();
                } else if !self.site(expr, Site::Read) {
                    self.called(expr, state);
                }
            }
            ExprKind::Await(value) => {
                self.expr(value, state);
                state.clear();
                // A node's tasks are cancelled when it is freed, so a resumed one still has it.
                if self.self_node {
                    state.pin_self_node();
                }
            }
            ExprKind::Block(block) => self.block(block, state),
            ExprKind::Match(subject, arms) => {
                self.expr(subject, state);
                state.clear();
                for arm in arms {
                    self.expr(&arm.body, &mut state.clone());
                }
            }
            ExprKind::Unary(_, value) | ExprKind::Cast(value, _) => self.expr(value, state),
            ExprKind::ArrayRepeat(value, count) => {
                self.expr(value, state);
                self.expr(count, state);
            }
            ExprKind::ArrayLit(values) => self.expressions(values, state),
            ExprKind::StructLit(_, fields) => {
                for (_, value) in fields {
                    self.expr(value, state);
                }
            }
            ExprKind::MapLit(entries) => {
                for (key, value) in entries {
                    self.expr(key, state);
                    self.expr(value, state);
                }
            }
            ExprKind::Interp(parts) => {
                for part in parts {
                    if let Part::Value(value) = part {
                        self.expr(value, state);
                    }
                }
            }
            _ => {}
        }
    }

    /// A call's arguments, each a node the callee needs checked once evaluated.
    fn arguments(&mut self, call: &Expr, args: &[Expr], state: &mut State) {
        let Some(needs) = self
            .sites
            .callees
            .get(&call.pos)
            .and_then(|callee| self.needs.get(callee))
        else {
            return self.expressions(args, state);
        };
        let mut held = vec![];
        for (at, arg) in args.iter().enumerate() {
            self.expr(arg, state);
            if let Some((_, need)) = needs.iter().find(|(index, _)| *index == at) {
                let safe = match need {
                    Need::Set => self.non_nil(state, arg),
                    Need::Live => self.valid(state, arg),
                };
                held.push((arg, *need, safe, state.effects));
            }
        }
        for (arg, need, safe, effects) in held {
            if !state.reachable {
                return;
            }
            let safe = if need == Need::Live && effects != state.effects {
                safe.filter(|valid| !valid)
            } else {
                safe
            };
            self.finding(
                arg.pos,
                INVALID_NODE,
                safe,
                match need {
                    Need::Set => {
                        "the function called reads this node first: it needs one that is not nil"
                    }
                    Need::Live => "the function called uses this node first: it needs a valid one",
                },
            );
            if safe == Some(false) {
                state.reachable = false;
            } else if let (Need::Set, Some(term)) = (need, Term::of(arg)) {
                state.assume_present(term, true);
            }
        }
    }

    fn expressions(&mut self, args: &[Expr], state: &mut State) {
        for arg in args {
            self.expr(arg, state);
        }
    }

    fn method(&mut self, expr: &Expr, base: &Expr, args: &[Expr], state: &mut State) {
        self.expr(base, state);
        if self.site(expr, Site::NodePath)
            && let [path] = args
        {
            self.node_path(state, base, path);
        }
        if self.site(expr, Site::LazyFallback)
            && let [fallback] = args
        {
            match state.present(base) {
                Some(true) => {}
                Some(false) => self.expr(fallback, state),
                None => {
                    let mut absent = state.clone();
                    self.expr(fallback, &mut absent);
                    *state = state.clone().join(absent);
                }
            }
            return;
        }
        let insert = self.site(expr, Site::ListInsert);
        if (insert || self.site(expr, Site::ListIndex))
            && let Some((index, rest)) = args.split_first()
        {
            self.list_mutation(expr.pos, base, index, rest, state);
            return;
        }
        let live_read = self.site(expr, Site::LiveNodeRead);
        let node_call = self.site(expr, Site::NodeCall);
        let node_method = live_read || node_call || self.site(expr, Site::NodeMethod);
        let captured = node_method.then(|| (self.valid(state, base), state.writes, state.effects));
        // The handle is captured before the arguments, and nothing makes it nil afterwards.
        let held = self
            .site(expr, Site::NodeRead)
            .then(|| self.non_nil(state, base));
        let receiver = if node_method && !node_call {
            Term::of(base)
        } else if self.site(expr, Site::NodeComponent) {
            Self::component_node(base).and_then(Term::of)
        } else {
            None
        };
        let mut definite = false;
        self.arguments(expr, args, state);
        if !state.reachable {
            return;
        }
        self.unwrap_and_pop(expr, base, state);
        if let Some((valid, before_writes, before_effects)) = captured {
            let safe = if before_writes == state.writes {
                self.valid(state, base)
            } else {
                valid.filter(|valid| !valid || before_effects == state.effects)
            };
            let message = self.receiver_message(state, base, "node operation needs a valid handle");
            self.finding(expr.pos, INVALID_NODE, safe, message);
            definite = safe == Some(false);
        }
        if let Some(safe) = held {
            let message =
                self.receiver_message(state, base, "node read needs a handle that is not nil");
            self.finding(expr.pos, INVALID_NODE, safe, message);
            if safe == Some(false) {
                state.reachable = false;
                return;
            }
            if let Some(term) = Term::of(base) {
                state.assume_present(term, true);
            }
        }
        definite |= self.component(expr, base, state);
        if self.site(expr, Site::FreeNode)
            && let ExprKind::Var(name) = &base.kind
        {
            state.clear();
            state.assume_valid(Term::Name(name.clone()), false);
            return;
        }
        if self.site(expr, Site::ListPop) || self.site(expr, Site::ScriptMemoryWrite) {
            state.write_heap(false);
        } else if self.site(expr, Site::HostFrees) {
            state.forget_nodes();
        } else if ![
            Site::OptionalUnwrap,
            Site::MapHas,
            Site::ListLen,
            Site::NodeValid,
            Site::NodeMethod,
            Site::Read,
        ]
        .into_iter()
        .any(|site| self.site(expr, site))
        {
            self.called(expr, state);
        }
        if let Some(node) = receiver {
            Self::survived(state, node, definite);
        }
    }

    fn unwrap_and_pop(&mut self, expr: &Expr, base: &Expr, state: &mut State) {
        if self.site(expr, Site::OptionalUnwrap) {
            self.finding(
                expr.pos,
                OPTIONAL_UNWRAP,
                state.present(base),
                "unwrap needs a non-nil value",
            );
            if let Some(term) = Term::of(base) {
                state.assume_present(term, true);
            }
        }
        if self.site(expr, Site::ListPop) {
            self.finding(
                expr.pos,
                LIST_BOUNDS,
                state.nonempty(base, self.sites),
                "pop needs a nonempty list",
            );
        }
    }

    /// A host call that returns a live node needs no guard before its first use.
    fn valid(&self, state: &State, node: &Expr) -> Option<bool> {
        if self.site(node, Site::LiveResult) || self.scene_child(state, node) {
            return Some(true);
        }
        state.valid(node)
    }

    fn non_nil(&self, state: &State, node: &Expr) -> Option<bool> {
        if self.site(node, Site::LiveResult) || self.scene_child(state, node) {
            return Some(true);
        }
        state.non_nil(node)
    }

    /// What a call does to the facts: a script function's summary, else anything.
    fn called(&self, expr: &Expr, state: &mut State) {
        let effects = self
            .sites
            .callees
            .get(&expr.pos)
            .and_then(|callee| self.effects.get(callee));
        match effects {
            Some(effects) if !effects.frees => {
                if effects.writes {
                    state.write_heap(false);
                }
            }
            _ => state.clear(),
        }
    }

    /// A node operation ends the call on a stale handle, so one that returned
    /// proves its receiver live until a later effect can free it.
    fn survived(state: &mut State, node: Term, definite: bool) {
        if definite {
            state.reachable = false;
        } else {
            state.assume_valid(node, true);
        }
    }

    fn component_node(receiver: &Expr) -> Option<&Expr> {
        match &receiver.kind {
            ExprKind::Field(node, _) => Some(node),
            _ => None,
        }
    }

    fn list_mutation(
        &mut self,
        pos: Pos,
        base: &Expr,
        index: &Expr,
        rest: &[Expr],
        state: &mut State,
    ) {
        let insert = !rest.is_empty();
        let before_index = state.writes;
        self.expr(index, state);
        if !state.reachable {
            return;
        }
        let stable = before_index == state.writes;
        let mut safe = stable
            .then(|| state.in_bounds(base, index, insert, self.sites))
            .flatten();
        if safe != Some(false) {
            let at_start = stable && state.excludes(index, 0, self.sites) == Some(false);
            let before_value = state.writes;
            self.expressions(rest, state);
            if state.writes != before_value && !at_start {
                safe = None;
            }
        }
        self.finding(
            pos,
            LIST_BOUNDS,
            safe,
            if insert {
                "insert needs an index from zero through the list length, even after evaluating the value"
            } else {
                "list access needs an index from zero up to the list length"
            },
        );
        if safe == Some(false) {
            state.reachable = false;
        }
        state.write_heap(false);
    }

    /// Reports a component access on `receiver`'s node; true when it traps on every path.
    fn component(&mut self, expr: &Expr, receiver: &Expr, state: &State) -> bool {
        let Some(node) =
            Self::component_node(receiver).filter(|_| self.site(expr, Site::NodeComponent))
        else {
            return false;
        };
        let safe = self.valid(state, node);
        let message = self.receiver_message(state, node, "component operation needs a valid node");
        self.finding(expr.pos, INVALID_NODE, safe, message);
        safe == Some(false)
    }

    fn list_index(&mut self, pos: Pos, base: &Expr, index: &Expr, state: &State) {
        self.finding(
            pos,
            LIST_BOUNDS,
            state.in_bounds(base, index, false, self.sites),
            "list access needs an index from zero up to the list length",
        );
    }

    fn division(&mut self, pos: Pos, op: Option<BinOp>, left: &Expr, right: &Expr, state: &State) {
        let (rule, safety) = if state.excludes(right, 0, self.sites) != Some(true) {
            (
                "integer divisor must be nonzero",
                state.excludes(right, 0, self.sites),
            )
        } else if op == Some(BinOp::Div) {
            (
                "integer division also needs a dividend other than the smallest int when dividing by -1",
                facts::either(
                    state.excludes(left, i64::MIN, self.sites),
                    state.excludes(right, -1, self.sites),
                ),
            )
        } else {
            return;
        };
        self.finding(pos, INTEGER_DIVISION, safety, rule);
    }

    fn condition(&mut self, expr: &Expr, mut state: State) -> (State, State) {
        if !state.reachable {
            return (state.clone(), state);
        }
        match &expr.kind {
            ExprKind::Bin(BinOp::And, left, right) => {
                let (yes, no) = self.condition(left, state);
                let (right_yes, right_no) = self.condition(right, yes);
                (right_yes, no.join(right_no))
            }
            ExprKind::Bin(BinOp::Or, left, right) => {
                let (yes, no) = self.condition(left, state);
                let (right_yes, right_no) = self.condition(right, no);
                (yes.join(right_yes), right_no)
            }
            ExprKind::Unary(UnOp::Not, inner) => {
                let (yes, no) = self.condition(inner, state);
                (no, yes)
            }
            _ => {
                let before_test = state.writes;
                self.expr(expr, &mut state);
                if !state.reachable {
                    return (state.clone(), state);
                }
                let mut yes = state.clone();
                let receiver_unchanged = state.writes == before_test;
                self.assume(expr, &mut yes, true, receiver_unchanged);
                self.assume(expr, &mut state, false, receiver_unchanged);
                (yes, state)
            }
        }
    }

    fn assume(&self, expr: &Expr, state: &mut State, truth: bool, receiver_unchanged: bool) {
        match &expr.kind {
            ExprKind::Bool(value) => state.reachable = *value == truth,
            ExprKind::Bin(op, left, right) => {
                state.assume_relation(*op, left, right, truth, self.sites);
            }
            ExprKind::Method(base, _, keys) if self.site(expr, Site::MapHas) => {
                if let [key] = keys.as_slice()
                    && let (Some(base), Some(key)) = (Term::of(base), Term::of(key))
                {
                    state.assume_present(Term::Index(Box::new(base), Box::new(key)), truth);
                }
            }
            ExprKind::Method(base, _, _) if self.site(expr, Site::NodeValid) => {
                if let Some(node) = Term::of(base) {
                    state.assume_valid(node, truth);
                }
            }
            ExprKind::Method(base, _, _)
                if truth && receiver_unchanged && self.site(expr, Site::NodePresence) =>
            {
                if let Some(node) = Term::of(base) {
                    state.assume_valid(node, true);
                }
            }
            _ => {}
        }
    }
}
