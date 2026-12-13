use crate::Error;
use crate::ast::{
    BinOp, Block, EnumDecl, EventDecl, Expr, ExprKind, ExternDecl, Field, FnDecl, Param, Part, Pos,
    Program, Stmt, StmtKind, Ty, UnOp, Variant,
};
use crate::vocabulary::words;

mod patterns;

const MUT: &str = "mut";
const REQUIRED: &str = "required";

pub(crate) fn primitive_type(name: &str) -> Option<Ty> {
    Some(match name {
        words::keywords::INT => Ty::Int,
        words::keywords::FLOAT => Ty::Float,
        words::keywords::BOOL => Ty::Bool,
        words::keywords::STR => Ty::Str,
        words::keywords::BYTES => Ty::Bytes,
        words::keywords::ANY => Ty::Any,
        "Node" => Ty::Node,
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tok {
    Ident(String),
    Int(i64),
    Float(f64),
    Str(String, Pos),
    P(&'static str),
    Eof,
}

// Longest first: a lexer takes the first that matches.
pub(crate) const PUNCT: [&str; 47] = [
    "<<=", ">>=", "..", "->", "=>", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=",
    "%=", "&=", "|=", "^=", "<<", ">>", "::", "?.", "(", ")", "{", "}", "[", "]", ",", ";", ":",
    ".", "&", "|", "^", "~", "+", "-", "*", "/", "%", "=", "<", ">", "!", "?",
];

/// Note where a struct, a class, an enum or a const is declared: a name a
/// file declares twice is refused, as a function defined twice is.
fn declare(prog: &mut Program, name: &str, at: Pos) -> Result<(), Error> {
    if prog.decls.iter().any(|(declared, _)| declared == name) {
        return err(at, format!("`{name}` is defined twice"));
    }
    prog.decls.push((name.to_string(), at));
    Ok(())
}

fn err<T>(pos: Pos, msg: impl Into<String>) -> Result<T, Error> {
    Err(Error {
        pos,
        msg: msg.into(),
    })
}

pub(crate) fn lex(src: &str, at: Pos) -> Result<Vec<(Tok, Pos)>, Error> {
    let b = src.as_bytes();
    let (mut i, mut line, mut col) = (0usize, at.line, at.col);
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        let pos = Pos { line, col };
        if c == b'\n' {
            i += 1;
            line += 1;
            col = 1;
            continue;
        }
        if c.is_ascii_whitespace() {
            i += 1;
            col += 1;
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push((Tok::Ident(src[start..i].to_string()), pos));
        } else if c.is_ascii_digit() {
            let (tok, end) = lex_number(src, start, pos)?;
            i = end;
            out.push((tok, pos));
        } else if c == b'"' {
            let (text, end) = lex_string(src, start, pos)?;
            i = end;
            out.push((Tok::Str(text, Pos { line, col: col + 1 }), pos));
        } else if let Some(p) = PUNCT.iter().find(|p| src[i..].starts_with(**p)) {
            i += p.len();
            out.push((Tok::P(p), pos));
        } else {
            return err(pos, format!("unexpected character `{}`", c as char));
        }
        col += (i - start) as u32;
    }
    out.push((Tok::Eof, Pos { line, col }));
    Ok(out)
}

// A number from `start`: an int, or a float when it has a fraction or an exponent.
pub(crate) fn lex_number(src: &str, start: usize, pos: Pos) -> Result<(Tok, usize), Error> {
    let b = src.as_bytes();
    let digits = |mut i: usize| {
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
            i += 1;
        }
        i
    };
    let mut i = digits(start);
    let mut float = false;
    if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
        float = true;
        i = digits(i + 1);
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        float = true;
        i += 1;
        if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
            i += 1;
        }
        i = digits(i);
    }
    let text = src[start..i].replace('_', "");
    let tok = if float {
        Tok::Float(text.parse().map_err(|_| Error {
            pos,
            msg: "bad number".into(),
        })?)
    } else {
        Tok::Int(text.parse().map_err(|_| Error {
            pos,
            msg: "integer too large".into(),
        })?)
    };
    Ok((tok, i))
}

// A string literal from its opening quote; returns its text and the index past the closing one.
// Inside a `{..}` the text is code, kept as written for `interpolate` to lex:
// a string there is copied whole, quotes, escapes and all.
pub(crate) fn lex_string(src: &str, start: usize, pos: Pos) -> Result<(String, usize), Error> {
    let b = src.as_bytes();
    let mut i = start + 1;
    let mut s = String::new();
    let mut depth = 0u32;
    loop {
        match b.get(i) {
            None | Some(b'\n') => return err(pos, "unterminated string"),
            Some(b'{') if depth == 0 && b.get(i + 1) == Some(&b'{') => {
                s.push_str("{{");
                i += 2;
            }
            Some(b'{') => {
                depth += 1;
                s.push('{');
                i += 1;
            }
            Some(b'}') if depth > 0 => {
                depth -= 1;
                s.push('}');
                i += 1;
            }
            Some(b'"') if depth > 0 => {
                let end = nested_end(b, i).ok_or(Error {
                    pos,
                    msg: "`{` without `}` in a string".into(),
                })?;
                s.push_str(&src[i..end]);
                i = end;
            }
            Some(b'"') => return Ok((s, i + 1)),
            // `\u{1f}`: the character at that code point, as Rust writes it.
            Some(b'\\') if b.get(i + 1) == Some(&b'u') && b.get(i + 2) == Some(&b'{') => {
                let close = src[i..].find('}').map(|k| i + k);
                let ch = close
                    .and_then(|c| u32::from_str_radix(&src[i + 3..c], 16).ok())
                    .and_then(char::from_u32);
                let (Some(ch), Some(close)) = (ch, close) else {
                    return err(
                        Pos {
                            line: pos.line,
                            col: pos.col + (i - start) as u32,
                        },
                        "`\\u{..}` takes a code point in hex: `\\u{1f}`",
                    );
                };
                s.push(ch);
                i = close + 1;
            }
            Some(b'\\') => {
                let e = b.get(i + 1).copied().unwrap_or(b' ');
                s.push(match e {
                    b'n' => '\n',
                    b't' => '\t',
                    b'"' => '"',
                    b'\\' => '\\',
                    _ => {
                        return err(
                            Pos {
                                line: pos.line,
                                col: pos.col + (i - start) as u32,
                            },
                            format!("unknown escape `\\{}`", e as char),
                        );
                    }
                });
                i += 2;
            }
            Some(_) => {
                let ch = src[i..].chars().next().unwrap_or(' ');
                s.push(ch);
                i += ch.len_utf8();
            }
        }
    }
}

/// Just past the string literal that opens at `b[at]`.
fn nested_end(b: &[u8], at: usize) -> Option<usize> {
    let mut i = at + 1;
    loop {
        match b.get(i)? {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            b'\n' => return None,
            _ => i += 1,
        }
    }
}

/// The `}` that closes the `{` at `s[open]`, past any string or brace inside.
pub(crate) fn closing_brace(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    let (mut depth, mut i) = (0u32, open);
    while i < b.len() {
        match b[i] {
            b'"' => {
                i = nested_end(b, i)?;
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

struct Parser {
    toks: Vec<(Tok, Pos)>,
    i: usize,
}

pub(crate) fn parse(src: &str) -> Result<Program, Error> {
    let mut p = Parser {
        toks: lex(src, Pos { line: 1, col: 1 })?,
        i: 0,
    };
    let mut prog = Program::default();
    while p.peek() != &Tok::Eof {
        p.item(&mut prog)?;
    }
    let lines: Vec<&str> = src.lines().collect();
    for event in &mut prog.events {
        event.doc = doc_above(&lines, event.pos.line);
    }
    for (_, fields) in &mut prog.structs {
        for field in fields.iter_mut().filter(|field| field.public) {
            field.doc = doc_above(&lines, field.pos.line);
        }
    }
    Ok(prog)
}

/// The `///` lines directly above 1-based `line`, as one line of text.
pub(crate) fn doc_above(lines: &[&str], line: u32) -> String {
    let mut doc = vec![];
    let mut at = (line as usize).saturating_sub(1).min(lines.len());
    while at > 0 {
        let Some(text) = lines[at - 1].trim_start().strip_prefix("///") else {
            break;
        };
        doc.push(text.trim());
        at -= 1;
    }
    doc.reverse();
    doc.join(" ")
}

/// One expression on its own: what an editor finds before a `.`.
pub(crate) fn parse_expr(src: &str) -> Result<Expr, Error> {
    let mut p = Parser {
        toks: lex(src, Pos { line: 1, col: 1 })?,
        i: 0,
    };
    let e = p.expr(false)?;
    if p.peek() != &Tok::Eof {
        return p.fail("expected the end of the expression");
    }
    Ok(e)
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.i].0
    }
    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.i + n).min(self.toks.len() - 1)].0
    }
    fn pos(&self) -> Pos {
        self.toks[self.i].1
    }
    fn fail<T>(&self, msg: &str) -> Result<T, Error> {
        let found = match self.peek() {
            Tok::Ident(s) => format!("`{s}`"),
            Tok::Int(v) => v.to_string(),
            Tok::Float(v) => v.to_string(),
            Tok::Str(..) => "a string".into(),
            Tok::P(p) => format!("`{p}`"),
            Tok::Eof => "the end of the file".into(),
        };
        err(self.pos(), format!("{msg}, found {found}"))
    }
    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::P(x) if *x == p)
    }
    fn is_kw(&self, k: &str) -> bool {
        matches!(self.peek(), Tok::Ident(x) if x == k)
    }
    fn eat(&mut self, p: &str) -> bool {
        let hit = self.is(p);
        self.i += usize::from(hit);
        hit
    }
    fn eat_kw(&mut self, k: &str) -> bool {
        let hit = self.is_kw(k);
        self.i += usize::from(hit);
        hit
    }
    fn want(&mut self, p: &str) -> Result<(), Error> {
        if self.eat(p) {
            Ok(())
        } else {
            self.fail(&format!("expected `{p}`"))
        }
    }
    fn ident(&mut self) -> Result<String, Error> {
        if let Tok::Ident(s) = self.peek().clone() {
            self.i += 1;
            Ok(s)
        } else {
            self.fail("expected a name")
        }
    }

    fn item(&mut self, prog: &mut Program) -> Result<(), Error> {
        if self.eat_kw("use") {
            return self.use_decl(prog);
        }
        if self.starts_event() {
            return self.event(prog);
        }
        let (public, internal) = self.reach();
        if self.starts_event() {
            return self.fail("an `event` takes no `pub` or `internal`: any script may hear it");
        }
        let keep = |prog: &mut Program, name: &str| {
            if !public {
                prog.kept.push((name.to_string(), internal));
            }
        };
        if self.eat_kw("enum") {
            self.enum_decl(prog)?;
            let name = prog
                .enums
                .last()
                // copy: the program is changed while the name is read.
                .map(|e| e.name.clone())
                .unwrap_or_default();
            keep(prog, &name);
            return Ok(());
        }
        let class = self.is_kw(words::parse::CLASS);
        if self.eat_kw("struct") || self.eat_kw(words::parse::CLASS) {
            let at = self.pos();
            let name = self.ident()?;
            if class {
                prog.classes.push(name.clone());
            }
            declare(prog, &name, at)?;
            keep(prog, &name);
            let fields = self.fields()?;
            prog.structs.push((name, fields));
        } else if self.eat_kw("impl") {
            let owner = self.ident()?;
            self.want("{")?;
            while !self.eat("}") {
                let reach = self.reach();
                let f = self.func(reach, Some(owner.clone()))?;
                prog.fns.push(f);
            }
        } else if self.eat_kw("extern") {
            let is_async = self.eat_kw(words::parse::ASYNC);
            if !self.eat_kw(words::keywords::FN) {
                return self.fail("expected `fn` after `extern`");
            }
            let pos = self.pos();
            let name = self.ident()?;
            let params = self.params()?;
            let ret = if self.eat("->") { self.ty()? } else { Ty::Void };
            self.want(";")?;
            prog.externs.push(ExternDecl {
                name,
                is_async,
                params,
                ret,
                pos,
            });
        } else if self.eat_kw("const") {
            let at = self.pos();
            let name = self.ident()?;
            declare(prog, &name, at)?;
            keep(prog, &name);
            if self.eat(":") {
                self.ty()?;
            }
            self.want("=")?;
            let value = self.expr(false)?;
            self.want(";")?;
            prog.consts.push((name, value));
        } else {
            let f = self.func((public, internal), None)?;
            keep(prog, &f.name);
            prog.fns.push(f);
        }
        Ok(())
    }

    // `use a::b;`, or `use a::{b, c::d};` for several files under one path:
    // each is a use of its own, at its own name.
    fn use_decl(&mut self, prog: &mut Program) -> Result<(), Error> {
        let pos = self.pos();
        let mut path = self.ident()?;
        while self.eat("::") {
            if self.eat("{") {
                return self.use_group(prog, &path);
            }
            path = format!("{path}::{}", self.ident()?);
        }
        self.want(";")?;
        prog.uses.push((path, pos));
        Ok(())
    }

    fn use_group(&mut self, prog: &mut Program, under: &str) -> Result<(), Error> {
        let first = prog.uses.len();
        while !self.eat("}") {
            let at = self.pos();
            let mut name = self.ident()?;
            while self.eat("::") {
                name = format!("{name}::{}", self.ident()?);
            }
            prog.uses.push((format!("{under}::{name}"), at));
            if !self.eat(",") {
                self.want("}")?;
                break;
            }
        }
        if prog.uses.len() == first {
            return self.fail("a `use` group names at least one file: `use a::{b, c};`");
        }
        self.want(";")
    }

    // `event` is a word only here, where an item starts and a name follows:
    // anywhere else it is a name like any other.
    fn starts_event(&self) -> bool {
        self.is_kw(words::parse::EVENT) && matches!(self.peek_at(1), Tok::Ident(_))
    }

    // `event scored;`.
    fn event(&mut self, prog: &mut Program) -> Result<(), Error> {
        self.i += 1;
        let pos = self.pos();
        let name = self.ident()?;
        if prog.events.iter().any(|event| event.name == name) {
            return err(pos, format!("event `{name}` is declared twice"));
        }
        self.want(";")?;
        prog.events.push(EventDecl {
            name,
            doc: String::new(),
            pos,
        });
        Ok(())
    }

    // `{ pub speed: float = 2.0, node: Node }`.
    fn fields(&mut self) -> Result<Vec<Field>, Error> {
        self.want("{")?;
        let mut fields = Vec::new();
        while !self.eat("}") {
            let (public, internal) = self.reach();
            let pos = self.pos();
            let required = !matches!(self.peek_at(1), Tok::P(":")) && self.eat_kw(REQUIRED);
            let field = self.ident()?;
            self.want(":")?;
            let ty = self.ty()?;
            let default = if self.eat("=") {
                if required {
                    return err(pos, "a `required` field cannot have a default");
                }
                Some(self.expr(false)?)
            } else {
                None
            };
            fields.push(Field {
                name: field,
                ty,
                public,
                internal,
                required,
                default,
                pos,
                doc: String::new(),
            });
            if !self.eat(",") {
                self.want("}")?;
                break;
            }
        }
        Ok(fields)
    }

    // `pub`, `internal` or neither, before a declaration: a field may be
    // called `internal`.
    fn reach(&mut self) -> (bool, bool) {
        let public = self.eat_kw("pub");
        let internal =
            !public && !matches!(self.peek_at(1), Tok::P(":")) && self.eat_kw("internal");
        (public, internal)
    }

    // `enum Shape { Circle(float), Rect { w: float, h: float }, Empty }`,
    // past `enum`: the declaration, and the struct that holds a value of it.
    fn enum_decl(&mut self, prog: &mut Program) -> Result<(), Error> {
        let pos = self.pos();
        let name = self.ident()?;
        declare(prog, &name, pos)?;
        self.want("{")?;
        let mut variants = Vec::new();
        while !self.eat("}") {
            let at = self.pos();
            let variant = self.ident()?;
            let (fields, tuple) = if self.eat("(") {
                let mut fields = Vec::new();
                while !self.eat(")") {
                    fields.push((fields.len().to_string(), self.ty()?));
                    if !self.eat(",") {
                        self.want(")")?;
                        break;
                    }
                }
                (fields, true)
            } else if self.eat("{") {
                let mut fields = Vec::new();
                while !self.eat("}") {
                    let field = self.ident()?;
                    self.want(":")?;
                    fields.push((field, self.ty()?));
                    if !self.eat(",") {
                        self.want("}")?;
                        break;
                    }
                }
                (fields, false)
            } else {
                (Vec::new(), false)
            };
            variants.push(Variant {
                name: variant,
                fields,
                tuple,
                pos: at,
            });
            if !self.eat(",") {
                self.want("}")?;
                break;
            }
        }
        let decl = EnumDecl {
            name,
            variants,
            pos,
        };
        prog.structs
            .push((decl.name.clone(), crate::enums::holder(&decl)));
        prog.enums.push(decl);
        Ok(())
    }

    fn nil(&mut self) -> ExprKind {
        self.i += 1;
        ExprKind::Nil
    }

    fn func(
        &mut self,
        (public, internal): (bool, bool),
        owner: Option<String>,
    ) -> Result<FnDecl, Error> {
        let pos = self.pos();
        let is_async = self.eat_kw(words::parse::ASYNC);
        if !self.eat_kw(words::keywords::FN) {
            return self.fail("expected `fn`");
        }
        let name = self.ident()?;
        let params = self.params()?;
        let ret = if self.eat("->") { self.ty()? } else { Ty::Void };
        let body = self.block()?;
        Ok(FnDecl {
            name,
            owner,
            public,
            internal,
            is_async,
            params,
            ret,
            body,
            pos,
        })
    }

    // A Rust-style `self`, `&self` or `&mut self` is accepted and means nothing:
    // every function in an `impl` already has a mutable `self`.
    fn params(&mut self) -> Result<Vec<Param>, Error> {
        self.want("(")?;
        let mut params = Vec::new();
        while !self.eat(")") {
            if self.eat("&") {
                self.eat_kw(MUT);
            }
            if !self.eat_kw(words::keywords::SELF) {
                let pos = self.pos();
                let name = self.ident()?;
                self.want(":")?;
                // `&T` is read as `T`; `&mut T` hands back what the callee wrote.
                let by_ref = self.eat("&") && self.eat_kw(MUT);
                params.push(Param {
                    name,
                    ty: self.ty()?,
                    by_ref,
                    pos,
                });
            }
            if !self.eat(",") {
                self.want(")")?;
                break;
            }
        }
        Ok(params)
    }

    fn ty(&mut self) -> Result<Ty, Error> {
        let t = self.base_ty()?;
        if !self.eat("?") {
            return Ok(t);
        }
        if self.is("?") {
            return self.fail("an optional cannot itself be optional");
        }
        if t == Ty::Any {
            return self.fail("`any` is nil already: it needs no `?`");
        }
        Ok(Ty::Optional(Box::new(t)))
    }

    fn base_ty(&mut self) -> Result<Ty, Error> {
        if self.eat_kw(words::keywords::FN) {
            self.want("(")?;
            let (mut params, mut refs) = (vec![], vec![]);
            while !self.eat(")") {
                refs.push(self.eat("&") && self.eat_kw(MUT));
                params.push(self.ty()?);
                if !self.eat(",") {
                    self.want(")")?;
                    break;
                }
            }
            let ret = if self.eat("->") { self.ty()? } else { Ty::Void };
            return Ok(Ty::Fn(params, Box::new(ret), refs));
        }
        if self.eat("[") {
            let t = self.ty()?;
            self.want("]")?;
            return Ok(Ty::Array(Box::new(t)));
        }
        if self.eat("{") {
            let key = self.ty()?;
            if !matches!(key, Ty::Str | Ty::Int) {
                return self.fail("a map's key is a `str` or an `int`");
            }
            self.want(":")?;
            let value = self.ty()?;
            if matches!(value, Ty::Optional(_)) {
                return self.fail("a map's value is never nil: a missing key is");
            }
            self.want("}")?;
            return Ok(Ty::Map(Box::new(key), Box::new(value)));
        }
        let mut n = self.ident()?;
        // A module's struct: `util::Rect`.
        while self.eat("::") {
            n = format!("{n}::{}", self.ident()?);
        }
        Ok(primitive_type(&n).unwrap_or(Ty::Struct(n)))
    }

    fn block(&mut self) -> Result<Block, Error> {
        self.want("{")?;
        let mut b = Block::default();
        while !self.eat("}") {
            let pos = self.pos();
            let kind = if self.eat_kw(words::general::LET) {
                self.eat_kw(MUT);
                let name = self.ident()?;
                let ty = if self.eat(":") {
                    Some(self.ty()?)
                } else {
                    None
                };
                self.want("=")?;
                let init = self.expr(false)?;
                self.want(";")?;
                StmtKind::Let { name, ty, init }
            } else if self.eat_kw(words::general::WHILE) {
                let cond = self.expr(true)?;
                StmtKind::While {
                    cond,
                    body: self.block()?,
                }
            } else if self.eat_kw(words::general::LOOP) {
                StmtKind::Loop(self.block()?)
            } else if self.eat_kw(words::general::FOR) {
                let var = self.ident()?;
                if !self.eat_kw(words::general::IN) {
                    return self.fail("expected `in`");
                }
                let first = self.expr(true)?;
                if self.eat("..") {
                    let to = self.expr(true)?;
                    StmtKind::ForRange {
                        var,
                        from: first,
                        to,
                        body: self.block()?,
                    }
                } else {
                    StmtKind::ForEach {
                        var,
                        items: first,
                        body: self.block()?,
                    }
                }
            } else if self.eat_kw(words::general::RETURN) {
                let v = if self.is(";") {
                    None
                } else {
                    Some(self.expr(false)?)
                };
                self.want(";")?;
                StmtKind::Return(v)
            } else if self.eat_kw("break") {
                self.want(";")?;
                StmtKind::Break
            } else if self.eat_kw("continue") {
                self.want(";")?;
                StmtKind::Continue
            } else {
                let block_like =
                    self.is_kw(words::keywords::IF) || self.is_kw(words::keywords::MATCH);
                let e = self.expr(false)?;
                let op = match self.peek() {
                    Tok::P("=") => Some(None),
                    Tok::P("+=") => Some(Some(BinOp::Add)),
                    Tok::P("-=") => Some(Some(BinOp::Sub)),
                    Tok::P("*=") => Some(Some(BinOp::Mul)),
                    Tok::P("/=") => Some(Some(BinOp::Div)),
                    Tok::P("%=") => Some(Some(BinOp::Rem)),
                    Tok::P("&=") => Some(Some(BinOp::BitAnd)),
                    Tok::P("|=") => Some(Some(BinOp::BitOr)),
                    Tok::P("^=") => Some(Some(BinOp::BitXor)),
                    Tok::P("<<=") => Some(Some(BinOp::Shl)),
                    Tok::P(">>=") => Some(Some(BinOp::Shr)),
                    _ => None,
                };
                if let Some(op) = op {
                    self.i += 1;
                    let value = self.expr(false)?;
                    self.want(";")?;
                    StmtKind::Assign {
                        target: e,
                        op,
                        value,
                    }
                } else if self.eat(";") || (block_like && !self.is("}")) {
                    StmtKind::Expr(e)
                } else if self.is("}") {
                    b.tail = Some(Box::new(e));
                    continue;
                } else {
                    return self.fail("expected `;`");
                }
            };
            b.stmts.push(Stmt { kind, pos });
        }
        Ok(b)
    }

    fn args(&mut self) -> Result<Vec<Expr>, Error> {
        self.want("(")?;
        let mut v = Vec::new();
        while !self.eat(")") {
            v.push(self.expr(false)?);
            if !self.eat(",") {
                self.want(")")?;
                break;
            }
        }
        Ok(v)
    }

    // `no_struct`: inside a condition `Name {` opens the body, not a struct, as in Rust.
    fn expr(&mut self, no_struct: bool) -> Result<Expr, Error> {
        self.binary(0, no_struct)
    }

    fn binary(&mut self, min: u8, ns: bool) -> Result<Expr, Error> {
        let mut lhs = self.unary(ns)?;
        loop {
            // Rust's order: the bit operators sit between a comparison and `+`.
            let (op, prec) = match self.peek() {
                Tok::P("||") => (BinOp::Or, 1),
                Tok::P("&&") => (BinOp::And, 2),
                Tok::P("==") => (BinOp::Eq, 3),
                Tok::P("!=") => (BinOp::Ne, 3),
                Tok::P("<") => (BinOp::Lt, 3),
                Tok::P("<=") => (BinOp::Le, 3),
                Tok::P(">") => (BinOp::Gt, 3),
                Tok::P(">=") => (BinOp::Ge, 3),
                Tok::P("|") => (BinOp::BitOr, 4),
                Tok::P("^") => (BinOp::BitXor, 5),
                Tok::P("&") => (BinOp::BitAnd, 6),
                Tok::P("<<") => (BinOp::Shl, 7),
                Tok::P(">>") => (BinOp::Shr, 7),
                Tok::P("+") => (BinOp::Add, 8),
                Tok::P("-") => (BinOp::Sub, 8),
                Tok::P("*") => (BinOp::Mul, 9),
                Tok::P("/") => (BinOp::Div, 9),
                Tok::P("%") => (BinOp::Rem, 9),
                _ => break,
            };
            if prec < min {
                break;
            }
            let pos = self.pos();
            self.i += 1;
            let rhs = self.binary(prec + 1, ns)?;
            lhs = Expr {
                kind: ExprKind::Bin(op, Box::new(lhs), Box::new(rhs)),
                pos,
            };
        }
        Ok(lhs)
    }

    fn unary(&mut self, ns: bool) -> Result<Expr, Error> {
        let pos = self.pos();
        // `f(&mut s)`, as Rust writes it: the parameter says how it is passed.
        if self.eat("&") {
            self.eat_kw(MUT);
            return self.unary(ns);
        }
        if self.eat("-") {
            return Ok(Expr {
                kind: ExprKind::Unary(UnOp::Neg, Box::new(self.unary(ns)?)),
                pos,
            });
        }
        if self.eat("!") {
            return Ok(Expr {
                kind: ExprKind::Unary(UnOp::Not, Box::new(self.unary(ns)?)),
                pos,
            });
        }
        if self.eat("~") {
            return Ok(Expr {
                kind: ExprKind::Unary(UnOp::BitNot, Box::new(self.unary(ns)?)),
                pos,
            });
        }
        if self.eat_kw(words::general::AWAIT) {
            return Ok(Expr {
                kind: ExprKind::Await(Box::new(self.unary(ns)?)),
                pos,
            });
        }
        let mut e = self.primary(ns)?;
        loop {
            let pos = self.pos();
            if self.eat("?.") {
                e = self.optional_component_read(e, pos)?;
            } else if self.eat(".") {
                let name = self.ident()?;
                if self.is("(") {
                    let args = self.args()?;
                    e = Expr {
                        kind: ExprKind::Method(Box::new(e), name, args),
                        pos,
                    };
                } else {
                    e = Expr {
                        kind: ExprKind::Field(Box::new(e), name),
                        pos,
                    };
                }
            } else if self.eat("[") {
                let idx = self.expr(false)?;
                self.want("]")?;
                e = Expr {
                    kind: ExprKind::Index(Box::new(e), Box::new(idx)),
                    pos,
                };
            } else if self.eat_kw("as") {
                let t = self.ty()?;
                e = Expr {
                    kind: ExprKind::Cast(Box::new(e), t),
                    pos,
                };
            } else {
                break;
            }
        }
        Ok(e)
    }

    fn optional_component_read(&mut self, receiver: Expr, pos: Pos) -> Result<Expr, Error> {
        let component_pos = self.pos();
        let component = self.ident()?;
        self.want("?.")?;
        let property_pos = self.pos();
        let property = self.ident()?;
        let held = "#optional_node";
        let at = |kind| Expr { kind, pos };
        let node = || Box::new(at(ExprKind::Var(held.into())));
        let valid = at(ExprKind::Method(
            node(),
            words::host_calls::IS_VALID.into(),
            vec![],
        ));
        let present = Expr {
            kind: ExprKind::Method(
                node(),
                words::host_calls::HAS_COMPONENT.into(),
                vec![at(ExprKind::Str(component.clone()))],
            ),
            pos: component_pos,
        };
        let field = Expr {
            kind: ExprKind::Field(Box::new(at(ExprKind::Field(node(), component))), property),
            pos: property_pos,
        };
        let branch = |value| Block {
            tail: Some(Box::new(value)),
            ..Block::default()
        };
        Ok(at(ExprKind::Block(Block {
            stmts: vec![Stmt {
                kind: StmtKind::Let {
                    name: held.into(),
                    ty: Some(Ty::Node),
                    init: receiver,
                },
                pos,
            }],
            tail: Some(Box::new(at(ExprKind::If(
                Box::new(at(ExprKind::Bin(
                    BinOp::And,
                    Box::new(valid),
                    Box::new(present),
                ))),
                branch(field),
                Some(branch(at(ExprKind::Nil))),
            )))),
        })))
    }

    // After the `[`: `[a, b]` or `[value; count]`.
    fn array(&mut self) -> Result<ExprKind, Error> {
        let mut items = Vec::new();
        if !self.eat("]") {
            let first = self.expr(false)?;
            if self.eat(";") {
                let n = self.expr(false)?;
                self.want("]")?;
                return Ok(ExprKind::ArrayRepeat(Box::new(first), Box::new(n)));
            }
            items.push(first);
            while self.eat(",") && !self.is("]") {
                items.push(self.expr(false)?);
            }
            self.want("]")?;
        }
        Ok(ExprKind::ArrayLit(items))
    }

    // `{k: v, ..}`, past its `{`.
    fn map(&mut self) -> Result<ExprKind, Error> {
        let mut entries = Vec::new();
        while !self.eat("}") {
            let key = self.expr(false)?;
            self.want(":")?;
            entries.push((key, self.expr(false)?));
            if !self.eat(",") {
                self.want("}")?;
                break;
            }
        }
        Ok(ExprKind::MapLit(entries))
    }

    fn primary(&mut self, ns: bool) -> Result<Expr, Error> {
        let pos = self.pos();
        let kind = match self.peek().clone() {
            Tok::Int(v) => {
                self.i += 1;
                ExprKind::Int(v)
            }
            Tok::Float(v) => {
                self.i += 1;
                ExprKind::Float(v)
            }
            Tok::Str(s, at) => {
                self.i += 1;
                interpolate(&s, at)?
            }
            Tok::P("(") => {
                self.i += 1;
                let e = self.expr(false)?;
                self.want(")")?;
                return Ok(e);
            }
            Tok::P("[") => {
                self.i += 1;
                self.array()?
            }
            Tok::P("{") if !ns => {
                self.i += 1;
                self.map()?
            }
            Tok::Ident(s) if s == words::keywords::TRUE || s == words::keywords::FALSE => {
                self.i += 1;
                ExprKind::Bool(s == words::keywords::TRUE)
            }
            Tok::Ident(s) if s == words::keywords::SELF => {
                self.i += 1;
                ExprKind::SelfRef
            }
            Tok::Ident(s) if s == words::keywords::NIL => self.nil(),
            Tok::Ident(s) if s == words::keywords::MATCH => {
                self.i += 1;
                self.match_expr()?
            }
            Tok::Ident(s) if s == words::keywords::IF => {
                self.i += 1;
                let cond = self.expr(true)?;
                let then = self.block()?;
                let els = if self.eat_kw(words::general::ELSE) {
                    if self.is_kw(words::keywords::IF) {
                        let inner = self.primary(false)?;
                        Some(Block {
                            stmts: vec![],
                            tail: Some(Box::new(inner)),
                        })
                    } else {
                        Some(self.block()?)
                    }
                } else {
                    None
                };
                ExprKind::If(Box::new(cond), then, els)
            }
            Tok::Ident(s) => {
                self.i += 1;
                let mut s = s;
                while self.eat("::") {
                    s = format!("{s}::{}", self.ident()?);
                }
                let last = s.rsplit("::").next().unwrap_or(&s).to_string();
                if self.is("(") {
                    ExprKind::Call(s, self.args()?)
                } else if !ns
                    && self.is("{")
                    && last.starts_with(|c: char| c.is_ascii_uppercase())
                    && matches!(self.peek_at(1), Tok::Ident(_) | Tok::P("}"))
                {
                    self.i += 1;
                    let mut fields = Vec::new();
                    while !self.eat("}") {
                        let f = self.ident()?;
                        self.want(":")?;
                        fields.push((f, self.expr(false)?));
                        if !self.eat(",") {
                            self.want("}")?;
                            break;
                        }
                    }
                    ExprKind::StructLit(s, fields)
                } else {
                    ExprKind::Var(s)
                }
            }
            _ => return self.fail("expected an expression"),
        };
        Ok(Expr { kind, pos })
    }
}

// "hp {self.hp}" is parts; `{{` and `}}` are literal braces.
fn interpolate(s: &str, at: Pos) -> Result<ExprKind, Error> {
    if !s.contains(['{', '}']) {
        return Ok(ExprKind::Str(s.to_string()));
    }
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '{' if chars.peek().map(|p| p.1) == Some('{') => {
                chars.next();
                text.push('{');
            }
            '}' if chars.peek().map(|p| p.1) == Some('}') => {
                chars.next();
                text.push('}');
            }
            '{' => {
                let close = closing_brace(s, i).ok_or(Error {
                    pos: at,
                    msg: "`{` without `}` in a string".into(),
                })?;
                let inner_at = Pos {
                    line: at.line,
                    col: at.col + i as u32 + 1,
                };
                let mut p = Parser {
                    toks: lex(&s[i + 1..close], inner_at)?,
                    i: 0,
                };
                let e = p.expr(false)?;
                if p.peek() != &Tok::Eof {
                    return p.fail("expected `}` after the value");
                }
                if !text.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut text)));
                }
                parts.push(Part::Value(e));
                while chars.peek().is_some_and(|p| p.0 <= close) {
                    chars.next();
                }
            }
            '}' => return err(at, "`}` without `{` in a string; write `}}`"),
            c => text.push(c),
        }
    }
    if !text.is_empty() {
        parts.push(Part::Text(text));
    }
    // Only escaped braces: a plain string, so it can be a `const`.
    if let [Part::Text(t)] = parts.as_slice() {
        return Ok(ExprKind::Str(t.clone()));
    }
    Ok(ExprKind::Interp(parts))
}
