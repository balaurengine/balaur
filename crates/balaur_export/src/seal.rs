//! Resolving a project's export key and matching it to the selected template.

use crate::{Bundle, ExportConfig, bundle};
use anyhow::{Context, Result, ensure};
use balaur::pack::seal::{KEY_ENV, Key, parse_key};
use std::path::Path;

pub fn encode(pack: &balaur::Pack, key: Option<&Key>) -> Result<Vec<u8>> {
    match key {
        Some(key) => pack.encode_sealed(key),
        None => pack.try_encode(),
    }
}

pub fn key(config: &ExportConfig, root: &Path) -> Result<Option<Key>> {
    if !config.seals_any() {
        return Ok(None);
    }
    if let Some(text) = std::env::var_os(KEY_ENV) {
        return parse_key(text.to_str().context("invalid pack key")?).map(Some);
    }
    let path = Path::new(&config.pack_key);
    ensure!(
        !path.as_os_str().is_empty()
            && path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_))),
        "pack_key must be project-relative"
    );
    let fs = balaur::files::default_backend();
    let path = root.join(path);
    if !fs.exists(&path) {
        #[cfg(not(target_family = "wasm"))]
        generate(root, &path)?;
        #[cfg(target_family = "wasm")]
        anyhow::bail!("create the project pack key before exporting in the browser");
    }
    let bytes = fs
        .read(&path)
        .with_context(|| format!("reading pack key {}", path.display()))?;
    parse_key(std::str::from_utf8(&bytes).context("invalid pack key text")?).map(Some)
}

#[cfg(not(target_family = "wasm"))]
fn generate(root: &Path, path: &Path) -> Result<()> {
    use std::{fmt::Write as _, io::Write};
    let parent = path.parent().context("missing key directory")?;
    std::fs::create_dir_all(parent)?;
    ensure!(
        parent.canonicalize()?.starts_with(root.canonicalize()?),
        "pack key directory escapes project"
    );
    let mut key = [0; 64];
    getrandom::fill(&mut key).context("generating project pack key")?;
    let mut text = String::new();
    for byte in key {
        write!(&mut text, "{byte:02x}")?;
    }
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    writeln!(file, "{text}")?;
    let ignore = root.join(".gitignore");
    let rel = path
        .strip_prefix(root)?
        .to_str()
        .context("invalid key path")?
        .replace('\\', "/");
    ensure!(
        !rel.contains(['\n', '\r']),
        "pack_key path contains a line break"
    );
    let mut pattern = String::from("/");
    for ch in rel.chars() {
        if matches!(ch, '*' | '?' | '[' | ']' | ' ') {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    if !std::fs::read_to_string(&ignore)
        .unwrap_or_default()
        .lines()
        .any(|line| line == pattern)
    {
        writeln!(
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(ignore)?,
            "\n{pattern}"
        )?;
    }
    let published = file.persist_noclobber(path); // whole: preserve a key another exporter just generated.
    match published {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.error.into()),
    }
}

pub fn check_template(bytes: &[u8], key: &Key, name: &str) -> Result<()> {
    let marker = format!("BALAUR-SEALED-1-{}", balaur::pack::content_hash(key));
    let matches = |bin: &[u8]| {
        bin.windows(marker.len())
            .any(|window| window == marker.as_bytes())
            .then_some(())
    };
    ensure!(
        crate::macho::slices(bytes, matches).is_some_and(|slices| !slices.is_empty()),
        "runtime {name} has no matching project pack key"
    );
    Ok(())
}

pub(crate) fn check_runtime(runtime: &Path, kind: Option<Bundle>, key: &Key) -> Result<()> {
    let check = |path: &Path| {
        check_template(
            &std::fs::read(path).with_context(|| format!("reading {}", path.display()))?,
            key,
            &path.display().to_string(),
        )
    };
    match kind {
        None => check(runtime),
        Some(Bundle::Web) => check(&runtime.join(bundle::WEB_MODULE)),
        Some(Bundle::Ios) => {
            let name = bundle::bundle_executable(&runtime.join("Info.plist"))
                .context("missing iOS runtime executable")?;
            check(&runtime.join(name))
        }
        Some(Bundle::Android) => {
            let mut found = false;
            for entry in std::fs::read_dir(runtime.join("lib"))? {
                let path = entry?.path();
                if path.is_dir() {
                    check(&path.join("libmain.so"))?;
                    found = true;
                }
            }
            ensure!(found, "missing Android runtime libraries");
            Ok(())
        }
    }
}

pub fn project_key(project: &Path, target: Option<&str>) -> Result<Option<Key>> {
    let manifest = crate::config::manifest_for(project, target)?;
    key(&ExportConfig::from_manifest(&manifest, project)?, project)
}

/// What an export writes: the default pack, and each named one with the file
/// beside it.
pub struct Pieces {
    pub default: Vec<u8>,
    pub named: Vec<(String, Vec<u8>)>,
}

impl Pieces {
    /// The named packs' files, in `dir`.
    ///
    /// # Errors
    /// If one cannot be written.
    pub fn write_named(&self, dir: &Path) -> Result<()> {
        for (file, bytes) in &self.named {
            let path = dir.join(file);
            balaur::whole::write_cached(&path, bytes)
                .with_context(|| format!("writing {}", path.display()))?;
        }
        Ok(())
    }
}

/// Cut `pack` as `[export.packs]` says and encode every part, each sealed
/// with `key` where the settings ask. `file` is what the default pack is
/// called, which names the others.
///
/// # Errors
/// If the packs do not divide ([`balaur::packing::split`]), or one does not
/// encode.
pub fn pieces(
    pack: &mut balaur::Pack,
    config: &ExportConfig,
    file: &str,
    key: Option<&Key>,
) -> Result<Pieces> {
    let mut list = balaur::packs::NamedPacks::default();
    let mut named = Vec::new();
    for cut in balaur::packing::split(pack, &config.packs, file)? {
        let mut listed = cut.listed;
        listed.sealed = config.seals(&listed.name);
        let key = key.filter(|_| listed.sealed);
        let bytes = encode(&cut.pack, key)?;
        listed.digest = if let Some(key) = key {
            // A sealed pack is told apart by its tags, which its bytes hold.
            let bytes = std::sync::Arc::new(bytes);
            // copy: one more hold on the same bytes, let go with the pack.
            let source: balaur::PackBytes = bytes.clone();
            let digest = balaur::Pack::decode_sealed_in_place(&source, key)?.digest();
            drop(source);
            named.push((listed.file.clone(), std::sync::Arc::unwrap_or_clone(bytes)));
            digest
        } else {
            named.push((listed.file.clone(), bytes));
            cut.pack.digest()
        };
        list.packs.push(listed);
    }
    if !list.packs.is_empty() {
        pack.assets
            .insert(balaur::packs::PACKS.into(), list.written()?);
    }
    Ok(Pieces {
        default: encode(pack, key.filter(|_| config.seal))?,
        named,
    })
}

pub fn web_config(project: &Path) -> Result<ExportConfig> {
    let manifest = crate::config::manifest_for(project, Some(crate::words::targets::WEB))?;
    ExportConfig::from_manifest(&manifest, project)
}

pub(crate) fn export_key(config: &ExportConfig, root: &Path) -> Result<Option<Key>> {
    use crate::vocabulary::words::cloud;
    match std::env::var("BALAUR_CLOUD_PACK").as_deref() {
        Ok(cloud::PREPARE) => Ok(None),
        Ok(cloud::OFF) => {
            ensure!(
                !config.seals_any(),
                "select a Cloud key to seal this project"
            );
            Ok(None)
        }
        Err(std::env::VarError::NotPresent) => key(config, root),
        _ => anyhow::bail!("unknown Cloud pack mode"),
    }
}

pub(crate) fn preparing() -> bool {
    std::env::var("BALAUR_CLOUD_PACK").as_deref() == Ok(crate::vocabulary::words::cloud::PREPARE)
}

/// Package an already sealed layout without access to the project or its keys.
pub fn finish_prepared(kind: &str, input: &Path, output: &Path) -> Result<()> {
    use crate::{
        android,
        vocabulary::words::{self, cloud},
    };
    let config = android::AndroidConfig {
        debug_key: true,
        ..Default::default()
    };
    match kind {
        cloud::IPA => {
            crate::sign::build_ipa(input, output)?;
        }
        cloud::APK => {
            android::assemble(input, output, input, &config)?;
        }
        cloud::AAB => {
            android::bundle(input, output, input, &config)?;
        }
        words::EXE => {
            let runtime = std::fs::read(input.join("game.exe"))?;
            let icon = std::fs::read(input.join("game.ico"))?;
            let image = crate::icon::Icons::apply_icon(&runtime, icon)?;
            balaur::whole::write_cached(output, image)?;
        }
        _ => anyhow::bail!("unsupported prepared format"),
    }
    Ok(())
}
