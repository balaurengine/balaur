use crate::ast::{BinOp, Block, Expr, ExprKind, Part, Pos, Stmt, StmtKind, UnOp};
use crate::vocabulary::words::host_calls;
mod facts;
#[cfg(test)]
mod tests;
use facts::{State, Term};

const OPTIONAL_UNWRAP: &str = "optional-unwrap";
const MAP_UPDATE: &str = "missing-map-key";
const LIST_BOUNDS: &str = "list-bounds";
const INTEGER_DIVISION: &str = "integer-division";
const INVALID_NODE: &str = "invalid-node";
const IGNORED_RESULT: &str = "ignored-failure-result";
const STALE_EXPECTATION: &str = "unfulfilled-lint-expectation";
const EXPECT: &str = "// expect-lint ";

/// Rule IDs accepted by `[check] script_lints`.
pub const SCRIPT_LINT_RULES: &[&str] = &[
    OPTIONAL_UNWRAP,
    MAP_UPDATE,
    LIST_BOUNDS,
    INTEGER_DIVISION,
    INVALID_NODE,
    IGNORED_RESULT,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptLint {
    pub pos: Pos,
    pub code: &'static str,
    /// The operation fails on every path that reaches this site.
    pub definite: bool,
    pub message: &'static str,
}

impl ScriptLint {
    /// What to show beside the rule ID in an editor or at a prompt.
    #[must_use]
    pub fn detail(&self) -> String {
        if self.definite {
            format!("will fail here: {}", self.message)
        } else {
            self.message.to_owned()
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
    FreeNode,
    NodeMethod,
    NodeComponent,
    CheckedResult,
    Read,
    LazyFallback,
}

#[derive(Default)]
pub(crate) struct Sites {
    pub checks: rustc_hash::FxHashSet<(Pos, Site)>,
    pub constants: rustc_hash::FxHashMap<Pos, Expr>,
    pub loop_writes: rustc_hash::FxHashMap<Pos, Vec<String>>,
}

pub(crate) fn node_method(name: &str) -> Option<Site> {
    match name {
        host_calls::IS_VALID => Some(Site::NodeValid),
        host_calls::HAS_COMPONENT | host_calls::HAS_TAG => Some(Site::NodePresence),
        host_calls::VISIBLE => Some(Site::LiveNodeRead),
        host_calls::FREE => Some(Site::FreeNode),
        host_calls::PATCH_COMPONENT => Some(Site::CheckedResult),
        host_calls::SET_VISIBLE | host_calls::SET_NAME => Some(Site::NodeMethod),
        _ => None,
    }
}

pub(crate) fn reads_node(name: &str) -> bool {
    matches!(
        name,
        host_calls::CHILDREN
            | host_calls::GET_NODE
            | host_calls::HAS_COMPONENT
            | host_calls::HAS_TAG
            | host_calls::NAME
            | host_calls::PARENT
            | host_calls::PATH
            | host_calls::VISIBLE
            | host_calls::VISIBLE_IN_TREE
    )
}

pub(crate) fn check(src: &str, rules: &[String], sites: &Sites) -> Vec<ScriptLint> {
    let Ok(program) = crate::parse::parse(src) else {
        return vec![];
    };
    let mut check = Check {
        sites,
        rules,
        found: vec![],
    };
    for function in &program.fns {
        check.block(&function.body, &mut State::default());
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
                message: "expected a script lint rule ID followed by a reason",
            });
        } else if check.enabled(rule) {
            let before = found.len();
            found.retain(|one| one.definite || one.code != rule || one.pos.line != line + 1);
            if found.len() == before {
                found.push(ScriptLint {
                    pos,
                    code: STALE_EXPECTATION,
                    definite: false,
                    message: "the expected lint did not fire on the following line",
                });
            }
        }
    }
    found.sort_by_key(|one| (one.pos.line, one.pos.col, one.code));
    found.dedup();
    found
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
}

impl Check<'_> {
    fn enabled(&self, rule: &str) -> bool {
        self.rules.iter().any(|enabled| enabled == rule)
    }

    fn site(&self, at: &Expr, site: Site) -> bool {
        self.sites.checks.contains(&(at.pos, site))
    }

    fn finding(&mut self, pos: Pos, code: &'static str, safe: Option<bool>, message: &'static str) {
        if safe != Some(true) && self.enabled(code) {
            self.found.push(ScriptLint {
                pos,
                code,
                definite: safe == Some(false),
                message,
            });
        }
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
                state.bind(name, init, self.site(init, Site::MapLiteral), self.sites);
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
                state.clear();
                let (mut entered, _) = self.condition(cond, state.clone());
                self.block(body, &mut entered);
            }
            StmtKind::ForRange {
                var,
                from,
                to,
                body,
            } => self.counted_loop(stmt.pos, var, from, to, body, state),
            StmtKind::ForEach { var, items, body } => {
                self.expr(items, state);
                let writes = self.sites.loop_writes.get(&stmt.pos).map(Vec::as_slice);
                Self::forget_loop_writes(state, var, writes);
                let mut entered = state.clone();
                entered.forget(var);
                self.block(body, &mut entered);
            }
            StmtKind::Loop(body) => {
                state.clear();
                self.block(body, &mut state.clone());
            }
            StmtKind::Return(value) => {
                if let Some(value) = value {
                    self.expr(value, state);
                }
                state.reachable = false;
            }
            StmtKind::Break | StmtKind::Continue => state.reachable = false,
        }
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
        let writes = self.sites.loop_writes.get(&pos).map(Vec::as_slice);
        let measured_end = writes
            .filter(|_| self.site(to, Site::ListLen))
            .and_then(|writes| {
                Term::relation_operand(to, self.sites).filter(|length| {
                    !length.names(var) && !writes.iter().any(|name| length.names(name))
                })
            });
        Self::forget_loop_writes(state, var, writes);
        let mut entered = state.clone();
        entered.forget(var);
        let starts_at_from = self.sites.checks.contains(&(pos, Site::StableLoopCounter));
        entered.range(var, minimum, limit, measured_end, starts_at_from);
        self.block(body, &mut entered);
    }

    fn forget_loop_writes(state: &mut State, var: &str, writes: Option<&[String]>) {
        if let Some(writes) = writes {
            for name in writes {
                if name != var {
                    state.forget(name);
                }
            }
        } else {
            state.clear();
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
                state.bind(name, value, self.site(value, Site::MapLiteral), self.sites);
            } else {
                state.forget(name);
            }
        } else if self.sites.checks.contains(&(pos, Site::LocalFieldWrite))
            && let Some(name) = local_field_root(target)
        {
            state.forget(name);
        } else {
            let same_key = before_value == state.writes;
            let map_set = self.sites.checks.contains(&(pos, Site::MapSet));
            if map_set || self.sites.checks.contains(&(pos, Site::ScriptMemoryWrite)) {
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
        let captured = state.valid(node);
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
        state.clear();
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
                self.component(expr, base, state);
            }
            ExprKind::Call(_, args) => {
                self.expressions(args, state);
                if !self.site(expr, Site::Read) {
                    state.clear();
                }
            }
            ExprKind::Await(value) => {
                self.expr(value, state);
                state.clear();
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

    fn expressions(&mut self, args: &[Expr], state: &mut State) {
        for arg in args {
            self.expr(arg, state);
        }
    }

    fn method(&mut self, expr: &Expr, base: &Expr, args: &[Expr], state: &mut State) {
        self.expr(base, state);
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
        let captured = (live_read || self.site(expr, Site::NodeMethod))
            .then(|| (state.valid(base), state.writes, state.effects));
        self.expressions(args, state);
        if !state.reachable {
            return;
        }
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
        if let Some((valid, before_writes, before_effects)) = captured {
            let safe = if before_writes == state.writes {
                state.valid(base)
            } else {
                valid.filter(|valid| !valid || before_effects == state.effects)
            };
            self.finding(
                expr.pos,
                INVALID_NODE,
                safe,
                "node operation needs a valid handle",
            );
        }
        if live_read && let Some(node) = Term::of(base) {
            state.assume_valid(node, true);
        }
        self.component(expr, base, state);
        if self.site(expr, Site::FreeNode)
            && let ExprKind::Var(name) = &base.kind
        {
            state.clear();
            state.assume_valid(Term::Name(name.clone()), false);
            return;
        }
        if self.site(expr, Site::ListPop) || self.site(expr, Site::ScriptMemoryWrite) {
            state.write_heap(false);
        } else if ![
            Site::OptionalUnwrap,
            Site::MapHas,
            Site::ListLen,
            Site::NodeValid,
            Site::Read,
        ]
        .into_iter()
        .any(|site| self.site(expr, site))
        {
            state.clear();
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

    fn component(&mut self, expr: &Expr, receiver: &Expr, state: &State) {
        if self.site(expr, Site::NodeComponent)
            && let ExprKind::Field(node, _) = &receiver.kind
        {
            self.finding(
                expr.pos,
                INVALID_NODE,
                state.valid(node),
                "component operation needs a valid node",
            );
        }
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
