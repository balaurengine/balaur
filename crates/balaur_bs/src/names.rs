//! What a file declares, calls and spells by name, read without building it:
//! for a checker that holds every script of a project against the events
//! something announces.

use crate::ast::{Block, EventDecl, Expr, ExprKind, Part, Pattern, Pos, Program, StmtKind, Ty};
use crate::{Error, HostApi, Literal, Options, parse};

/// How far a constant is followed through the constants it is made of.
const DEPTH: usize = 8;

/// An event a file declares its node sends: `event scored;`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    /// The `///` lines above it, as one line; empty when it has none.
    pub doc: String,
    /// Where its name is written.
    pub pos: Pos,
}

impl From<&EventDecl> for Event {
    fn from(declared: &EventDecl) -> Self {
        Event {
            name: declared.name.clone(),
            doc: declared.doc.clone(),
            pos: declared.pos,
        }
    }
}

/// A call one of whose arguments a literal or a constant spells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedCall {
    /// `events::listen` for a function, `emit` for `value.emit(..)`.
    pub callee: String,
    /// Called on a value, with a dot.
    pub method: bool,
    /// The node a method is called on, as a path from the file's own node
    /// where it reads as one; `.` is that node.
    pub on: Option<String>,
    /// Each such argument: its place among the arguments, the text it
    /// spells, and where it is written.
    pub args: Vec<(usize, String, Pos)>,
    /// Each argument that reads as a node the file's own node finds: its
    /// place, and the path from that node, `.` the node itself and a path
    /// opening with `/` one from the scene's root.
    pub nodes: Vec<(usize, String)>,
    /// The function or method the call is written in; empty outside one.
    pub within: String,
    /// Where the call is written.
    pub pos: Pos,
    /// How many arguments it is written with.
    pub arity: usize,
}

/// An argument that hands on one of its function's parameters, as it is or
/// inside a string: what lets a helper send an event its caller names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    pub callee: String,
    pub method: bool,
    /// The argument's place in the call.
    pub index: usize,
    /// The function it is written in, and the place of its parameter there.
    pub within: String,
    pub param: usize,
    /// The text before and after the parameter, `"{what}_changed"` being
    /// `("", "_changed")`.
    pub around: (String, String),
    pub pos: Pos,
}

/// One file's names.
#[derive(Clone, Debug, Default)]
pub struct Names {
    /// The file's own `event` items, in order.
    pub events: Vec<Event>,
    /// Each method of the class the file is named for, and where it is
    /// declared: what the engine may call on a node running the file.
    pub methods: Vec<(String, Pos)>,
    /// The `pub` ones among `methods` that are not `async`: those a call by
    /// name reaches and a typed call can stand in for.
    pub typed_callable: Vec<String>,
    /// Every function and method the file calls, or hands on as a value, by
    /// the name written.
    pub called: Vec<String>,
    /// Every string the file spells whole: a literal, a constant's value.
    pub strings: Vec<String>,
    /// Each string with `{..}` in it, as the text around its values.
    pub patterns: Vec<Vec<String>>,
    /// Each call that names something with a literal or a constant.
    pub calls: Vec<NamedCall>,
    /// The modules the file uses, by the name each goes by.
    pub modules: Vec<String>,
    /// The modules the file's own `use` lines name, by the name each goes by:
    /// one named `events` is what the file's `events::` calls.
    pub uses: Vec<String>,
    /// Every method name the file and its modules declare on a type of
    /// their own.
    pub declared_methods: Vec<String>,
    /// Each function of the file and a function it calls by name, as
    /// `(caller, callee)` with the callee's last segment: what a handler
    /// reaches through a helper.
    pub reaches: Vec<(String, String)>,
    /// Each function or method, by its last segment, called once or more
    /// with a first argument nothing spells: an `emit(word)` whose name is
    /// worked out at run time.
    pub unspelled: Vec<String>,
    /// Each argument handing on a parameter.
    pub passes: Vec<Pass>,
    /// Each `pub` field of the file's class a scene sets as node paths: a
    /// `Node`, a `Node?` or a `[Node]`.
    pub node_fields: Vec<String>,
}

/// The events `src` declares, in order.
///
/// # Errors
/// A file that does not parse.
pub fn events(src: &str) -> Result<Vec<Event>, Error> {
    Ok(parse::parse(src)?.events.iter().map(Event::from).collect())
}

/// What `src`, the file at `options.path`, declares, calls and spells. A
/// constant from a module it uses is read through `options.modules`.
///
/// # Errors
/// A file that does not parse, or a `use` that finds no file.
pub fn names(src: &str, options: &Options) -> Result<Names, Error> {
    let mut prog = parse::parse(src)?;
    let class = crate::script_class(&options.path);
    let mut found = Names {
        events: prog.events.iter().map(Event::from).collect(),
        methods: prog
            .fns
            .iter()
            .filter(|f| f.owner.as_deref() == Some(class.as_str()))
            // copy: the names outlive the program.
            .map(|f| (f.name.clone(), f.pos))
            .collect(),
        typed_callable: prog
            .fns
            .iter()
            .filter(|f| f.public && !f.is_async && f.owner.as_deref() == Some(class.as_str()))
            // copy: the names outlive the program.
            .map(|f| f.name.clone())
            .collect(),
        node_fields: prog
            .structs
            .iter()
            .filter(|(name, _)| *name == class)
            .flat_map(|(_, fields)| fields)
            .filter(|field| field.public && holds_nodes(&field.ty))
            // copy: the names outlive the program, which the walk below takes.
            .map(|field| field.name.clone())
            .collect(),
        ..Names::default()
    };
    found.uses = prog
        .uses
        .iter()
        .map(|(path, _)| path.rsplit("::").next().unwrap_or(path).to_string())
        .collect();
    if !prog.uses.is_empty() {
        crate::modules::link(
            &mut prog,
            &options.path,
            options.modules.as_ref(),
            false,
            options.parsed.as_ref(),
        )?;
    }
    // A module linked under its folder too, another having its name, still
    // goes by its own.
    found.modules = prog
        .linked
        .iter()
        .map(|m| m.rsplit('/').next().unwrap_or(m).to_string())
        .collect();
    found.declared_methods = prog
        .fns
        .iter()
        .filter(|f| f.owner.is_some())
        // copy: the names outlive the program.
        .map(|f| f.name.clone())
        .collect();
    let mut walk = Walk {
        prog: &prog,
        host: &options.host,
        found: &mut found,
        within: String::new(),
        params: Vec::new(),
        locals: Vec::new(),
    };
    for (_, value) in &prog.consts {
        walk.expr(value);
    }
    for (_, fields) in &prog.structs {
        for default in fields.iter().filter_map(|field| field.default.as_ref()) {
            walk.expr(default);
        }
    }
    // A module's functions are linked without their bodies: these are the file's.
    for function in &prog.fns {
        walk.within.clone_from(&function.name);
        // copy: the walk keeps the parameter names across the function body.
        walk.params = function.params.iter().map(|p| p.name.clone()).collect();
        walk.locals.clear();
        walk.block(&function.body);
    }
    found.reaches.sort_unstable();
    found.reaches.dedup();
    found.unspelled.sort_unstable();
    found.unspelled.dedup();
    found.called.sort_unstable();
    found.called.dedup();
    found.strings.sort_unstable();
    found.strings.dedup();
    Ok(found)
}

/// A type a scene writes as one node path or a list of them.
fn holds_nodes(ty: &Ty) -> bool {
    match ty {
        Ty::Node => true,
        Ty::Optional(inner) | Ty::Array(inner) => holds_nodes(inner),
        _ => false,
    }
}

struct Walk<'a> {
    prog: &'a Program,
    host: &'a HostApi,
    found: &'a mut Names,
    /// The function being walked, and its parameters.
    within: String,
    params: Vec<String>,
    /// Each local the function binds to a node a path finds, latest last.
    locals: Vec<(String, String)>,
}

/// What a node-finding argument reads as from the file's node: `self.node`,
/// `self.node.get_node(P)` and `scene::root().get_node(P)` with `P` spelled.
const SELF_NODE: &str = "node";
const GET_NODE: &str = "get_node";
const SCENE_ROOT: &str = "scene::root";

impl Walk<'_> {
    // The text `e` spells where the compiler can read it: a literal, or a
    // constant of the file, of a module it uses or of the engine.
    fn spelled(&self, e: &Expr, depth: usize) -> Option<String> {
        match &e.kind {
            ExprKind::Str(text) => Some(text.clone()),
            ExprKind::Var(name) if depth > 0 => {
                if let Some((_, value)) = self.prog.consts.iter().find(|(c, _)| c == name) {
                    return self.spelled(value, depth - 1);
                }
                match self.host.constant(name) {
                    Some(Literal::Str(text)) => Some(text.clone()),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    // The parameter `e` hands on, and the text around it.
    fn passed(&self, e: &Expr) -> Option<(usize, (String, String))> {
        let param = |name: &str| self.params.iter().position(|p| p == name);
        match &e.kind {
            ExprKind::Var(name) => Some((param(name)?, (String::new(), String::new()))),
            ExprKind::Interp(parts) => {
                let mut before = String::new();
                let mut after = String::new();
                let mut found = None;
                for part in parts {
                    match (part, found) {
                        (Part::Text(text), None) => before.push_str(text),
                        (Part::Text(text), Some(_)) => after.push_str(text),
                        (Part::Value(value), None) => match &value.kind {
                            ExprKind::Var(name) => found = Some(param(name)?),
                            _ => return None,
                        },
                        (Part::Value(_), Some(_)) => return None,
                    }
                }
                Some((found?, (before, after)))
            }
            _ => None,
        }
    }

    // The path `e` finds a node by from the file's own node, where it reads as one.
    fn node_path(&self, e: &Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Var(name) => self
                .locals
                .iter()
                .rev()
                .find(|(local, _)| local == name)
                // copy: a call keeps the path after the local goes out of scope.
                .map(|(_, path)| path.clone()),
            ExprKind::Field(on, field)
                if field == SELF_NODE && matches!(on.kind, ExprKind::SelfRef) =>
            {
                Some(".".to_string())
            }
            ExprKind::Method(on, callee, args) if callee == GET_NODE && args.len() == 1 => {
                let path = self.spelled(&args[0], DEPTH)?;
                match &on.kind {
                    ExprKind::Call(root, none) if root == SCENE_ROOT && none.is_empty() => {
                        Some(format!("/{}", path.trim_start_matches('/')))
                    }
                    _ if self.node_path(on).as_deref() == Some(".") => Some(path),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    // `on` is what a method is called on; a function has none.
    fn call(&mut self, callee: &str, on: Option<&Expr>, args: &[Expr], pos: Pos) {
        let method = on.is_some();
        self.found.called.push(callee.to_string());
        let last = callee.rsplit_once("::").map_or(callee, |(_, last)| last);
        if last != callee {
            self.found.called.push(last.to_string());
        }
        if !self.within.is_empty() {
            self.found
                .reaches
                .push((self.within.clone(), last.to_string()));
        }
        let named: Vec<(usize, String, Pos)> = args
            .iter()
            .enumerate()
            .filter_map(|(at, arg)| Some((at, self.spelled(arg, DEPTH)?, arg.pos)))
            .collect();
        for (index, arg) in args.iter().enumerate() {
            if let Some((param, around)) = self.passed(arg) {
                self.found.passes.push(Pass {
                    callee: callee.to_string(),
                    method,
                    index,
                    within: self.within.clone(),
                    param,
                    around,
                    pos,
                });
            }
        }
        if !args.is_empty() && named.first().is_none_or(|(at, ..)| *at != 0) {
            self.found.unspelled.push(last.to_string());
        }
        if !named.is_empty() {
            let nodes = args
                .iter()
                .enumerate()
                .filter_map(|(at, arg)| Some((at, self.node_path(arg)?)))
                .collect();
            self.found.calls.push(NamedCall {
                callee: callee.to_string(),
                method,
                on: on.and_then(|on| self.node_path(on)),
                args: named,
                nodes,
                within: self.within.clone(),
                pos,
                arity: args.len(),
            });
        }
    }

    fn block(&mut self, block: &Block) {
        for stmt in &block.stmts {
            match &stmt.kind {
                StmtKind::Let { name, init, .. } => {
                    self.expr(init);
                    if let Some(path) = self.node_path(init) {
                        self.locals.push((name.clone(), path));
                    }
                }
                StmtKind::Assign { target, value, .. } => {
                    self.expr(target);
                    self.expr(value);
                }
                StmtKind::Expr(e) | StmtKind::Return(Some(e)) => self.expr(e),
                StmtKind::While { cond, body } => {
                    self.expr(cond);
                    self.block(body);
                }
                StmtKind::Loop(body) => self.block(body),
                StmtKind::ForRange { from, to, body, .. } => {
                    self.expr(from);
                    self.expr(to);
                    self.block(body);
                }
                StmtKind::ForEach { items, body, .. } => {
                    self.expr(items);
                    self.block(body);
                }
                StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            }
        }
        if let Some(tail) = &block.tail {
            self.expr(tail);
        }
    }

    fn each(&mut self, items: &[Expr]) {
        for item in items {
            self.expr(item);
        }
    }

    fn pattern(&mut self, p: &Pattern) {
        match p {
            Pattern::Value(e) => self.expr(e),
            Pattern::Or(alternatives) => {
                for a in alternatives {
                    self.pattern(a);
                }
            }
            Pattern::Any | Pattern::Bind(_) | Pattern::Variant { .. } => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Str(text) => self.found.strings.push(text.clone()),
            ExprKind::Interp(parts) => {
                let mut text = vec![String::new()];
                for part in parts {
                    match part {
                        Part::Text(piece) => {
                            if let Some(last) = text.last_mut() {
                                last.push_str(piece);
                            }
                        }
                        Part::Value(value) => {
                            self.expr(value);
                            text.push(String::new());
                        }
                    }
                }
                self.found.patterns.push(text);
            }
            // A function handed on as a value is called by whoever takes it.
            ExprKind::Var(name) => self.found.called.push(name.clone()),
            ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) | ExprKind::ArrayRepeat(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::Unary(_, a)
            | ExprKind::Field(a, _)
            | ExprKind::Cast(a, _)
            | ExprKind::Await(a) => self.expr(a),
            ExprKind::Call(callee, args) => {
                self.call(callee, None, args, e.pos);
                self.each(args);
            }
            ExprKind::Method(on, callee, args) => {
                self.call(callee, Some(on), args, e.pos);
                self.expr(on);
                self.each(args);
            }
            ExprKind::StructLit(_, fields) => {
                for (_, value) in fields {
                    self.expr(value);
                }
            }
            ExprKind::ArrayLit(items) => self.each(items),
            ExprKind::MapLit(pairs) => {
                for (key, value) in pairs {
                    self.expr(key);
                    self.expr(value);
                }
            }
            ExprKind::If(cond, then, otherwise) => {
                self.expr(cond);
                self.block(then);
                if let Some(otherwise) = otherwise {
                    self.block(otherwise);
                }
            }
            ExprKind::Match(subject, arms) => {
                self.expr(subject);
                for arm in arms {
                    self.pattern(&arm.pattern);
                    self.expr(&arm.body);
                }
            }
            ExprKind::Block(block) => self.block(block),
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Nil
            | ExprKind::SelfRef
            | ExprKind::Resumed(..) => {}
        }
    }
}
