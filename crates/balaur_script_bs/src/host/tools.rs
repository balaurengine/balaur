// The editor's tooling on a `.bs` buffer, read against the engine's API.

use super::{BsHost, key_of};
use balaur_bs::Options;
use balaur_bs::analysis::{Analysis, Kind, analyze_in};
use balaur_script::{Diagnostic, Item, LanguageTools, Location, Symbol};
use std::sync::Arc;

const WARNING: &str = "warning";
const ERROR: &str = "error";

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Field => "field",
        Kind::Method => "method",
        Kind::Function => "function",
        Kind::Variable => "variable",
        Kind::Struct => "struct",
        Kind::Module => "module",
        Kind::Property => "property",
        Kind::Keyword => "keyword",
        Kind::Constant => "constant",
        Kind::Event => "event",
    }
}

fn at(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl BsHost {
    /// The files `source`, the script at `rel`, links in, near or far, by
    /// key: every module linked whole into one program, as an export links
    /// it.
    ///
    /// # Errors
    /// A file that does not parse, a `use` that finds no file, or one file
    /// that names two modules alike.
    pub fn linked(&self, rel: &str, source: &str) -> Result<Vec<String>, balaur_bs::Error> {
        let options = Options {
            modules: Some(self.modules()),
            path: key_of(rel),
            ..Options::default()
        };
        balaur_bs::uses(source, &options)
    }

    /// What the file's own functions should say otherwise, though they compile.
    pub fn lints(&self, rel: &str, source: &str) -> Vec<balaur_bs::Error> {
        balaur_bs::lints(source, &self.check_options(&key_of(rel)))
    }

    /// The enabled rules for operations that can fail at runtime.
    pub fn script_lints(
        &self,
        rel: &str,
        source: &str,
        rules: &[String],
    ) -> Vec<balaur_bs::ScriptLint> {
        if rules.is_empty() {
            return vec![];
        }
        let key = key_of(rel);
        let options = Options {
            scenes: self.bound_scenes(&key),
            ..self.check_options(&key)
        };
        balaur_bs::script_lints(source, &options, rules)
    }

    fn script_lint_rules(&self, path: &str) -> Vec<String> {
        let path = self.inner.root.join(path);
        let root = balaur_core::file_api::project_roots(&self.inner.engine)
            .into_iter()
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.components().count())
            .unwrap_or_else(|| self.inner.root.clone());
        balaur_core::files::backend(&self.inner.engine)
            .read(&root.join("project.toml"))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| balaur_core::project::ProjectManifest::parse(&text).ok())
            .map_or_else(Vec::new, |manifest| manifest.check.script_lints)
    }

    /// What the file declares, calls and spells by name, for a checker of
    /// the events a project hears; `None` when it does not parse or link.
    pub fn names(&self, rel: &str, source: &str) -> Option<crate::Names> {
        balaur_bs::names(source, &self.check_options(&key_of(rel))).ok()
    }

    // The buffer as the file at `path`, its `use`s found from there: a file
    // that is not the editor's is offered none of the editor's functions.
    fn analysis(&self, path: &str, source: &str) -> Analysis {
        let key = key_of(path);
        let mut api = self.api();
        if !self.editors(&key) {
            // copy: the shared API keeps the editor's functions for the editor's files.
            Arc::make_mut(&mut api)
                .functions
                .retain(|function| !function.editor);
        }
        analyze_in(source, &api, Some(self.modules()), &key)
    }
}

impl LanguageTools for BsHost {
    fn check(&self, path: &str, source: &str) -> Vec<Diagnostic> {
        let (compiles, found) = match self.diagnose(path, source) {
            Ok(lints) => (true, lints),
            Err(errors) => (false, errors),
        };
        let severity = if compiles { WARNING } else { ERROR };
        let mut findings: Vec<_> = found
            .into_iter()
            .map(|e| Diagnostic {
                line: e.pos.line as usize,
                column: e.pos.col as usize,
                severity,
                code: None,
                message: e.msg,
            })
            .collect();
        if compiles {
            let rules = self.script_lint_rules(path);
            findings.extend(
                self.script_lints(path, source, &rules)
                    .into_iter()
                    .map(|one| Diagnostic {
                        line: one.pos.line as usize,
                        column: one.pos.col as usize,
                        severity: if one.error { ERROR } else { WARNING },
                        code: Some(one.code),
                        message: one.detail(),
                    }),
            );
        }
        findings
    }

    fn complete(&self, path: &str, source: &str, line: usize, column: usize) -> Vec<Item> {
        self.analysis(path, source)
            .complete(at(line), at(column))
            .into_iter()
            .map(|c| Item {
                doc: crate::api::doc_of(&self.inner.registry, &c.key).to_string(),
                label: c.label,
                kind: kind_name(c.kind),
                detail: c.detail,
            })
            .collect()
    }

    fn hover(&self, path: &str, source: &str, line: usize, column: usize) -> Option<String> {
        self.analysis(path, source).hover(at(line), at(column))
    }

    fn definition(&self, path: &str, source: &str, line: usize, column: usize) -> Option<Location> {
        let p = self
            .analysis(path, source)
            .definition(at(line), at(column))?;
        Some(Location {
            file: key_of(path),
            line: p.line as usize,
            column: p.col as usize,
        })
    }

    fn symbols(&self, path: &str, source: &str) -> Vec<Symbol> {
        self.analysis(path, source)
            .symbols()
            .into_iter()
            .map(|s| Symbol {
                name: s.name,
                kind: kind_name(s.kind),
                detail: s.detail,
                line: s.pos.line as usize,
                column: s.pos.col as usize,
            })
            .collect()
    }

    fn signature(
        &self,
        path: &str,
        source: &str,
        line: usize,
        column: usize,
    ) -> Option<(String, usize)> {
        self.analysis(path, source).signature(at(line), at(column))
    }

    fn references(&self, path: &str, source: &str, name: &str) -> Vec<Location> {
        self.analysis(path, source)
            .references(name)
            .into_iter()
            .map(|p| Location {
                file: key_of(path),
                line: p.line as usize,
                column: p.col as usize,
            })
            .collect()
    }

    fn rename(&self, path: &str, source: &str, from: &str, to: &str) -> Option<String> {
        self.analysis(path, source).rename(from, to)
    }

    fn format(&self, path: &str, source: &str) -> Option<String> {
        Some(self.analysis(path, source).format())
    }
}
