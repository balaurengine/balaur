use crate::ast::{BinOp, Expr, ExprKind, UnOp};
use crate::vocabulary::words::{hooks, methods};

use super::{Site, Sites};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Term {
    Name(String),
    SelfRef,
    Field(Box<Term>, String),
    Index(Box<Term>, Box<Term>),
    Len(Box<Term>),
    Int(i64),
    Str(String),
}

impl Term {
    pub(super) fn of(expr: &Expr) -> Option<Self> {
        Some(match &expr.kind {
            ExprKind::Var(name) => Self::Name(name.clone()),
            ExprKind::SelfRef => Self::SelfRef,
            ExprKind::Field(base, name) => Self::Field(Box::new(Self::of(base)?), name.clone()),
            ExprKind::Index(base, key) => {
                Self::Index(Box::new(Self::of(base)?), Box::new(Self::of(key)?))
            }
            ExprKind::Int(number) => Self::Int(*number),
            ExprKind::Str(value) => Self::Str(value.clone()),
            ExprKind::Unary(UnOp::Neg, inner) => {
                let Self::Int(number) = Self::of(inner)? else {
                    return None;
                };
                Self::Int(number.wrapping_neg())
            }
            _ => return None,
        })
    }

    fn resolved(expr: &Expr, sites: &Sites) -> Option<Self> {
        match &expr.kind {
            ExprKind::Var(_) if sites.constants.contains_key(&expr.pos) => {
                Self::of(&sites.constants[&expr.pos])
            }
            ExprKind::Unary(UnOp::Neg, inner) => {
                let Self::Int(number) = Self::resolved(inner, sites)? else {
                    return None;
                };
                Some(Self::Int(number.wrapping_neg()))
            }
            ExprKind::Bin(op, left, right) => {
                let (Self::Int(left), Self::Int(right)) =
                    (Self::resolved(left, sites)?, Self::resolved(right, sites)?)
                else {
                    return None;
                };
                Some(Self::Int(match op {
                    BinOp::Add => left.wrapping_add(right),
                    BinOp::Sub => left.wrapping_sub(right),
                    BinOp::Mul => left.wrapping_mul(right),
                    BinOp::Div => left.checked_div(right)?,
                    BinOp::Rem if right != 0 => left.wrapping_rem(right),
                    _ => return None,
                }))
            }
            _ => Self::of(expr),
        }
    }

    /// `resolved`, with text constants joined by `+`: a node path built from parts.
    pub(super) fn resolved_text(expr: &Expr, sites: &Sites) -> Option<Self> {
        if let ExprKind::Bin(BinOp::Add, left, right) = &expr.kind {
            let (Self::Str(left), Self::Str(right)) = (
                Self::resolved_text(left, sites)?,
                Self::resolved_text(right, sites)?,
            ) else {
                return None;
            };
            return Some(Self::Str(left + &right));
        }
        Self::resolved(expr, sites)
    }

    /// Whether `place` is this term or a part of it.
    fn contains(&self, place: &Self) -> bool {
        self == place
            || match self {
                Self::Field(base, _) | Self::Len(base) => base.contains(place),
                Self::Index(base, key) => base.contains(place) || key.contains(place),
                _ => false,
            }
    }

    /// Whether a write to `place` can change this term: a field of the same
    /// name on any object, or any element of any list or map.
    fn may_alias(&self, place: &Self) -> bool {
        let same = match (self, place) {
            (Self::Field(_, mine), Self::Field(_, theirs)) => mine == theirs,
            (Self::Index(..), Self::Index(..)) => true,
            _ => self == place,
        };
        same || match self {
            Self::Field(base, _) | Self::Len(base) => base.may_alias(place),
            Self::Index(base, key) => base.may_alias(place) || key.may_alias(place),
            _ => false,
        }
    }

    pub(super) fn names(&self, name: &str) -> bool {
        match self {
            Self::Name(other) => name == other,
            Self::Field(base, _) | Self::Len(base) => base.names(name),
            Self::Index(base, key) => base.names(name) || key.names(name),
            _ => false,
        }
    }

    pub(super) fn relation_operand(expr: &Expr, sites: &Sites) -> Option<Self> {
        if let ExprKind::Method(base, name, args) = &expr.kind
            && name == methods::LEN
            && args.is_empty()
            && [Site::ListLen, Site::StringLen]
                .into_iter()
                .any(|site| sites.checks.contains(&(expr.pos, site)))
        {
            return Some(Self::Len(Box::new(Self::of(base)?)));
        }
        Self::resolved(expr, sites)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Fact {
    Present(Term, bool),
    Valid(Term, bool),
    Compare(Term, BinOp, Term),
    Keys(Term, Vec<Term>),
    /// The handle is the node at this path from `self.node`.
    ScenePath(Term, String),
}

impl Fact {
    fn touches(&self, touched: impl Fn(&Term) -> bool) -> bool {
        match self {
            Self::Present(term, _) | Self::Valid(term, _) | Self::ScenePath(term, _) => {
                touched(term)
            }
            Self::Compare(left, _, right) => touched(left) || touched(right),
            Self::Keys(term, keys) => touched(term) || keys.iter().any(touched),
        }
    }
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "each is a fact of its own about the script's node or the path"
)]
#[derive(Clone)]
pub(super) struct State {
    facts: Vec<Fact>,
    /// `self.node` is live: no heap write moves it, only an unknown effect.
    self_node: bool,
    /// `self.node` is set: the engine never hands a script a nil node.
    owns_node: bool,
    /// The nodes the script's scenes put under `self.node` are there: nothing freed any.
    scene: bool,
    pub(super) reachable: bool,
    pub(super) writes: u64,
    pub(super) effects: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            facts: vec![],
            self_node: false,
            owns_node: false,
            scene: false,
            reachable: true,
            writes: 0,
            effects: 0,
        }
    }
}

impl State {
    pub(super) fn clear(&mut self) {
        self.writes += 1;
        self.effects += 1;
        self.facts.clear();
        self.self_node = false;
        self.scene = false;
    }

    /// After a call that may free nodes: every handle may be stale.
    pub(super) fn forget_nodes(&mut self) {
        self.effects += 1;
        self.facts.retain(|fact| !matches!(fact, Fact::Valid(..)));
        self.self_node = false;
        self.scene = false;
    }

    pub(super) fn trust_scene(&mut self) {
        self.scene = true;
    }

    pub(super) fn scene_trusted(&self) -> bool {
        self.scene
    }

    pub(super) fn at_scene_path(&mut self, name: &str, path: String) {
        self.facts
            .push(Fact::ScenePath(Term::Name(name.into()), path));
    }

    pub(super) fn scene_path(&self, name: &str) -> Option<String> {
        self.facts.iter().rev().find_map(|fact| match fact {
            Fact::ScenePath(Term::Name(held), path) if held == name => Some(path.clone()),
            _ => None,
        })
    }

    pub(super) fn unreachable() -> Self {
        Self {
            reachable: false,
            ..Self::default()
        }
    }

    /// The same facts and flags, whatever the counters say.
    pub(super) fn same_facts(&self, other: &Self) -> bool {
        self.reachable == other.reachable
            && self.self_node == other.self_node
            && self.owns_node == other.owns_node
            && self.scene == other.scene
            && self.facts.len() == other.facts.len()
            && self.facts.iter().all(|fact| other.facts.contains(fact))
    }

    /// A loop's measured end: `length` as it was entering the loop, kept
    /// only while each pass leaves that length alone.
    pub(super) fn mark_loop_end(&mut self, length: Term, depth: usize) {
        self.facts
            .push(Fact::Compare(length, BinOp::Eq, loop_end(depth)));
    }

    pub(super) fn loop_end_kept(&self, length: &Term, depth: usize) -> bool {
        let fact = Fact::Compare(length.clone(), BinOp::Eq, loop_end(depth));
        self.facts.contains(&fact)
    }

    pub(super) fn unmark_loop_end(&mut self, length: &Term, depth: usize) {
        let fact = Fact::Compare(length.clone(), BinOp::Eq, loop_end(depth));
        self.facts.retain(|held| *held != fact);
    }

    pub(super) fn pin_self_node(&mut self) {
        self.self_node = true;
        self.owns_node = true;
    }

    pub(super) fn write_heap(&mut self, preserves_lengths: bool) {
        self.writes += 1;
        let local_length =
            |term: &Term| matches!(term, Term::Len(base) if matches!(**base, Term::Name(_)));
        let stable =
            |term: &Term| matches!(term, Term::Int(_) | Term::Name(_)) || local_length(term);
        self.facts.retain(|fact| match fact {
            Fact::Valid(Term::Name(_), _)
            | Fact::Present(Term::Name(_), _)
            | Fact::ScenePath(Term::Name(_), _) => true,
            Fact::Compare(left, _, right) if preserves_lengths => {
                local_length(left) && stable(right) || stable(left) && local_length(right)
            }
            _ => false,
        });
    }

    /// After a write to `place`: the facts about it go, and so do those about
    /// what can share its storage when `shared`; a local struct's fields cannot.
    pub(super) fn write_place(&mut self, place: &Term, shared: bool) {
        self.writes += 1;
        self.facts.retain(|fact| {
            !fact.touches(|term| {
                if shared {
                    term.may_alias(place)
                } else {
                    term.contains(place)
                }
            })
        });
        if shared && matches!(place, Term::Field(_, name) if name == hooks::NODE_FIELD) {
            self.self_node = false;
            self.scene = false;
        }
    }

    pub(super) fn forget(&mut self, name: &str) {
        self.writes += 1;
        self.facts.retain(|fact| match fact {
            Fact::Present(term, _)
            | Fact::Valid(term, _)
            | Fact::Keys(term, _)
            | Fact::ScenePath(term, _) => !term.names(name),
            Fact::Compare(left, _, right) => !left.names(name) && !right.names(name),
        });
    }

    pub(super) fn join(mut self, other: Self) -> Self {
        if !self.reachable {
            return other;
        }
        if other.reachable {
            self.writes = self.writes.max(other.writes);
            self.effects = self.effects.max(other.effects);
            self.facts.retain(|fact| other.facts.contains(fact));
            self.self_node &= other.self_node;
            self.owns_node &= other.owns_node;
            self.scene &= other.scene;
        }
        self
    }

    pub(super) fn bind(&mut self, name: &str, value: &Expr, typed_map: bool, sites: &Sites) {
        let present = if sites.checks.contains(&(value.pos, Site::NeverNil)) {
            Some(true)
        } else {
            self.present(value)
        };
        let valid = self.valid(value);
        let length = literal_length(value);
        let shared_list = sites
            .checks
            .contains(&(value.pos, Site::ListBinding))
            .then(|| Term::of(value))
            .flatten()
            .filter(|shared| !shared.names(name));
        let constructed_nonempty = self.constructed_nonempty(value, sites);
        let integer = self.integer(value, sites);
        let measured = Term::relation_operand(value, sites)
            .filter(|term| matches!(term, Term::Len(_)) && !term.names(name));
        self.forget(name);
        let term = Term::Name(name.into());
        if let Some(present) = present {
            self.facts.push(Fact::Present(term.clone(), present));
        }
        if let Some(valid) = valid {
            self.facts.push(Fact::Valid(term.clone(), valid));
        }
        if let Some(integer) = integer {
            self.facts
                .push(Fact::Compare(term.clone(), BinOp::Eq, Term::Int(integer)));
        }
        if let Some(measured) = measured {
            self.facts
                .push(Fact::Compare(Term::Int(0), BinOp::Le, term.clone()));
            self.facts
                .push(Fact::Compare(term.clone(), BinOp::Eq, measured));
        }
        if let Some(length) = length {
            self.facts.push(Fact::Compare(
                Term::Len(Box::new(term.clone())),
                BinOp::Eq,
                Term::Int(length),
            ));
        }
        if let Some(shared) = shared_list {
            self.facts.push(Fact::Compare(
                Term::Len(Box::new(term.clone())),
                BinOp::Eq,
                Term::Len(Box::new(shared)),
            ));
        }
        if let Some(nonempty) = constructed_nonempty {
            let length = Term::Len(Box::new(term.clone()));
            let fact = if nonempty {
                Fact::Compare(Term::Int(1), BinOp::Le, length)
            } else {
                Fact::Compare(length, BinOp::Eq, Term::Int(0))
            };
            self.facts.push(fact);
        }
        if typed_map
            && let ExprKind::MapLit(rows) = &value.kind
            && let Some(keys) = rows
                .iter()
                .map(|(key, _)| {
                    Term::of(key).filter(|key| matches!(key, Term::Int(_) | Term::Str(_)))
                })
                .collect::<Option<Vec<_>>>()
        {
            self.facts.push(Fact::Keys(term, keys));
        }
    }

    pub(super) fn range(
        &mut self,
        var: &str,
        minimum: i64,
        limit: i64,
        measured_end: Option<Term>,
        starts_at_from: bool,
    ) {
        let term = Term::Name(var.into());
        if limit != i64::MAX {
            self.facts
                .push(Fact::Compare(term.clone(), BinOp::Lt, Term::Int(limit)));
        }
        if let Some(length) = measured_end {
            self.facts
                .push(Fact::Compare(term.clone(), BinOp::Lt, length));
        }
        if starts_at_from && minimum != i64::MIN {
            self.facts
                .push(Fact::Compare(Term::Int(minimum), BinOp::Le, term));
        }
        self.reachable &= minimum < limit;
    }

    fn presence(&self, term: &Term) -> Option<bool> {
        self.facts.iter().rev().find_map(|fact| match fact {
            Fact::Present(held, present) if term == held => Some(*present),
            Fact::Keys(map, keys) => match term {
                Term::Index(base, key)
                    if &**base == map && matches!(**key, Term::Int(_) | Term::Str(_)) =>
                {
                    Some(keys.contains(key))
                }
                _ => None,
            },
            _ => None,
        })
    }

    pub(super) fn present(&self, expr: &Expr) -> Option<bool> {
        match expr.kind {
            ExprKind::Nil => Some(false),
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::ArrayLit(_)
            | ExprKind::ArrayRepeat(..)
            | ExprKind::StructLit(..)
            | ExprKind::MapLit(_) => Some(true),
            _ => self.presence(&Term::of(expr)?),
        }
    }

    pub(super) fn record_presence(&mut self, expr: &Expr, present: bool) {
        if let Some(term) = Term::of(expr) {
            self.facts.push(Fact::Present(term, present));
        }
    }

    pub(super) fn assume_present(&mut self, term: Term, present: bool) {
        if let Some(known) = self.presence(&term) {
            self.reachable = known == present;
        } else {
            self.facts.push(Fact::Present(term, present));
        }
    }

    fn validity(&self, term: &Term) -> Option<bool> {
        if self.self_node && is_self_node(term) {
            return Some(true);
        }
        self.facts.iter().rev().find_map(|fact| match fact {
            Fact::Valid(held, valid) if term == held => Some(*valid),
            _ => None,
        })
    }

    pub(super) fn valid(&self, expr: &Expr) -> Option<bool> {
        if matches!(expr.kind, ExprKind::Nil) {
            Some(false)
        } else {
            self.validity(&Term::of(expr)?)
        }
    }

    /// A live handle is not nil; a freed one is not nil either, but proves nothing.
    pub(super) fn non_nil(&self, expr: &Expr) -> Option<bool> {
        if self.valid(expr) == Some(true)
            || self.owns_node && Term::of(expr).is_some_and(|term| is_self_node(&term))
        {
            return Some(true);
        }
        self.present(expr)
    }

    pub(super) fn assume_valid(&mut self, term: Term, valid: bool) {
        if let Some(known) = self.validity(&term) {
            self.reachable = known == valid;
        } else {
            self.facts.push(Fact::Valid(term, valid));
        }
    }

    pub(super) fn assume_relation(
        &mut self,
        op: BinOp,
        left: &Expr,
        right: &Expr,
        truth: bool,
        sites: &Sites,
    ) {
        let Some(op) = comparison(op, truth) else {
            return;
        };
        if matches!(op, BinOp::Eq | BinOp::Ne) {
            let tested = match (&left.kind, &right.kind) {
                (_, ExprKind::Nil) => Some(left),
                (ExprKind::Nil, _) => Some(right),
                _ => None,
            };
            if let Some(tested) = tested {
                if let Some(term) = Term::of(tested) {
                    self.assume_present(term, op == BinOp::Ne);
                }
                return;
            }
        }
        if let (Some(left), Some(right)) = (
            Term::relation_operand(left, sites),
            Term::relation_operand(right, sites),
        ) {
            if let Some(known) = self.compare(&left, op, &right) {
                self.reachable = known;
            } else {
                let (left, op, right) = ordered(left, op, right);
                self.facts.push(Fact::Compare(left, op, right));
            }
        }
    }

    fn integer(&self, expr: &Expr, sites: &Sites) -> Option<i64> {
        let (low, high) = self.interval(&Term::resolved(expr, sites)?);
        (low == high).then_some(low)
    }

    pub(super) fn integer_bounds(&self, expr: &Expr, sites: &Sites) -> (i64, i64) {
        Term::relation_operand(expr, sites)
            .map_or((i64::MIN, i64::MAX), |term| self.interval(&term))
    }

    pub(super) fn excludes(&self, expr: &Expr, number: i64, sites: &Sites) -> Option<bool> {
        self.compare(
            &Term::relation_operand(expr, sites)?,
            BinOp::Ne,
            &Term::Int(number),
        )
    }

    fn interval(&self, term: &Term) -> (i64, i64) {
        let (mut low, mut high) = self.direct_interval(term);
        for fact in &self.facts {
            let other = match fact {
                Fact::Compare(left, BinOp::Eq, right @ Term::Len(_)) if left == term => right,
                Fact::Compare(left, BinOp::Eq, right @ Term::Len(_)) if right == term => left,
                _ => continue,
            };
            let (other_low, other_high) = self.direct_interval(other);
            low = low.max(other_low);
            high = high.min(other_high);
        }
        (low, high)
    }

    fn direct_interval(&self, term: &Term) -> (i64, i64) {
        if let Term::Int(number) = term {
            return (*number, *number);
        }
        let mut low = if matches!(term, Term::Len(_)) {
            0
        } else {
            i64::MIN
        };
        let mut high = i64::MAX;
        for fact in &self.facts {
            match fact {
                Fact::Compare(held, op, Term::Int(number)) if held == term => match op {
                    BinOp::Eq => {
                        low = low.max(*number);
                        high = high.min(*number);
                    }
                    BinOp::Lt => high = high.min(number.saturating_sub(1)),
                    BinOp::Le => high = high.min(*number),
                    _ => {}
                },
                Fact::Compare(Term::Int(number), op, held) if held == term => match op {
                    BinOp::Eq => {
                        low = low.max(*number);
                        high = high.min(*number);
                    }
                    BinOp::Lt => low = low.max(number.saturating_add(1)),
                    BinOp::Le => low = low.max(*number),
                    _ => {}
                },
                _ => {}
            }
        }
        for fact in &self.facts {
            if let Fact::Compare(left, BinOp::Ne, right) = fact {
                if pair(term, &Term::Int(low), left, right) {
                    low = low.saturating_add(1);
                }
                if pair(term, &Term::Int(high), left, right) {
                    high = high.saturating_sub(1);
                }
            }
        }
        (low, high)
    }

    fn compare(&self, left: &Term, op: BinOp, right: &Term) -> Option<bool> {
        let (left, op, right) = ordered(left, op, right);
        for fact in &self.facts {
            if let Fact::Compare(held, kind, other) = fact {
                if *kind == op
                    && (held == left && other == right
                        || symmetric(op) && pair(left, right, held, other))
                {
                    return Some(true);
                }
                if *kind == BinOp::Eq && op == BinOp::Ne && pair(left, right, held, other)
                    || *kind == BinOp::Ne && op == BinOp::Eq && pair(left, right, held, other)
                {
                    return Some(false);
                }
                if *kind == BinOp::Lt && op == BinOp::Le && held == left && other == right {
                    return Some(true);
                }
                if matches!((op, kind), (BinOp::Lt, BinOp::Le) | (BinOp::Le, BinOp::Lt))
                    && held == right
                    && other == left
                {
                    return Some(false);
                }
            }
        }
        if matches!(op, BinOp::Lt | BinOp::Le)
            && self.facts.iter().any(|first| {
                let Fact::Compare(start, first_kind @ (BinOp::Lt | BinOp::Le), middle) = first
                else {
                    return false;
                };
                start == left
                    && self.facts.iter().any(|second| {
                        matches!(second, Fact::Compare(from, next @ (BinOp::Lt | BinOp::Le), end)
                        if from == middle && end == right
                        && (op == BinOp::Le || *first_kind == BinOp::Lt || *next == BinOp::Lt))
                    })
            })
        {
            return Some(true);
        }
        let (min_left, max_left) = self.interval(left);
        let (min_right, max_right) = self.interval(right);
        match op {
            BinOp::Lt if max_left < min_right => Some(true),
            BinOp::Lt if min_left >= max_right => Some(false),
            BinOp::Le if max_left <= min_right => Some(true),
            BinOp::Le if min_left > max_right => Some(false),
            BinOp::Eq | BinOp::Ne if max_left < min_right || max_right < min_left => {
                Some(op == BinOp::Ne)
            }
            BinOp::Eq | BinOp::Ne if min_left == max_left && min_right == max_right => {
                Some((min_left == min_right) == (op == BinOp::Eq))
            }
            _ => None,
        }
    }

    fn length(base: &Expr) -> Option<Term> {
        literal_length(base)
            .map(Term::Int)
            .or_else(|| Some(Term::Len(Box::new(Term::of(base)?))))
    }

    pub(super) fn nonempty(&self, base: &Expr, sites: &Sites) -> Option<bool> {
        self.constructed_nonempty(base, sites)
            .or_else(|| self.compare(&Term::Int(0), BinOp::Lt, &Self::length(base)?))
    }

    pub(super) fn after_list_read(&mut self, base: &Expr, index: &Expr, sites: &Sites) {
        let (Some(length), Some(index)) = (Self::length(base), Term::resolved(index, sites)) else {
            return;
        };
        for (left, op, right) in [
            (Term::Int(0), BinOp::Le, index.clone()),
            (index, BinOp::Lt, length),
        ] {
            match self.compare(&left, op, &right) {
                Some(true) => {}
                Some(false) => {
                    self.reachable = false;
                    return;
                }
                None => self.facts.push(Fact::Compare(left, op, right)),
            }
        }
    }

    pub(super) fn in_bounds(
        &self,
        base: &Expr,
        index: &Expr,
        insert: bool,
        sites: &Sites,
    ) -> Option<bool> {
        if let ExprKind::Bin(BinOp::Sub, measured, delta) = &index.kind
            && let Some(measured) = Term::relation_operand(measured, sites)
            && let Some(Term::Int(delta)) = Term::resolved(delta, sites)
            && delta > 0
            && let Some(length @ Term::Len(_)) = Self::length(base)
        {
            if measured == length {
                return self.compare(&Term::Int(delta), BinOp::Le, &length);
            }
            if self.compare(&measured, BinOp::Eq, &length) == Some(true) {
                return self
                    .compare(&Term::Int(delta), BinOp::Le, &measured)
                    .or_else(|| self.compare(&Term::Int(delta), BinOp::Le, &length));
            }
        }
        let index = Term::resolved(index, sites)?;
        let lower = self.compare(&Term::Int(0), BinOp::Le, &index);
        let op = if insert { BinOp::Le } else { BinOp::Lt };
        let upper = match self.constructed_nonempty(base, sites) {
            Some(true) => self.compare(&index, op, &Term::Int(1)).filter(|safe| *safe),
            Some(false) => self.compare(&index, op, &Term::Int(0)),
            None => Self::length(base).and_then(|length| self.compare(&index, op, &length)),
        };
        match (lower, upper) {
            (Some(false), _) | (_, Some(false)) => Some(false),
            (Some(true), Some(true)) => Some(true),
            _ => None,
        }
    }
    fn constructed_nonempty(&self, expr: &Expr, sites: &Sites) -> Option<bool> {
        let ExprKind::Method(base, _, args) = &expr.kind else {
            return None;
        };
        if sites.checks.contains(&(expr.pos, Site::StringSplit))
            && let [separator] = args.as_slice()
            && matches!(Term::resolved(separator, sites), Some(Term::Str(text)) if !text.is_empty())
        {
            return Some(true);
        }
        if !sites.checks.contains(&(expr.pos, Site::StringChars)) {
            return None;
        }
        let text = Term::resolved(base, sites)?;
        if let Term::Str(text) = text {
            return Some(!text.is_empty());
        }
        self.compare(&text, BinOp::Ne, &Term::Str(String::new()))
            .or_else(|| self.compare(&Term::Int(0), BinOp::Lt, &Term::Len(Box::new(text))))
    }
}

/// A name no script can spell, for a loop's entry length at this depth.
fn loop_end(depth: usize) -> Term {
    Term::Name(format!("#end{depth}"))
}

pub(super) fn is_self_node(term: &Term) -> bool {
    matches!(term, Term::Field(base, name) if **base == Term::SelfRef && name == hooks::NODE_FIELD)
}

fn literal_length(expr: &Expr) -> Option<i64> {
    match &expr.kind {
        ExprKind::ArrayLit(items) => i64::try_from(items.len()).ok(),
        ExprKind::ArrayRepeat(_, count) => match Term::of(count)? {
            Term::Int(count) => Some(i64::from(count as u32)),
            _ => None,
        },
        ExprKind::Block(block) => literal_length(block.tail.as_deref()?),
        ExprKind::If(_, yes, Some(no)) => {
            let length = literal_length(yes.tail.as_deref()?)?;
            (literal_length(no.tail.as_deref()?) == Some(length)).then_some(length)
        }
        ExprKind::Match(_, arms) => {
            let (first, rest) = arms.split_first()?;
            let length = literal_length(&first.body)?;
            rest.iter()
                .all(|arm| literal_length(&arm.body) == Some(length))
                .then_some(length)
        }
        _ => None,
    }
}

fn comparison(op: BinOp, truth: bool) -> Option<BinOp> {
    use BinOp::{Eq, Ge, Gt, Le, Lt, Ne};
    Some(match (op, truth) {
        (Eq, true) | (Ne, false) => Eq,
        (Ne, true) | (Eq, false) => Ne,
        (Lt, true) | (Ge, false) => Lt,
        (Le, true) | (Gt, false) => Le,
        (Gt, true) | (Le, false) => Gt,
        (Ge, true) | (Lt, false) => Ge,
        _ => return None,
    })
}

fn ordered<T>(left: T, op: BinOp, right: T) -> (T, BinOp, T) {
    match op {
        BinOp::Gt => (right, BinOp::Lt, left),
        BinOp::Ge => (right, BinOp::Le, left),
        _ => (left, op, right),
    }
}

fn symmetric(op: BinOp) -> bool {
    matches!(op, BinOp::Eq | BinOp::Ne)
}

fn pair(left: &Term, right: &Term, first: &Term, second: &Term) -> bool {
    left == first && right == second || left == second && right == first
}

pub(super) fn either(left: Option<bool>, right: Option<bool>) -> Option<bool> {
    match (left, right) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    }
}
