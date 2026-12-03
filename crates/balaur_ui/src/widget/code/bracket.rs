use super::Syntax;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Quotes {
    None,
    SingleLine,
    Multiline,
    Interpolated,
}

#[derive(Default)]
pub(in crate::widget) struct BracketPairs(Vec<(usize, usize)>);

impl BracketPairs {
    pub(in crate::widget) fn scan(text: &str, syntax: &Syntax) -> Self {
        let text = text.as_bytes();
        let line_comment = syntax.line_comment.as_bytes();
        let mut pairs = Vec::new();
        let mut open = Vec::new();
        let mut byte = 0;
        while let Some(&symbol) = text.get(byte) {
            let rest = &text[byte..];
            if !line_comment.is_empty() && rest.starts_with(line_comment) {
                byte += rest
                    .iter()
                    .position(|&ch| ch == b'\n')
                    .unwrap_or(rest.len());
                continue;
            }
            if syntax.block_comments && rest.starts_with(b"/*") {
                byte += block_comment_len(rest);
                continue;
            }
            let closing = match symbol {
                b'(' => Some(b')'),
                b'[' => Some(b']'),
                b'{' => Some(b'}'),
                b'"' | b'\'' if syntax.quotes != Quotes::None => {
                    byte += quoted_len(rest, syntax.quotes);
                    continue;
                }
                b')' | b']' | b'}' => {
                    match open.pop() {
                        Some((index, expected)) if expected == symbol => {
                            let (start, _) = pairs[index];
                            pairs[index] = (start, byte);
                            pairs.push((byte, start));
                        }
                        _ => open.clear(),
                    }
                    None
                }
                _ => None,
            };
            if let Some(closing) = closing {
                open.push((pairs.len(), closing));
                // Reserve its sorted position before the closing bracket is known.
                pairs.push((byte, byte));
            }
            byte += 1;
        }
        pairs.retain(|&(start, end)| start != end);
        Self(pairs)
    }

    pub(in crate::widget) fn at(&self, caret: usize) -> Option<[usize; 2]> {
        let pair = |byte| {
            let index = self
                .0
                .binary_search_by_key(&byte, |&(start, _)| start)
                .ok()?;
            let (start, end) = self.0[index];
            Some([start, end])
        };
        pair(caret).or_else(|| caret.checked_sub(1).and_then(pair))
    }
}

fn block_comment_len(text: &[u8]) -> usize {
    let mut depth = 1;
    let mut byte = 2;
    while byte < text.len() && depth > 0 {
        match &text[byte..] {
            [b'/', b'*', ..] => depth += 1,
            [b'*', b'/', ..] => depth -= 1,
            _ => {
                byte += 1;
                continue;
            }
        }
        byte += 2;
    }
    byte
}

fn quoted_len(text: &[u8], quotes: Quotes) -> usize {
    let quote = text[0];
    let triple = [quote; 3];
    let multiline = quotes == Quotes::Multiline && text.starts_with(&triple);
    let interpolated = quotes == Quotes::Interpolated && quote == b'"';
    let mut depth = 0;
    let mut byte = if multiline { 3 } else { 1 };
    while let Some(&ch) = text.get(byte) {
        match ch {
            b'\n' if !multiline => break,
            b'\\' if interpolated && text[byte..].starts_with(b"\\u{") => {
                byte += text[byte..]
                    .iter()
                    .position(|&ch| matches!(ch, b'}' | b'\n' | b'"'))
                    .map_or(text.len() - byte, |end| {
                        end + usize::from(text[byte + end] == b'}')
                    });
            }
            b'\\' if quote == b'"' && text.get(byte + 1).is_some_and(|&next| next != b'\n') => {
                byte += 2;
            }
            b'{' if interpolated && depth == 0 && text.get(byte + 1) == Some(&b'{') => byte += 2,
            b'{' if interpolated => {
                depth += 1;
                byte += 1;
            }
            b'}' if depth > 0 => {
                depth -= 1;
                byte += 1;
            }
            b'"' if depth > 0 => byte += quoted_len(&text[byte..], Quotes::SingleLine),
            ch if ch == quote && !multiline => return byte + 1,
            ch if ch == quote && text[byte..].starts_with(&triple) => {
                let run = text[byte..].iter().take_while(|&&ch| ch == quote).count();
                return byte + run.min(5);
            }
            _ => byte += 1,
        }
    }
    byte
}

#[cfg(test)]
mod tests {
    use super::super::{BS, TEXT, TOML, WESL};
    use super::*;

    #[test]
    fn a_caret_on_either_edge_of_a_bracket_finds_its_nested_pair() {
        let pairs = BracketPairs::scan("é{\n [()]\n}", &TEXT);
        assert_eq!(pairs.at(2), Some([2, 10]));
        assert_eq!(pairs.at(3), Some([2, 10]));
        assert_eq!(pairs.at(6), Some([6, 7]));
        assert_eq!(pairs.at(7), Some([7, 6]));
        assert_eq!(pairs.at(11), Some([10, 2]));
        assert_eq!(pairs.at(4), None);
    }

    #[test]
    fn crossing_brackets_do_not_match() {
        let pairs = BracketPairs::scan("([)] {}", &TEXT);
        assert_eq!(pairs.at(0), None);
        assert_eq!(pairs.at(4), None);
        assert_eq!(pairs.at(5), Some([5, 6]));
    }

    #[test]
    fn quoted_and_commented_brackets_do_not_match_in_code() {
        for (text, syntax) in [
            (r#"{ "\"}" // ]"#, &BS),
            (r#"{ "{read("}")} \u{1f}" // ]"#, &BS),
            ("{ /* [ /* ( */ ) ] */", &WESL),
            ("{ value = '''\n}\n''' # ]", &TOML),
        ] {
            let text = format!("{text}\n}}");
            let pairs = BracketPairs::scan(&text, syntax);
            assert_eq!(pairs.0.len(), 2, "{text}");
            assert_eq!(pairs.at(0), Some([0, text.len() - 1]), "{text}");
        }
    }
}
