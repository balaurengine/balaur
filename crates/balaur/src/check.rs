//! `balaur check`: what a project's scenes refuse, each script's errors and
//! lints compiled through a booted host, and the names its events go by.

#[cfg(all(not(feature = "bs-backend"), feature = "compile"))]
use crate::NoScripts;
#[cfg(feature = "compile")]
use crate::{ExtraPlugins, Result, text_of, with_host};
#[cfg(all(feature = "bs-backend", feature = "compile"))]
use crate::{event_map, event_names, node_paths};

#[cfg(feature = "compile")]
const ERROR: &str = "error";
#[cfg(feature = "compile")]
const WARNING: &str = "warning";

/// One problem `balaur check` reports: where it is, and what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Project-relative.
    pub file: String,
    /// From 1; 0 for a problem with the whole file.
    pub line: usize,
    pub column: usize,
    /// `"error"` or `"warning"`.
    pub severity: &'static str,
    pub code: Option<&'static str>,
    pub definite_script_trap: bool,
    pub message: String,
}

#[cfg(feature = "compile")]
impl Finding {
    pub(crate) fn error(file: &str, line: usize, column: usize, message: String) -> Self {
        Finding {
            file: file.to_string(),
            line,
            column,
            severity: ERROR,
            code: None,
            definite_script_trap: false,
            message,
        }
    }

    #[cfg_attr(
        not(feature = "bs-backend"),
        allow(dead_code, reason = "only a Balaur Script build lints scripts")
    )]
    pub(crate) fn warning(file: &str, line: usize, column: usize, message: String) -> Self {
        Finding {
            severity: WARNING,
            ..Finding::error(file, line, column, message)
        }
    }
}

/// Every finding in a project: what each scene refuses as the loader builds
/// it, each script a scene attaches, compiled through a booted host, every
/// other script `[application] ignore` keeps, and each name that hears or
/// sends an event nothing announces. No script runs.
///
/// The unit a check compiles is the script a scene names: a file it `use`s
/// is compiled with it, and its errors arrive through that script, as does
/// one that `[application] ignore` leaves out of an export. A file no scene
/// reaches, an addon's or an editor plugin among them, is compiled as the
/// module it is, and answers for itself.
///
/// # Errors
/// If the project will not boot.
#[cfg(feature = "compile")]
pub fn check_project(project_root: &std::path::Path) -> Result<Vec<Finding>> {
    check_project_using(project_root, &mut [])
}

/// [`check_project`], with the caller's own modules registered first.
///
/// # Errors
/// If the project will not boot.
#[cfg(feature = "compile")]
pub fn check_project_using(
    project_root: &std::path::Path,
    extra: ExtraPlugins<'_>,
) -> Result<Vec<Finding>> {
    check_project_with_options(project_root, extra, CheckOptions::default())
}

#[cfg(feature = "compile")]
#[derive(Clone, Copy, Default)]
pub struct CheckOptions {
    pub audit_scripts: bool,
}

/// Check a project, optionally reporting every script lint rule.
///
/// # Errors
/// If the project will not boot.
#[cfg(feature = "compile")]
pub fn check_project_with_options(
    project_root: &std::path::Path,
    extra: ExtraPlugins<'_>,
    options: CheckOptions,
) -> Result<Vec<Finding>> {
    use balaur_script::ScriptCompiler as _;
    with_host(project_root, extra, |engine, host| {
        let manifest = text_of(&project_root.join("project.toml"));
        let ignored = manifest
            .as_deref()
            .map(balaur_core::ignore::from_manifest_every_target)
            .unwrap_or_default();
        let mut found = scene_problems(engine, project_root, &ignored);
        let rules = script_lint_rules(manifest.as_deref(), options, &mut found);
        // Scenes are read only for a project that asks for the rule: an
        // audit's every-rule pass covers scripts, which have a baseline.
        #[cfg(feature = "bs-backend")]
        if asks_for(manifest.as_deref(), balaur_script_bs::PLAIN_NODE_PATH) {
            found.extend(node_paths::scene_findings(engine, host, project_root));
        }
        let mut linted = std::collections::BTreeSet::new();
        for rel in scene_scripts(project_root) {
            let Some(source) = text_of(&project_root.join(&rel)) else {
                found.push(Finding::error(
                    &rel,
                    0,
                    0,
                    format!("script {rel} does not exist"),
                ));
                continue;
            };
            let errors = check_script(host, &rel, &source);
            let used = linked(host, &rel, &source, errors.is_empty(), &mut found);
            found.extend(errors);
            found.extend(ignored_uses(host, &ignored, &rel, &source));
            // Each file once, however many scripts link it. One from outside
            // the project, a dependency's, is not this project's to reword.
            for file in std::iter::once(rel.clone()).chain(used) {
                if linted.insert(file.clone())
                    && let Some(text) = text_of(&project_root.join(&file))
                {
                    found.extend(lint_script(host, &file, &text, &rules));
                }
            }
        }
        // What no scene reached, each file once, and each file those use.
        let mut waiting = project_scripts(host.extensions(), project_root, &ignored);
        while let Some(rel) = waiting.pop() {
            if linted.insert(rel.clone())
                && let Some(source) = text_of(&project_root.join(&rel))
            {
                let errors = check_module(host, &rel, &source);
                let used = linked(host, &rel, &source, errors.is_empty(), &mut found);
                found.extend(errors);
                found.extend(lint_script(host, &rel, &source, &rules));
                waiting.extend(used);
            }
        }
        found.extend(name_findings(engine, host, project_root, &linted));
        found.extend(similar_findings(host, project_root, &ignored));
        Ok(found)
    })
}

/// Whether the project's `[check] script_lints` names `rule`.
#[cfg(all(feature = "compile", feature = "bs-backend"))]
fn asks_for(manifest: Option<&str>, rule: &str) -> bool {
    manifest
        .and_then(|text| balaur_core::project::ProjectManifest::parse(text).ok())
        .is_some_and(|manifest| manifest.check.script_lints.iter().any(|one| one == rule))
}

#[cfg(feature = "compile")]
fn script_lint_rules(
    manifest: Option<&str>,
    options: CheckOptions,
    found: &mut Vec<Finding>,
) -> Vec<String> {
    #[cfg(feature = "bs-backend")]
    let known = balaur_script_bs::SCRIPT_LINT_RULES;
    #[cfg(not(feature = "bs-backend"))]
    let known: &[&str] = &[];
    let configured = manifest
        .and_then(|text| balaur_core::project::ProjectManifest::parse(text).ok())
        .map_or_else(Vec::new, |manifest| manifest.check.script_lints);
    for rule in &configured {
        if !known.contains(&rule.as_str()) {
            found.push(Finding::error(
                "project.toml",
                0,
                0,
                format!("unknown script lint rule `{rule}`"),
            ));
        }
    }
    if options.audit_scripts {
        // Every trap rule; a convention (`plain-node-path`) only where the
        // project names it.
        #[cfg(feature = "bs-backend")]
        let convention = balaur_script_bs::PLAIN_NODE_PATH;
        #[cfg(not(feature = "bs-backend"))]
        let convention = "";
        known
            .iter()
            .copied()
            .filter(|rule| *rule != convention || configured.iter().any(|one| one == rule))
            .map(str::to_owned)
            .collect()
    } else {
        configured
    }
}

/// A handler, a listener or a row naming an event nothing announces, an
/// `emit` its script does not declare, and a `pub` item nothing names, over
/// the scripts `checked` and every scene: each a warning on the line that
/// spells the name.
#[cfg(all(feature = "bs-backend", feature = "compile"))]
fn name_findings(
    engine: &balaur_core::Engine,
    host: &balaur_script_bs::BsHost,
    project_root: &std::path::Path,
    checked: &std::collections::BTreeSet<String>,
) -> Vec<Finding> {
    let mut found = event_map::build(engine, host, project_root, Some(checked)).findings;
    found.extend(event_names::unused_exports(
        engine,
        host,
        project_root,
        checked,
    ));
    found
}

#[cfg(all(not(feature = "bs-backend"), feature = "compile"))]
fn name_findings(
    _: &balaur_core::Engine,
    host: &NoScripts,
    _: &std::path::Path,
    _: &std::collections::BTreeSet<String>,
) -> Vec<Finding> {
    match *host {}
}

/// What the project writes twice: its scripts' functions, its scenes'
/// subtrees and its animation clips, over what `ignore` keeps and no
/// library's own.
#[cfg(all(feature = "bs-backend", feature = "compile"))]
fn similar_findings(
    host: &balaur_script_bs::BsHost,
    project_root: &std::path::Path,
    ignored: &[String],
) -> Vec<Finding> {
    use balaur_script::ScriptCompiler as _;
    let toml = crate::event_names::TOML;
    let mut extensions = host.extensions().to_vec();
    extensions.push(toml);
    let mut files = project_scripts(&extensions, project_root, ignored);
    files.retain(|rel| !crate::event_map::library(rel));
    files.sort();
    let (data, scripts): (Vec<_>, Vec<_>) = files
        .into_iter()
        .filter_map(|rel| Some((text_of(&project_root.join(&rel))?, rel)))
        .map(|(text, rel)| (rel, text))
        .partition(|(rel, _)| rel.ends_with(&format!(".{toml}")));
    crate::similar::findings(&scripts, &data)
}

#[cfg(all(not(feature = "bs-backend"), feature = "compile"))]
fn similar_findings(host: &NoScripts, _: &std::path::Path, _: &[String]) -> Vec<Finding> {
    match *host {}
}

/// What the loader refuses in each scene file of the project, as it would
/// when a run built the scene, by file and line. A prefab's own are met once
/// per scene that instances it and kept once. A scene `ignore` leaves out is
/// not the game's (a scratch folder, a tool's output), as its scripts are not.
#[cfg(feature = "compile")]
fn scene_problems(
    engine: &balaur_core::Engine,
    project_root: &std::path::Path,
    ignored: &[String],
) -> Vec<Finding> {
    let mut found: Vec<Finding> = Vec::new();
    for scene in balaur_core::attachments::scene_files(project_root) {
        if balaur_core::ignore::ignored(ignored, &scene) {
            continue;
        }
        for one in balaur_core::project::problems(engine, &scene) {
            // A parse error ends in a newline of its own.
            let message = one.message.trim_end().to_string();
            let finding = Finding {
                severity: if one.warning { WARNING } else { ERROR },
                ..Finding::error(&one.file, one.line, one.column, message)
            };
            if !found.contains(&finding) {
                found.push(finding);
            }
        }
    }
    found.sort_by(|a, b| (&a.file, a.line, a.column).cmp(&(&b.file, b.line, b.column)));
    found
}

/// Every script of the project that `ignore` keeps, by its path from the root,
/// last first. A folder holding a manifest is another project's, and `deps/`
/// holds dependencies, which answer for themselves.
#[cfg(feature = "compile")]
fn project_scripts(
    extensions: &[&str],
    project_root: &std::path::Path,
    ignored: &[String],
) -> Vec<String> {
    let fs = balaur_core::files::default_backend();
    let mut out = Vec::new();
    let mut dirs = vec![String::new()];
    while let Some(dir) = dirs.pop() {
        for (name, is_dir) in fs.list(&project_root.join(&dir)) {
            let rel = if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            let skipped = name.starts_with('.')
                || rel == balaur_core::dependencies::DIR
                || balaur_core::ignore::ignored(ignored, &rel);
            if skipped {
                continue;
            }
            let path = project_root.join(&rel);
            if is_dir {
                if fs.read(&path.join(balaur_core::project::MANIFEST)).is_err() {
                    dirs.push(rel);
                }
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| extensions.contains(&e))
            {
                out.push(rel);
            }
        }
    }
    out.sort_by(|a, b| b.cmp(a));
    out
}

/// Each file the script at `rel` links in that `[application] ignore` leaves
/// out of an export: it compiles here, beside the module on disk, and the
/// export refuses it ([`balaur_project::packing::build_with`]).
#[cfg(feature = "compile")]
fn ignored_uses(
    host: &dyn balaur_script::ScriptCompiler,
    ignored: &[String],
    rel: &str,
    source: &str,
) -> Vec<Finding> {
    // A script ignored itself does not ship; one that does not link already
    // has its error.
    if ignored.is_empty() || balaur_core::ignore::ignored(ignored, rel) {
        return Vec::new();
    }
    let files = host.uses(rel, source).unwrap_or_default();
    files
        .iter()
        .filter_map(|file| {
            let pattern = balaur_core::ignore::matching(ignored, file)?;
            let message =
                format!("uses {file}, which an `ignore` leaves out of an export (\"{pattern}\")");
            Some(Finding::error(rel, 0, 0, message))
        })
        .collect()
}

#[cfg(all(feature = "bs-backend", feature = "compile"))]
fn check_script(host: &balaur_script_bs::BsHost, rel: &str, source: &str) -> Vec<Finding> {
    if !balaur_script_bs::BsHost::claims(rel) {
        let message = format!(
            "{rel} is not a `.{}` script, the one kind this engine runs",
            balaur_script_bs::EXTENSION
        );
        return vec![Finding::error(rel, 0, 0, message)];
    }
    host.check_attached(rel, source)
        .into_iter()
        .map(|e| Finding::error(rel, e.pos.line as usize, e.pos.col as usize, e.msg))
        .collect()
}

#[cfg(all(not(feature = "bs-backend"), feature = "compile"))]
fn check_script(host: &NoScripts, _: &str, _: &str) -> Vec<Finding> {
    match *host {}
}

/// The files the script at `rel` links in, near or far, linked as an export
/// links them, whole: what the export refuses is an error here too, unless
/// `rel` already has one.
#[cfg(all(feature = "bs-backend", feature = "compile"))]
fn linked(
    host: &balaur_script_bs::BsHost,
    rel: &str,
    source: &str,
    say: bool,
    found: &mut Vec<Finding>,
) -> Vec<String> {
    match host.linked(rel, source) {
        Ok(files) => files,
        Err(e) => {
            if say {
                let (line, column) = (e.pos.line as usize, e.pos.col as usize);
                found.push(Finding::error(rel, line, column, e.msg));
            }
            Vec::new()
        }
    }
}

#[cfg(all(not(feature = "bs-backend"), feature = "compile"))]
fn linked(host: &NoScripts, _: &str, _: &str, _: bool, _: &mut Vec<Finding>) -> Vec<String> {
    match *host {}
}

/// The errors of a file no scene attaches, compiled as the module it is.
#[cfg(all(feature = "bs-backend", feature = "compile"))]
fn check_module(host: &balaur_script_bs::BsHost, rel: &str, source: &str) -> Vec<Finding> {
    host.check_alone(rel, source)
        .into_iter()
        .map(|e| Finding::error(rel, e.pos.line as usize, e.pos.col as usize, e.msg))
        .collect()
}

#[cfg(all(not(feature = "bs-backend"), feature = "compile"))]
fn check_module(host: &NoScripts, _: &str, _: &str) -> Vec<Finding> {
    match *host {}
}

#[cfg(all(feature = "bs-backend", feature = "compile"))]
fn lint_script(
    host: &balaur_script_bs::BsHost,
    rel: &str,
    source: &str,
    rules: &[String],
) -> Vec<Finding> {
    let mut found: Vec<_> = host
        .lints(rel, source)
        .into_iter()
        .map(|e| Finding::warning(rel, e.pos.line as usize, e.pos.col as usize, e.msg))
        .collect();
    found.extend(
        host.script_lints(rel, source, rules)
            .into_iter()
            .map(|one| Finding {
                code: Some(one.code),
                definite_script_trap: one.definite,
                severity: if one.error { ERROR } else { WARNING },
                ..Finding::warning(
                    rel,
                    one.pos.line as usize,
                    one.pos.col as usize,
                    one.detail(),
                )
            }),
    );
    found
}

#[cfg(all(not(feature = "bs-backend"), feature = "compile"))]
fn lint_script(host: &NoScripts, _: &str, _: &str, _: &[String]) -> Vec<Finding> {
    match *host {}
}

/// Every script path the project's scene files attach, deduplicated and in a
/// stable order. A scene that will not parse is skipped: it is the scene
/// loader's error to report, not the checker's.
///
/// This is what a checker means by a root: the unit the compiler starts from.
/// A file a root `use`s is compiled with it, and its errors arrive through it.
#[must_use]
pub fn scene_scripts(project_root: &std::path::Path) -> Vec<String> {
    balaur_core::attachments::scene_attachments(project_root)
        .into_keys()
        .collect()
}
