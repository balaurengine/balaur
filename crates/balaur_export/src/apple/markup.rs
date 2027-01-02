//! The plist text an Apple bundle's files are written in: a document, and the
//! keys, strings, arrays and values that go in one.

use std::fmt::Write as _;

use super::PlistValue;
use crate::plist::escape;

/// A plist array of strings, on one line.
pub(super) fn string_array(items: &[impl AsRef<str>]) -> String {
    let mut out = String::from("<array>");
    for item in items {
        let _ = write!(out, "<string>{}</string>", escape(item.as_ref()));
    }
    out.push_str("</array>");
    out
}

/// `key` and an array of strings, on one line.
pub(super) fn array_key(body: &mut String, key: &str, items: &[impl AsRef<str>]) {
    let _ = writeln!(body, "  <key>{key}</key>{}", string_array(items));
}

pub(super) fn string_key(body: &mut String, key: &str, value: &str) {
    let _ = writeln!(body, "  <key>{key}</key><string>{}</string>", escape(value));
}

pub(super) fn plist_document(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN"
  "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
{body}</dict>
</plist>
"#
    )
}

pub(super) fn plist_value(value: &PlistValue, depth: usize) -> String {
    let pad = "  ".repeat(depth);
    match value {
        PlistValue::Bool(true) => "<true/>".into(),
        PlistValue::Bool(false) => "<false/>".into(),
        PlistValue::Int(n) => format!("<integer>{n}</integer>"),
        PlistValue::Float(n) => format!("<real>{n}</real>"),
        PlistValue::Str(s) => format!("<string>{}</string>", escape(s)),
        PlistValue::List(items) => {
            let mut out = String::from("<array>\n");
            for item in items {
                let _ = writeln!(out, "{pad}  {}", plist_value(item, depth + 1));
            }
            out.push_str(&pad);
            out.push_str("</array>");
            out
        }
    }
}
