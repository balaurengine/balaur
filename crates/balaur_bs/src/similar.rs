//! Each function of a file as a shape: its tokens with every name and value
//! blanked, for finding the functions a project writes twice.
//!
//! Read from the file's tokens, not its build, so a file that does not
//! compile still has its functions. The shape starts after the function's
//! name and runs through its body; `fn` with no body has none.

use std::hash::{Hash, Hasher};

use crate::Error;
use crate::analysis::KEYWORDS;
use crate::ast::Pos;
use crate::parse::{self, PUNCT, Tok};
use crate::vocabulary::words::keywords;

/// A token as a shape sees it: any name, any value, or one of the
/// language's words and signs, each a small number.
pub type Token = u8;

/// Any name that is not a keyword.
pub const NAME: Token = 0;
/// Any number or string.
pub const VALUE: Token = 1;

const OPEN: &str = "{";
const CLOSE: &str = "}";
const END: &str = ";";
const OPEN_ROUND: &str = "(";
const CLOSE_ROUND: &str = ")";
const OPEN_SQUARE: &str = "[";
const CLOSE_SQUARE: &str = "]";

// Every keyword and sign has a token of its own, after the two blanks.
const _: () = assert!(2 + PUNCT.len() + KEYWORDS.len() < Token::MAX as usize);

/// One function with a body.
#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    /// Where its `fn` is written.
    pub pos: Pos,
    /// Its tokens after the name, names and values blanked.
    pub shape: Vec<Token>,
    /// A hash of the same tokens as written: two functions word for word
    /// alike have the same one.
    pub words: u64,
    /// Its body is one statement over and over, a list rather than steps:
    /// two or more top-level statements, each the same shape.
    pub list: bool,
}

/// Every function with a body in `src`, in the order written.
///
/// # Errors
/// A file that does not lex.
pub fn functions(src: &str) -> Result<Vec<Function>, Error> {
    let toks = parse::lex(src, Pos { line: 1, col: 1 })?;
    let toks = &toks[..toks.len() - 1];
    let mut out = vec![];
    let mut i = 0;
    while i < toks.len() {
        let (Tok::Ident(word), pos) = &toks[i] else {
            i += 1;
            continue;
        };
        let Some((Tok::Ident(name), _)) = toks.get(i + 1).filter(|_| word == keywords::FN) else {
            i += 1;
            continue;
        };
        let Some(open) = toks[i..]
            .iter()
            .position(|(t, _)| *t == Tok::P(OPEN) || *t == Tok::P(END))
            .map(|at| i + at)
        else {
            break;
        };
        if toks[open].0 == Tok::P(END) {
            i = open + 1;
            continue;
        }
        let mut depth = 0usize;
        let mut close = open;
        while close < toks.len() {
            match toks[close].0 {
                Tok::P(OPEN) => depth += 1,
                Tok::P(CLOSE) => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            close += 1;
        }
        let body = &toks[i + 2..close];
        let mut hasher = rustc_hash::FxHasher::default();
        for (tok, _) in body {
            written(tok, &mut hasher);
        }
        out.push(Function {
            name: name.clone(),
            pos: *pos,
            shape: body.iter().map(|(tok, _)| blank(tok)).collect(),
            words: hasher.finish(),
            list: is_list(&toks[open + 1..close]),
        });
        i = close + 1;
    }
    Ok(out)
}

/// Whether `body`, a block's tokens inside its braces, is two or more
/// statements of one shape.
fn is_list(body: &[(Tok, Pos)]) -> bool {
    let mut statements: Vec<Vec<Token>> = vec![vec![]];
    let mut depth = 0usize;
    for (tok, _) in body {
        match tok {
            Tok::P(OPEN_ROUND | OPEN_SQUARE | OPEN) => depth += 1,
            Tok::P(CLOSE_ROUND | CLOSE_SQUARE | CLOSE) => depth = depth.saturating_sub(1),
            Tok::P(END) if depth == 0 => {
                statements.push(vec![]);
                continue;
            }
            _ => {}
        }
        if let Some(last) = statements.last_mut() {
            last.push(blank(tok));
        }
    }
    statements.retain(|s| !s.is_empty());
    statements.len() >= 2 && statements.iter().all(|s| *s == statements[0])
}

fn blank(tok: &Tok) -> Token {
    let at = |n: usize| Token::try_from(n).unwrap_or(Token::MAX);
    match tok {
        Tok::Ident(word) => KEYWORDS
            .iter()
            .position(|k| k == word)
            .map(|k| at(2 + PUNCT.len() + k))
            .or_else(|| (word == keywords::NIL).then(|| at(2 + PUNCT.len() + KEYWORDS.len())))
            .unwrap_or(NAME),
        Tok::Int(_) | Tok::Float(_) | Tok::Str(..) => VALUE,
        Tok::P(sign) => PUNCT
            .iter()
            .position(|p| p == sign)
            .map_or(NAME, |p| at(2 + p)),
        Tok::Eof => NAME,
    }
}

fn written(tok: &Tok, hasher: &mut impl Hasher) {
    std::mem::discriminant(tok).hash(hasher);
    match tok {
        Tok::Ident(text) | Tok::Str(text, _) => text.hash(hasher),
        Tok::Int(n) => n.hash(hasher),
        Tok::Float(n) => n.to_bits().hash(hasher),
        Tok::P(sign) => sign.hash(hasher),
        Tok::Eof => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{NAME, VALUE, functions};

    #[test]
    fn a_function_s_shape_blanks_names_and_values_and_keeps_words_and_signs() {
        let src = "extern fn ping();\npub fn add(a: int) -> int {\n    if a > 2 { a } else { \"x\".len() }\n}\n";
        let found = functions(src).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "add");
        assert_eq!(found[0].pos.line, 2);
        let shape = &found[0].shape;
        assert_eq!(shape[1], NAME);
        assert!(shape.contains(&VALUE));
        let names: usize = shape.iter().map(|&t| usize::from(t == NAME)).sum();
        assert_eq!(names, 6);
    }

    #[test]
    fn two_functions_differing_only_in_names_share_a_shape_and_not_their_words() {
        let one = &functions("fn a(x: int) -> int { x + 1 }").unwrap()[0];
        let two = &functions("fn b(y: int) -> int { y + 2 }").unwrap()[0];
        let three = &functions("fn c(x: int) -> int { x + 1 }").unwrap()[0];
        assert_eq!(one.shape, two.shape);
        assert_ne!(one.words, two.words);
        assert_eq!(one.words, three.words);
    }

    #[test]
    fn a_body_of_one_statement_repeated_is_a_list() {
        let list = &functions("fn a(n: Node) { f(n, x::A, g(1)); f(n, y::B, g(2)); }").unwrap()[0];
        let steps = &functions("fn b(n: Node) { f(n, x::A); f(n, y::B); n.go(); }").unwrap()[0];
        let one = &functions("fn c(n: Node) { f(n, x::A); }").unwrap()[0];
        assert!(list.list);
        assert!(!steps.list);
        assert!(!one.list);
    }

    #[test]
    fn methods_inside_an_impl_are_each_a_function() {
        let src =
            "impl Door {\n    pub fn open() { self.n = 1; }\n    fn shut() { self.n = 0; }\n}\n";
        let names: Vec<_> = functions(src)
            .unwrap()
            .into_iter()
            .map(|f| f.name)
            .collect();
        assert_eq!(names, ["open", "shut"]);
    }
}
