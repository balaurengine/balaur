//! JSON text written as a value is walked: what `json.encode` answers, keys
//! sorted and the last of a repeated key kept, as a `serde_json` object does.

use std::fmt::Write as _;

use anyhow::{Result, bail};
use balaur_script::{Value, Walk};

/// A list or a map being written.
struct Open {
    map: bool,
    items: usize,
    /// Where its entries start in [`JsonOut::starts`].
    base: usize,
    /// Whether each key came after the one before it, which leaves nothing to sort.
    in_order: bool,
}

#[derive(Default)]
pub(super) struct JsonOut {
    text: String,
    open: Vec<Open>,
    /// Where each entry of every open map starts in the text, and its key's
    /// quoted end: an inner map's above its outer one's.
    starts: Vec<(usize, usize)>,
    refused: Option<String>,
}

impl JsonOut {
    /// What a value about to be written needs before it: a comma after a
    /// list's item.
    fn item(&mut self) {
        if let Some(open) = self.open.last_mut()
            && !open.map
        {
            if open.items > 0 {
                self.text.push(',');
            }
            open.items += 1;
        }
    }

    fn refuse(&mut self, why: String) {
        self.refused.get_or_insert(why);
    }

    /// The text written, or why the value has no JSON form.
    pub(super) fn finish(self) -> Result<String> {
        match self.refused {
            Some(why) => bail!(why),
            None => Ok(self.text),
        }
    }

    fn quoted(&mut self, s: &str) {
        // A string's JSON form never fails to write into a String.
        let _ = serde_json::to_writer(StringWriter(&mut self.text), s);
    }

    /// A map's entries put in key order, the last of a repeated key kept.
    fn sorted(&mut self, base: usize) {
        let end = self.text.len();
        let entries = &self.starts[base..];
        let start = entries.first().map_or(end, |(at, _)| *at);
        let mut pieces: Vec<(String, std::ops::Range<usize>)> = Vec::with_capacity(entries.len());
        for (at, (from, key_end)) in entries.iter().enumerate() {
            let to = entries.get(at + 1).map_or(end, |next| next.0 - 1);
            let key = serde_json::from_str(&self.text[*from..*key_end]).unwrap_or_default();
            pieces.push((key, *from..to));
        }
        // Stable, so of a repeated key the last written stays last.
        pieces.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out = String::with_capacity(end - start);
        let mut first = true;
        for (at, (key, range)) in pieces.iter().enumerate() {
            if pieces.get(at + 1).is_some_and(|next| next.0 == *key) {
                continue;
            }
            if !first {
                out.push(',');
            }
            first = false;
            out.push_str(&self.text[range.clone()]);
        }
        self.text.truncate(start);
        self.text.push_str(&out);
    }
}

struct StringWriter<'a>(&'a mut String);

impl std::io::Write for StringWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // serde_json writes whole UTF-8 sequences.
        self.0
            .push_str(std::str::from_utf8(buf).map_err(std::io::Error::other)?);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Walk for JsonOut {
    fn nil(&mut self) {
        self.item();
        self.text.push_str("null");
    }
    fn flag(&mut self, b: bool) {
        self.item();
        self.text.push_str(if b { "true" } else { "false" });
    }
    fn int(&mut self, n: i64) {
        self.item();
        let _ = write!(self.text, "{n}");
    }
    fn num(&mut self, x: f64) {
        self.item();
        if x.is_finite() {
            let _ = serde_json::to_writer(StringWriter(&mut self.text), &x);
        } else {
            self.refuse(format!("{x} has no JSON representation"));
        }
    }
    fn node(&mut self, _: u64) {
        self.item();
        self.refuse(super::json::NODE_REFUSED.into());
    }
    fn text(&mut self, s: &str) {
        self.item();
        self.quoted(s);
    }
    fn bytes(&mut self, _: &[u8]) {
        self.item();
        self.refuse(super::json::BYTES_REFUSED.into());
    }
    fn other(&mut self, _: &Value) {
        self.item();
        self.refuse(super::json::SEVERAL_REFUSED.into());
    }
    fn list(&mut self) {
        self.item();
        self.text.push('[');
        self.open.push(Open {
            map: false,
            items: 0,
            base: self.starts.len(),
            in_order: true,
        });
    }
    fn map(&mut self) {
        self.item();
        self.text.push('{');
        self.open.push(Open {
            map: true,
            items: 0,
            base: self.starts.len(),
            in_order: true,
        });
    }
    fn key(&mut self, key: &str) {
        let Some(open) = self.open.last_mut() else {
            return;
        };
        if open.items > 0 {
            self.text.push(',');
        }
        open.items += 1;
        let start = self.text.len();
        // A string's JSON form never fails to write into a String.
        let _ = serde_json::to_writer(StringWriter(&mut self.text), key);
        let end = self.text.len();
        // Inside its quotes a key is its own bytes unless it holds an escape.
        let inner = |(from, to): (usize, usize)| &self.text[from + 1..to - 1];
        let written = inner((start, end));
        if let Some(last) = self.starts.get(open.base..).and_then(<[_]>::last)
            && (written.contains('\\') || inner(*last).contains('\\') || inner(*last) >= written)
        {
            open.in_order = false;
        }
        self.starts.push((start, end));
        self.text.push(':');
    }
    fn end(&mut self) {
        let Some(open) = self.open.pop() else {
            return;
        };
        if !open.map {
            self.text.push(']');
            return;
        }
        if !open.in_order {
            self.sorted(open.base);
        }
        self.starts.truncate(open.base);
        self.text.push('}');
    }
}
