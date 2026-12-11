// `use util;`: another `.bs` file linked into this one when it compiles. Its
// items take the name `util::item`, and a private function a name no script
// can write. `crate::reach` says who may name the rest.

use crate::Error;
use crate::ast::{Block, Expr, ExprKind, Part, Pattern, Pos, Program, StmtKind, Ty};
use crate::parse;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// What a `use` finds: `(from, name)` to the used file's key and source.
pub type Find = dyn Fn(&str, &str) -> Option<(String, String)>;

/// Finds a module for a file, or `None` when there is no such file.
#[derive(Clone)]
pub struct Modules(pub Rc<Find>);

impl std::fmt::Debug for Modules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Modules")
    }
}

/// Which files are the editor's, by key, as the host judges them from where
/// each sits ([`crate::Options::editor`]).
#[derive(Clone)]
pub struct EditorFiles(pub Rc<dyn Fn(&str) -> bool>);

impl EditorFiles {
    #[must_use]
    pub fn holds(&self, key: &str) -> bool {
        (self.0)(key)
    }
}

impl std::fmt::Debug for EditorFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EditorFiles")
    }
}

/// A `use` in `root`, the file at `from`, of a module that is the editor's
/// when `from` is not: a game's runtime never runs the editor's files.
pub(crate) fn no_editors_use(
    root: &Program,
    from: &str,
    modules: Option<&Modules>,
    editor: Option<&EditorFiles>,
) -> Result<(), Error> {
    let (Some(modules), Some(editor)) = (modules, editor) else {
        return Ok(());
    };
    if root.uses.is_empty() || editor.holds(from) {
        return Ok(());
    }
    for (path, pos) in &root.uses {
        if let Some((key, _)) = (modules.0)(from, path)
            && editor.holds(&key)
        {
            return Err(Error {
                pos: *pos,
                msg: format!(
                    "`use {path};` reaches `{key}`, which is the editor's: a game's runtime does not run the editor's files, so only a file under `editor/` may use it"
                ),
            });
        }
    }
    Ok(())
}

/// Each module file read for its declarations, and where each `use` led,
/// kept across compiles: every unit reads the declarations of the modules it
/// uses, and the scripts of a game use the same ones. What owns it says when
/// a file changed ([`Parsed::forget`]).
#[derive(Clone, Default)]
pub struct Parsed(Rc<RefCell<Cache>>);

#[derive(Default)]
struct Cache {
    files: HashMap<String, Declared>,
    /// Each `use` read so far, by the folder it was written in and its path.
    found: HashMap<(String, String), String>,
}

struct Declared {
    /// The source it was read from: compared, which is faster than a hash.
    source: Rc<str>,
    program: Rc<Program>,
    /// What it declares, by hash: a unit built against it stays good while
    /// this does.
    hash: u64,
}

impl std::fmt::Debug for Parsed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Parsed")
    }
}

impl Parsed {
    /// What `source`, the file at `key`, declares, by hash: its structs,
    /// constants and what its functions take and give, not their bodies.
    ///
    /// # Errors
    /// A file that does not parse.
    pub fn declarations(&self, key: &str, source: &str) -> Result<u64, Error> {
        Ok(self.get(key, source)?.1)
    }

    /// The events `source`, the file at `key`, declares, in order.
    ///
    /// # Errors
    /// A file that does not parse.
    pub fn events(&self, key: &str, source: &str) -> Result<Vec<crate::Event>, Error> {
        let (program, _) = self.get(key, source)?;
        Ok(program.events.iter().map(crate::Event::from).collect())
    }

    /// What the file at `key` declared when last read, by hash, if it was.
    #[must_use]
    pub fn known(&self, key: &str) -> Option<u64> {
        self.0.borrow().files.get(key).map(|d| d.hash)
    }

    /// The file at `key` changed, or was made or removed: its declarations
    /// are read again, and every `use` found again.
    pub fn forget(&self, key: &str) {
        let mut cache = self.0.borrow_mut();
        cache.files.remove(key);
        cache.found.clear();
    }

    fn cached(&self, key: &str) -> Option<Rc<Program>> {
        self.0
            .borrow()
            .files
            .get(key)
            .map(|d| Rc::clone(&d.program))
    }

    fn get(&self, key: &str, source: &str) -> Result<(Rc<Program>, u64), Error> {
        if let Some(d) = self.0.borrow().files.get(key)
            && *d.source == *source
        {
            return Ok((d.program.clone(), d.hash));
        }
        let mut m = parse::parse(source).map_err(|e| in_file(&e, key))?;
        for f in &mut m.fns {
            f.body = Block::default();
        }
        let hash = declared_hash(&m);
        let program = Rc::new(m);
        self.0.borrow_mut().files.insert(
            key.to_string(),
            Declared {
                source: source.into(),
                program: program.clone(),
                hash,
            },
        );
        Ok((program, hash))
    }
}

// What a bodiless program declares, positions left out: moving a function
// changes no caller.
fn declared_hash(m: &Program) -> u64 {
    use std::fmt::Write as _;
    let without_pos = |s: String| -> String {
        let mut out = String::with_capacity(s.len());
        let mut rest = s.as_str();
        while let Some(at) = rest.find("pos: Pos {") {
            out.push_str(&rest[..at]);
            rest = rest[at..].split_once('}').map_or("", |(_, r)| r);
        }
        out.push_str(rest);
        out
    };
    let mut text = String::new();
    for (n, fields) in &m.structs {
        let _ = write!(text, "struct {n}");
        for f in fields {
            let default = f
                .default
                .as_ref()
                .map(|d| without_pos(format!("{:?}", d.kind)));
            let _ = write!(
                text,
                " {} {:?} {} {} {} {default:?};",
                f.name, f.ty, f.public, f.internal, f.required
            );
        }
        text.push('\n');
    }
    let _ = writeln!(text, "classes {:?}", m.classes);
    for f in &m.fns {
        let _ = write!(
            text,
            "fn {} {} {} {}",
            f.key(),
            f.public,
            f.internal,
            f.is_async
        );
        for p in &f.params {
            let _ = write!(text, " {} {:?} {};", p.name, p.ty, p.by_ref);
        }
        let _ = writeln!(text, " -> {:?}", f.ret);
    }
    for x in &m.externs {
        let _ = write!(text, "extern {} {}", x.name, x.is_async);
        for p in &x.params {
            let _ = write!(text, " {:?};", p.ty);
        }
        let _ = writeln!(text, " -> {:?}", x.ret);
    }
    for (n, e) in &m.consts {
        let _ = writeln!(text, "const {n} {}", without_pos(format!("{:?}", e.kind)));
    }
    for (u, _) in &m.uses {
        let _ = writeln!(text, "use {u}");
    }
    for (n, internal) in &m.kept {
        let _ = writeln!(text, "kept {n} {internal}");
    }
    crate::fnv(text.as_bytes(), 0x6c62_272e_07bb_0142)
}

/// Every module `root` uses, and each one's, merged into it; the keys of the
/// files that went in. Modules may use each other in a circle, and the root
/// itself: a module's `editor::boot` is then the root's `boot`.
/// `bodies` false links each module's declarations only, for a unit: what
/// its functions take and give, its structs and constants.
pub(crate) fn link(
    root: &mut Program,
    from: &str,
    modules: Option<&Modules>,
    bodies: bool,
    parsed: Option<&Parsed>,
) -> Result<Vec<String>, Error> {
    let mut linked = Linker {
        modules,
        bodies,
        parsed,
        root: from.to_string(),
        made: Made::of(root),
        done: vec![],
        stack: vec![],
        out: Program::default(),
        deferred: vec![],
        typed_only: false,
        names: HashMap::new(),
        taken: HashSet::new(),
    };
    let uses = std::mem::take(&mut root.uses);
    let (own, bound) = linked.visit(from, &uses)?;
    requalify(root, &bound);
    if !own.is_empty() {
        unalias(root, &own, &linked.made);
    }
    // A unit reads a module its modules use only when what they declare
    // names one of its types.
    loop {
        let wanted = linked.wanted();
        let next: Vec<Deferred> = linked
            .deferred
            .iter()
            .filter(|d| wanted.contains(&d.name) && !linked.done.iter().any(|(k, _)| *k == d.key))
            .cloned()
            .collect();
        if next.is_empty() {
            break;
        }
        for d in next {
            linked.typed_only = true;
            linked.add(&d.name, d.key, d.source.as_deref())?;
            linked.typed_only = false;
        }
    }
    let mut out = std::mem::take(&mut linked.out);
    root.linked.append(&mut out.linked);
    root.structs.append(&mut out.structs);
    root.enums.append(&mut out.enums);
    root.classes.append(&mut out.classes);
    root.fns.append(&mut out.fns);
    root.consts.append(&mut out.consts);
    root.origin.append(&mut out.origin);
    root.class_origin.append(&mut out.class_origin);
    root.kept.append(&mut out.kept);
    root.files.push((String::new(), from.to_string()));
    let mut keys = Vec::with_capacity(linked.done.len());
    for (key, name) in std::mem::take(&mut linked.done) {
        // copy: the key goes both to the program's files and to the caller.
        root.files.push((name, key.clone()));
        keys.push(key);
    }
    for x in out.externs {
        if !root.externs.iter().any(|e| e.name == x.name) {
            root.externs.push(x);
        }
    }
    Ok(keys)
}

struct Linker<'a> {
    modules: Option<&'a Modules>,
    bodies: bool,
    parsed: Option<&'a Parsed>,
    root: String,
    /// Each file linked so far, and the name it goes by.
    done: Vec<(String, String)>,
    /// The files being linked, outermost first, and their names.
    stack: Vec<(String, String)>,
    /// What the root file declares, which is all a module's name for it reaches.
    made: Made,
    out: Program,
    /// Declarations only: the files the linked modules use, not linked yet.
    deferred: Vec<Deferred>,
    /// Linking a module only for its types: its structs, their methods and
    /// its constants, all that a file that does not `use` it can reach of it.
    typed_only: bool,
    /// The name each module file's items take in the linked program, by key:
    /// the name its `use` writes, unless another file already took that one.
    names: HashMap<String, String>,
    taken: HashSet<String>,
}

/// What one file calls a module, and the name the module's items take in the
/// linked program, where the two differ.
type Bound = Vec<(String, String)>;

/// A module a linked module uses, found but not linked.
#[derive(Clone)]
struct Deferred {
    name: String,
    key: String,
    /// Its source, where no [`Parsed`] keeps its declarations.
    source: Option<String>,
}

fn in_file(e: &Error, key: &str) -> Error {
    Error {
        pos: e.pos,
        msg: format!("in {key}: {}", e.msg),
    }
}

impl Linker<'_> {
    // A module's name is the using file's own: two files may each call a
    // different module `util`, but one file may not call two modules by one name.
    fn visit(&mut self, from: &str, uses: &[(String, Pos)]) -> Result<(Vec<String>, Bound), Error> {
        let mut aliases = vec![];
        let mut found: Vec<(String, String, Option<String>)> = vec![];
        for (path, pos) in uses {
            let name = path.rsplit("::").next().unwrap_or(path).to_string();
            let Some((key, source)) = self.find(from, path) else {
                let file = path.replace("::", "/");
                return Err(self.in_from(
                    from,
                    Error {
                        pos: *pos,
                        msg: format!(
                            "no module `{path}`: no `{file}.bs` beside this file or above it"
                        ),
                    },
                ));
            };
            let other = (aliases.contains(&name))
                .then_some(self.root.as_str())
                .or_else(|| {
                    found
                        .iter()
                        .find(|(n, ..)| *n == name)
                        .map(|(_, k, ..)| k.as_str())
                });
            if let Some(other) = other.filter(|other| **other != key) {
                return Err(self.in_from(
                    from,
                    Error {
                        pos: *pos,
                        msg: format!("`{name}` names both `{other}` and `{key}`"),
                    },
                ));
            }
            if key == self.root {
                if !aliases.contains(&name) {
                    aliases.push(name);
                }
                continue;
            }
            // Its functions would take the names of the prelude's.
            if crate::prelude::is_method(&format!("{name}::")) {
                return Err(self.in_from(
                    from,
                    Error {
                        pos: *pos,
                        msg: format!("`{name}` is a built-in type: give the module another name"),
                    },
                ));
            }
            if crate::prelude::is_called(&format!("{name}::")) {
                return Err(self.in_from(
                    from,
                    Error {
                        pos: *pos,
                        msg: format!(
                            "`{name}` is a module of the prelude: give the module another name"
                        ),
                    },
                ));
            }
            if !found.iter().any(|(_, k, ..)| *k == key) {
                found.push((name, key, source));
            }
        }
        // Every name this file writes is settled before any module it uses
        // is read, so the file's own modules keep the names it gives them.
        let mut bound = vec![];
        for (name, key, ..) in &found {
            let linked = self.name_for(key, name);
            if linked != *name {
                bound.push((name.clone(), linked));
            }
        }
        for (_, key, source) in found {
            let linked = self.names[&key].clone();
            self.add(&linked, key, source.as_deref())?;
        }
        Ok((aliases, bound))
    }

    // An error in a module's `use`, said of that module's file.
    fn in_from(&self, from: &str, e: Error) -> Error {
        if from == self.root {
            e
        } else {
            in_file(&e, from)
        }
    }

    // The name the module at `key`, which a file calls `name`, is linked
    // under: `name` when no other module took it, else its folder and name,
    // which no script can write.
    fn name_for(&mut self, key: &str, name: &str) -> String {
        if let Some(linked) = self.names.get(key) {
            return linked.clone();
        }
        let stem = key.strip_suffix(".bs").unwrap_or(key);
        let mut linked = name.to_string();
        let mut folders = stem.rsplit('/').skip(1);
        let mut n = 1;
        while self.taken.contains(&linked) {
            linked = if let Some(folder) = folders.next() {
                format!("{folder}/{linked}")
            } else {
                n += 1;
                format!("{stem}#{n}")
            };
        }
        self.taken.insert(linked.clone());
        self.names.insert(key.to_string(), linked.clone());
        linked
    }

    // Where `path`, used in `from`, leads, and the file's source when it was
    // read just now. Declarations only, a file found before is not read
    // again: its declarations are kept.
    fn find(&self, from: &str, path: &str) -> Option<(String, Option<String>)> {
        let Some(parsed) = self.parsed.filter(|_| !self.bodies) else {
            return self
                .modules
                .and_then(|m| (m.0)(from, path))
                .map(|(k, s)| (k, Some(s)));
        };
        let at = (
            from.rsplit_once('/').map_or("", |(d, _)| d).to_string(),
            path.to_string(),
        );
        if let Some(key) = parsed.0.borrow().found.get(&at) {
            return Some((key.clone(), None));
        }
        let (key, source) = self.modules.and_then(|m| (m.0)(from, path))?;
        // One that does not parse is read again, to say why.
        if parsed.get(&key, &source).is_err() {
            return Some((key, Some(source)));
        }
        parsed.0.borrow_mut().found.insert(at, key.clone());
        Some((key, None))
    }

    // The module at `key`: read from `source`, or the declarations kept.
    fn program(&self, key: &str, source: Option<&str>) -> Result<Program, Error> {
        let parsed = self.parsed.filter(|_| !self.bodies);
        match (parsed, source) {
            (Some(parsed), Some(source)) => Ok((*parsed.get(key, source)?.0).clone()),
            // copy: the module is renamed in place; the cache keeps its own.
            (Some(parsed), None) => parsed.cached(key).map(|p| (*p).clone()).ok_or(Error {
                pos: Pos::default(),
                msg: format!("internal: {key} was found but not kept"),
            }),
            (None, Some(source)) => parse::parse(source).map_err(|e| in_file(&e, key)),
            (None, None) => Err(Error {
                pos: Pos::default(),
                msg: format!("internal: no source for {key}"),
            }),
        }
    }

    // Links the module at `key` under `name`, unless it is already.
    fn add(&mut self, name: &str, key: String, source: Option<&str>) -> Result<(), Error> {
        let name = name.to_string();
        // Being linked by a visit further out, or linked already.
        if self.stack.iter().chain(&self.done).any(|(k, _)| *k == key) {
            return Ok(());
        }
        {
            let mut m = self.program(&key, source)?;
            if !self.bodies {
                for f in &mut m.fns {
                    f.body = Block::default();
                }
            }
            if self.typed_only {
                m.fns.retain(|f| f.owner.is_some());
                m.externs.clear();
            }
            let inner = std::mem::take(&mut m.uses);
            let (calls_root, bound) = if self.bodies {
                self.stack.push((key.clone(), name.clone()));
                let visited = self.visit(&key, &inner)?;
                self.stack.pop();
                visited
            } else {
                self.defer(&key, &inner)
            };
            requalify(&mut m, &bound);
            prefix(&mut m, &name, &key);
            // Only in the files that use the root: another's `events::listen`
            // is the engine's even when the root is `events.bs`.
            if !calls_root.is_empty() {
                unalias(&mut m, &calls_root, &self.made);
            }
            self.done.push((key, name.clone()));
            self.out.linked.push(name);
            self.out.structs.append(&mut m.structs);
            self.out.enums.append(&mut m.enums);
            self.out.classes.append(&mut m.classes);
            self.out.fns.append(&mut m.fns);
            self.out.consts.append(&mut m.consts);
            self.out.externs.append(&mut m.externs);
            self.out.origin.append(&mut m.origin);
            self.out.class_origin.append(&mut m.class_origin);
            self.out.kept.append(&mut m.kept);
        }
        Ok(())
    }

    // A module's uses, for a unit: kept for later, but for the names the
    // module calls the root file by, and the modules it names otherwise than
    // they are linked, which it answers.
    fn defer(&mut self, from: &str, uses: &[(String, Pos)]) -> (Vec<String>, Bound) {
        let mut aliases = vec![];
        let mut bound = vec![];
        for (path, _) in uses {
            let name = path.rsplit("::").next().unwrap_or(path).to_string();
            // One the module cannot find, or read, is its own unit's error.
            let Some((key, source)) = self.find(from, path) else {
                continue;
            };
            if source.is_some() && self.parsed.is_some() {
                continue;
            }
            if key == self.root {
                if !aliases.contains(&name) {
                    aliases.push(name);
                }
                continue;
            }
            let linked = self.name_for(&key, &name);
            if linked != name && !bound.iter().any(|(n, _)| *n == name) {
                bound.push((name, linked.clone()));
            }
            if !self.deferred.iter().any(|d| d.key == key) {
                self.deferred.push(Deferred {
                    name: linked,
                    key,
                    source,
                });
            }
        }
        (aliases, bound)
    }

    // The module names the linked declarations' types are prefixed with.
    fn wanted(&self) -> HashSet<String> {
        fn walk(t: &Ty, out: &mut HashSet<String>) {
            match t {
                Ty::Struct(s) => {
                    if let Some((m, _)) = s.split_once("::") {
                        out.insert(m.to_string());
                    }
                }
                Ty::Array(e) | Ty::Optional(e) => walk(e, out),
                Ty::Map(key, value) => {
                    walk(key, out);
                    walk(value, out);
                }
                Ty::Fn(params, ret, _) => {
                    for p in params {
                        walk(p, out);
                    }
                    walk(ret, out);
                }
                _ => {}
            }
        }
        let mut out = HashSet::new();
        for (_, fields) in &self.out.structs {
            for f in fields {
                walk(&f.ty, &mut out);
            }
        }
        for f in &self.out.fns {
            for p in &f.params {
                walk(&p.ty, &mut out);
            }
            walk(&f.ret, &mut out);
        }
        for x in &self.out.externs {
            for p in &x.params {
                walk(&p.ty, &mut out);
            }
            walk(&x.ret, &mut out);
        }
        out
    }
}

/// How a module's names change as it is linked.
pub(crate) trait Rename {
    /// Where the names that follow are written.
    fn at(&self, _pos: Pos) {}
    /// A function called by this name.
    fn func(&self, n: &str) -> Option<String>;
    /// A name read as a value: a constant, or a function.
    fn value(&self, n: &str) -> Option<String>;
    /// A bare name that is the module's own constant, which a pattern
    /// compares with where any other bare name binds.
    fn constant(&self, _n: &str) -> Option<String> {
        None
    }
    fn strukt(&self, n: &str) -> Option<String>;

    fn call(&self, _name: &mut String, _args: &mut Vec<Expr>, _pos: Pos) {}

    fn ty(&self, t: &mut Ty) {
        match t {
            Ty::Struct(s) => {
                if let Some(full) = self.strukt(s) {
                    *s = full;
                }
            }
            Ty::Array(e) | Ty::Optional(e) => self.ty(e),
            Ty::Map(key, value) => {
                self.ty(key);
                self.ty(value);
            }
            Ty::Fn(params, ret, _) => {
                for p in params {
                    self.ty(p);
                }
                self.ty(ret);
            }
            _ => {}
        }
    }
}

/// What a module's items are called from outside it.
struct Names {
    prefix: String,
    public_fns: HashSet<String>,
    private_fns: HashSet<String>,
    structs: HashSet<String>,
    consts: HashSet<String>,
}

impl Rename for Names {
    fn func(&self, n: &str) -> Option<String> {
        if self.public_fns.contains(n) {
            Some(format!("{}::{n}", self.prefix))
        } else if self.private_fns.contains(n) {
            // `#` is no character a script can write.
            Some(format!("{}::#{n}", self.prefix))
        } else {
            None
        }
    }
    fn value(&self, n: &str) -> Option<String> {
        self.constant(n).or_else(|| self.func(n))
    }
    fn constant(&self, n: &str) -> Option<String> {
        self.consts
            .contains(n)
            .then(|| format!("{}::{n}", self.prefix))
    }
    fn strukt(&self, n: &str) -> Option<String> {
        self.structs
            .contains(n)
            .then(|| format!("{}::{n}", self.prefix))
    }
}

/// A file's names for the modules it uses, as they are linked: `util::f`
/// in a file whose `util` is linked as `ui/util` is `ui/util::f`.
struct Requalify<'a>(&'a [(String, String)]);

impl Requalify<'_> {
    fn linked(&self, n: &str) -> Option<String> {
        let (module, item) = n.split_once("::")?;
        self.0
            .iter()
            .find(|(name, _)| name == module)
            .map(|(_, linked)| format!("{linked}::{item}"))
    }
}

impl Rename for Requalify<'_> {
    fn func(&self, n: &str) -> Option<String> {
        self.linked(n)
    }
    fn value(&self, n: &str) -> Option<String> {
        self.linked(n)
    }
    fn strukt(&self, n: &str) -> Option<String> {
        self.linked(n)
    }
}

fn requalify(prog: &mut Program, bound: &[(String, String)]) {
    if !bound.is_empty() {
        rename_all(prog, &Requalify(bound));
    }
}

/// What a root function or constant is called from a module, a name no
/// script writes, so no local of the same name can stand in front of it.
pub(crate) const ROOT: &str = "#root";

/// The root file's own functions, constants and structs.
struct Made {
    values: HashSet<String>,
    structs: HashSet<String>,
}

impl Made {
    fn of(root: &Program) -> Self {
        let fns = root
            .fns
            .iter()
            .filter(|f| f.owner.is_none())
            // copy: the names outlive the root, which linking changes.
            .map(|f| f.name.clone());
        Made {
            values: fns
                // copy: the names outlive the root, which linking changes.
                .chain(root.consts.iter().map(|(n, _)| n.clone()))
                .collect(),
            // copy: the names outlive the root, which linking changes.
            structs: root.structs.iter().map(|(n, _)| n.clone()).collect(),
        }
    }
}

/// The names a module calls the root file by: `editor::boot` is the root's
/// `#root::boot`, and `editor::State` its `State`. A name the root does not
/// declare stays as written, for the engine module of that name.
struct Unalias<'a>(&'a [String], &'a Made);

impl Unalias<'_> {
    fn bare(&self, n: &str) -> Option<String> {
        self.0
            .iter()
            .find_map(|a| n.strip_prefix(a.as_str())?.strip_prefix("::"))
            .map(str::to_string)
    }
}

impl Rename for Unalias<'_> {
    fn func(&self, n: &str) -> Option<String> {
        self.bare(n)
            .filter(|b| self.1.values.contains(b))
            .map(|b| format!("{ROOT}::{b}"))
    }
    fn value(&self, n: &str) -> Option<String> {
        self.func(n)
    }
    fn strukt(&self, n: &str) -> Option<String> {
        self.bare(n).filter(|b| self.1.structs.contains(b))
    }
}

fn unalias(prog: &mut Program, aliases: &[String], made: &Made) {
    rename_all(prog, &Unalias(aliases, made));
}

// Every name a program writes outside its own declarations' names.
fn rename_all(prog: &mut Program, names: &dyn Rename) {
    for e in &mut prog.enums {
        for v in &mut e.variants {
            for (_, t) in &mut v.fields {
                names.ty(t);
            }
        }
    }
    for (_, fields) in &mut prog.structs {
        for f in fields {
            names.ty(&mut f.ty);
            if let Some(d) = &mut f.default {
                expr(names, &mut vec![], d);
            }
        }
    }
    for (_, e) in &mut prog.consts {
        expr(names, &mut vec![], e);
    }
    for f in &mut prog.fns {
        // copy: the params are rewritten while the scope is read.
        let mut scope: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
        for p in &mut f.params {
            names.ty(&mut p.ty);
        }
        names.ty(&mut f.ret);
        block(names, &mut scope, &mut f.body);
    }
}

pub(crate) fn prefix(m: &mut Program, name: &str, key: &str) {
    let free = m.fns.iter().filter(|f| f.owner.is_none());
    let (public, private): (Vec<_>, Vec<_>) = free.partition(|f| f.public || f.internal);
    let names = Names {
        prefix: name.to_string(),
        // copy: the names outlive the module, which is renamed below.
        public_fns: public.iter().map(|f| f.name.clone()).collect(),
        // copy: the names outlive the module, which is renamed below.
        private_fns: private.iter().map(|f| f.name.clone()).collect(),
        // copy: the names outlive the module, which is renamed below.
        structs: m.structs.iter().map(|(n, _)| n.clone()).collect(),
        // copy: the names outlive the module, which is renamed below.
        consts: m.consts.iter().map(|(n, _)| n.clone()).collect(),
    };
    for (n, fields) in &mut m.structs {
        for f in fields {
            names.ty(&mut f.ty);
            if let Some(d) = &mut f.default {
                expr(&names, &mut vec![], d);
            }
        }
        *n = format!("{name}::{n}");
    }
    for e in &mut m.enums {
        for v in &mut e.variants {
            for (_, t) in &mut v.fields {
                names.ty(t);
            }
        }
        e.name = format!("{name}::{}", e.name);
    }
    for n in &mut m.classes {
        *n = format!("{name}::{n}");
        m.class_origin.push((n.clone(), key.to_string()));
    }
    for (n, e) in &mut m.consts {
        expr(&names, &mut vec![], e);
        *n = format!("{name}::{n}");
    }
    for (n, _) in &mut m.kept {
        *n = format!("{name}::{n}");
    }
    for f in &mut m.fns {
        match &mut f.owner {
            Some(o) => *o = format!("{name}::{o}"),
            None => f.name = names.func(&f.name).unwrap_or_else(|| f.name.clone()),
        }
        // copy: the params are rewritten while the scope is read.
        let mut scope: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
        for p in &mut f.params {
            names.ty(&mut p.ty);
        }
        names.ty(&mut f.ret);
        block(&names, &mut scope, &mut f.body);
        m.origin.push((f.key(), key.to_string()));
    }
    for x in &mut m.externs {
        for p in &mut x.params {
            names.ty(&mut p.ty);
        }
        names.ty(&mut x.ret);
    }
}

pub(crate) fn block(n: &dyn Rename, scope: &mut Vec<String>, b: &mut Block) {
    let mark = scope.len();
    for s in &mut b.stmts {
        n.at(s.pos);
        match &mut s.kind {
            StmtKind::Let { name, ty, init } => {
                expr(n, scope, init);
                if let Some(t) = ty {
                    n.ty(t);
                }
                scope.push(name.clone());
            }
            StmtKind::Assign { target, value, .. } => {
                expr(n, scope, target);
                expr(n, scope, value);
            }
            StmtKind::Expr(e) | StmtKind::Return(Some(e)) => expr(n, scope, e),
            StmtKind::While { cond, body } => {
                expr(n, scope, cond);
                block(n, scope, body);
            }
            StmtKind::Loop(body) => block(n, scope, body),
            StmtKind::ForRange {
                var,
                from,
                to,
                body,
            } => {
                expr(n, scope, from);
                expr(n, scope, to);
                scope.push(var.clone());
                block(n, scope, body);
                scope.pop();
            }
            StmtKind::ForEach { var, items, body } => {
                expr(n, scope, items);
                scope.push(var.clone());
                block(n, scope, body);
                scope.pop();
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
    if let Some(t) = &mut b.tail {
        expr(n, scope, t);
    }
    scope.truncate(mark);
}

// `Shape::Circle` as the module names its enum: `util::Shape::Circle`.
fn variant_path(n: &dyn Rename, path: &mut String) {
    if let Some((head, variant)) = path.rsplit_once("::")
        && let Some(full) = n.strukt(head)
    {
        *path = format!("{full}::{variant}");
    }
}

// A path renamed as an expression's would be, so `verbs::UNDO` names the same
// constant in both; the variants left are `enums::lower`'s to tell apart.
fn pattern(n: &dyn Rename, scope: &mut Vec<String>, p: &mut Pattern, pos: Pos) {
    match p {
        Pattern::Variant { path, binds } if binds.is_empty() => match n.value(path) {
            Some(full) => *path = full,
            None => variant_path(n, path),
        },
        Pattern::Variant { path, binds } => {
            variant_path(n, path);
            // copy: the scope outlives the pattern, which is rewritten.
            scope.extend(binds.iter().map(|(_, bound)| bound.clone()));
        }
        Pattern::Bind(name) => match n.constant(name) {
            Some(full) if !scope.contains(name) => {
                *p = Pattern::Value(Expr {
                    kind: ExprKind::Var(full),
                    pos,
                });
            }
            _ => scope.push(name.clone()),
        },
        Pattern::Value(e) => expr(n, scope, e),
        Pattern::Or(alternatives) => {
            for a in alternatives {
                pattern(n, scope, a, pos);
            }
        }
        Pattern::Any => {}
    }
}

fn call_values(n: &dyn Rename, name: &str, args: &mut [Expr]) -> usize {
    if matches!(name, crate::decode::DECODE | crate::decode::JSON_DECODE)
        && let Some(Expr {
            kind: ExprKind::Var(ty),
            pos,
        }) = args.first_mut()
    {
        n.at(*pos);
        if let Some(full) = n.strukt(ty) {
            *ty = full;
        }
        return 1;
    }
    0
}

pub(crate) fn expr(n: &dyn Rename, scope: &mut Vec<String>, e: &mut Expr) {
    n.at(e.pos);
    let local = |scope: &Vec<String>, v: &str| scope.iter().any(|s| s == v);
    match &mut e.kind {
        ExprKind::Call(name, args) => {
            if !local(scope, name) {
                match n.func(name) {
                    Some(full) => *name = full,
                    None => variant_path(n, name),
                }
            }
            let first_value = call_values(n, name, args);
            for a in args.iter_mut().skip(first_value) {
                expr(n, scope, a);
            }
            n.call(name, args, e.pos);
        }
        ExprKind::Var(v) if !local(scope, v) => match n.value(v) {
            Some(full) => *v = full,
            None => variant_path(n, v),
        },
        ExprKind::StructLit(s, fields) => {
            match n.strukt(s) {
                Some(full) => *s = full,
                None => variant_path(n, s),
            }
            for (_, f) in fields {
                expr(n, scope, f);
            }
        }
        ExprKind::Match(subject, arms) => {
            expr(n, scope, subject);
            for arm in arms {
                let mark = scope.len();
                pattern(n, scope, &mut arm.pattern, arm.pos);
                expr(n, scope, &mut arm.body);
                scope.truncate(mark);
            }
        }
        ExprKind::Block(b) => block(n, scope, b),
        ExprKind::Cast(a, t) => {
            expr(n, scope, a);
            n.ty(t);
        }
        ExprKind::Interp(parts) => {
            for p in parts {
                if let Part::Value(v) = p {
                    expr(n, scope, v);
                }
            }
        }
        ExprKind::Bin(_, a, b) | ExprKind::Index(a, b) | ExprKind::ArrayRepeat(a, b) => {
            expr(n, scope, a);
            expr(n, scope, b);
        }
        ExprKind::Unary(_, a) | ExprKind::Field(a, _) | ExprKind::Await(a) => expr(n, scope, a),
        ExprKind::Method(base, _, args) => {
            expr(n, scope, base);
            for a in args {
                expr(n, scope, a);
            }
        }
        ExprKind::ArrayLit(items) => {
            for i in items {
                expr(n, scope, i);
            }
        }
        ExprKind::MapLit(entries) => {
            for (key, value) in entries {
                expr(n, scope, key);
                expr(n, scope, value);
            }
        }
        ExprKind::If(c, then, els) => {
            expr(n, scope, c);
            block(n, scope, then);
            if let Some(b) = els {
                block(n, scope, b);
            }
        }
        ExprKind::Resumed(t, _) => n.ty(t),
        ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Str(_)
        | ExprKind::Nil
        | ExprKind::Var(_)
        | ExprKind::SelfRef => {}
    }
}
