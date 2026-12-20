//! Exported game packs: the whole project (manifest, scenes, scripts and
//! binary assets) in one blob, with every script precompiled by its backend.
//!
//! A pack is what `balaur export` produces and what a shipped game runs
//! from, either as a standalone file (`balaur play game.bpak`) or embedded
//! straight into a release binary with `include_bytes!`. Running from a pack
//! needs no compiler, no source files, and no file watcher.

pub mod seal;

use std::collections::BTreeMap;
use std::fmt::Write;

use anyhow::{Result, anyhow};

/// Where a pack keeps what the engine reads of it rather than the game: the
/// linked shaders, the tail's list, the scripts' project unit.
pub const ENGINE_ENTRIES: &str = ".balaur/";

/// What every pack opens with: `BPAK` and the format's version.
pub const MAGIC: &[u8; 5] = b"BPAK\x03";

/// A content hash, so a decoded pack can prove an entry arrived intact and a
/// materialised file can be cached under a name that changes with its bytes.
#[must_use]
pub fn content_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    // Folded rather than mapped into Strings: one allocation, not one per byte.
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// Bytes a pack is read from in place: a mapped file, or the part of one
/// that holds the pack. Shared by every file served from it.
pub type PackBytes = std::sync::Arc<dyn AsRef<[u8]> + Send + Sync>;

/// One file of a pack, where it lies in the bytes the pack was read from: a
/// mapped pack's files cost no memory until they are read, and then only the
/// pages the system keeps.
#[derive(Clone)]
pub struct PackedFile {
    source: PackBytes,
    at: usize,
    len: usize,
    /// What the bytes must hash to, checked on the first read: decoding a
    /// mapped pack does not read its files.
    hash: Option<String>,
    sealed: Option<std::sync::Arc<seal::Asset>>,
    checked: std::sync::Arc<std::sync::OnceLock<bool>>,
}

impl PackedFile {
    /// Stored bytes. A sealed mapping holds ciphertext until `verified` opens it.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &(*self.source).as_ref()[self.at..self.at + self.len]
    }

    /// The file's bytes, once they hash to what the pack says.
    ///
    /// # Errors
    /// If they do not: a pack truncated or altered on disk.
    pub fn verified(&self, path: &str) -> Result<&[u8]> {
        let bytes = self.bytes();
        if let Some(seal) = &self.sealed {
            return seal.open(bytes);
        }
        if let Some(want) = &self.hash
            && !*self.checked.get_or_init(|| content_hash(bytes) == *want)
        {
            return Err(anyhow!("pack asset '{path}' is corrupt: expected {want}"));
        }
        Ok(bytes)
    }
}

impl PackedFile {
    /// What tells this file from another version of it, without reading it
    /// where the pack says: its hash, or its tag in a sealed pack.
    fn mark(&self) -> String {
        match (&self.sealed, &self.hash) {
            (Some(seal), _) => seal.mark(),
            // copy: a digest is built of the marks.
            (None, Some(hash)) => hash.clone(),
            (None, None) => content_hash(self.bytes()),
        }
    }
}

impl From<Vec<u8>> for PackedFile {
    fn from(bytes: Vec<u8>) -> Self {
        let len = bytes.len();
        Self {
            source: std::sync::Arc::new(bytes),
            at: 0,
            len,
            sealed: None,
            hash: None,
            checked: std::sync::Arc::default(),
        }
    }
}

impl std::fmt::Debug for PackedFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PackedFile({} bytes at {})", self.len, self.at)
    }
}

#[derive(Default, Clone, Debug)]
pub struct Pack {
    /// `project.toml` source.
    pub manifest: String,
    /// Scene sources keyed by project-relative path.
    ///
    /// Ordered, not hashed: `encode` walks these maps, and a pack has to come
    /// out byte-identical on every machine that builds it.
    pub scenes: BTreeMap<String, String>,
    /// Compiled script bytes keyed by project-relative path. The format is
    /// the backend's business; the pack only stores and ships them.
    pub scripts: BTreeMap<String, Vec<u8>>,
    /// Textures, audio, fonts and models keyed by project-relative path.
    /// Without these a shipped game is only a single file when it is silent
    /// and untextured.
    pub assets: BTreeMap<String, Vec<u8>>,
    /// The game's assets of a pack decoded in place ([`Pack::decode_in_place`]),
    /// left where they lie; [`Pack::encode`] writes them with the rest.
    pub mapped: BTreeMap<String, PackedFile>,
    /// The engine functions the scripts call, one line each with the types
    /// they were checked against, sorted (`ScriptCompiler::api`): the
    /// runtime that loads the pack says which it lacks or types otherwise,
    /// before a script fails on one. Empty when the compiler keeps none.
    pub api: Vec<String>,
    /// Every path the scripts' sources spell, from the export that built the
    /// pack, whose compiled scripts hold no text to read. Not encoded: a
    /// decoded pack has none.
    pub script_paths: std::collections::BTreeSet<String>,
}

/// The documents a pack carries, by project-relative path: what lists them
/// where there is no directory to list. The texts stay with the script host.
#[derive(Default)]
pub struct Documents(pub Vec<String>);

impl Documents {
    /// Keep the paths of what `pack` holds, for a run from one.
    pub(crate) fn note(eng: &crate::engine::Engine, pack: Option<&Pack>) {
        if let Some(pack) = pack {
            // copy: the resource outlives the pack.
            eng.insert_resource(Self(pack.scenes.keys().cloned().collect()));
        }
    }
}

impl Pack {
    /// The pack as the project tree it was built from: `project.toml`, then
    /// every scene, script and asset under the path it was packed at.
    ///
    /// What a virtual filesystem is seeded with, so a browser can open a
    /// project it fetched as one file.
    #[must_use]
    pub fn entries(&self) -> Vec<(String, Vec<u8>)> {
        self.try_entries()
            .expect("invalid mapped asset; use try_entries for untrusted mappings")
    }

    pub fn try_entries(&self) -> Result<Vec<(String, Vec<u8>)>> {
        let mut out = vec![(
            "project.toml".to_string(),
            self.manifest.clone().into_bytes(),
        )];
        out.extend(
            self.scenes
                .iter()
                // copy: a virtual filesystem owns what it is seeded with.
                .map(|(k, v)| (k.clone(), v.clone().into_bytes())),
        );
        // copy: a virtual filesystem owns what it is seeded with.
        out.extend(self.scripts.iter().map(|(k, v)| (k.clone(), v.clone())));
        // copy: a virtual filesystem owns what it is seeded with.
        out.extend(self.assets.iter().map(|(k, v)| (k.clone(), v.clone())));
        for (path, file) in &self.mapped {
            out.push((path.clone(), file.verified(path)?.to_vec()));
        }
        Ok(out)
    }

    /// What tells this pack's assets from another export's: a hash over each
    /// path and its file's hash, or its tag in a sealed pack. A pack decoded in
    /// place answers without reading its files.
    #[must_use]
    pub fn digest(&self) -> String {
        let marks: BTreeMap<&str, String> = self
            .assets
            .iter()
            .map(|(path, bytes)| (path.as_str(), content_hash(bytes)))
            .chain(
                self.mapped
                    .iter()
                    .map(|(path, file)| (path.as_str(), file.mark())),
            )
            .collect();
        let mut text = Vec::new();
        for (path, mark) in marks {
            write_bytes(&mut text, path.as_bytes());
            write_bytes(&mut text, mark.as_bytes());
        }
        content_hash(&text)
    }

    /// The game's files, moved out for what serves them, with a copy of the
    /// engine's entries; the pack keeps only those, so one copy of each file
    /// stays in memory however many hold the pack.
    pub fn take_files(&mut self) -> BTreeMap<String, PackedFile> {
        let (engine, owned): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut self.assets)
            .into_iter()
            .partition(|(path, _)| path.starts_with(ENGINE_ENTRIES));
        let mut files = std::mem::take(&mut self.mapped);
        files.extend(owned.into_iter().map(|(path, bytes)| (path, bytes.into())));
        files.extend(
            engine
                .iter()
                // copy: the engine's few small entries, which the pack and the files both serve.
                .map(|(path, bytes)| (path.clone(), bytes.clone().into())),
        );
        self.assets = engine;
        files
    }

    /// The manifest and scenes alone: what a run reads of its pack once the
    /// script host holds the scripts.
    #[must_use]
    pub fn shell(&self) -> Self {
        Self {
            manifest: self.manifest.clone(),
            scenes: self.scenes.clone(),
            ..Self::default()
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        self.try_encode()
            .expect("invalid mapped asset; use try_encode for untrusted mappings")
    }

    pub fn try_encode(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        write_bytes(&mut out, self.manifest.as_bytes());
        write_u32(&mut out, self.scenes.len() as u32);
        for (k, v) in &self.scenes {
            write_bytes(&mut out, k.as_bytes());
            write_bytes(&mut out, v.as_bytes());
        }
        write_u32(&mut out, self.scripts.len() as u32);
        for (k, v) in &self.scripts {
            write_bytes(&mut out, k.as_bytes());
            write_bytes(&mut out, v);
        }
        // Each asset carries its hash, so decode can tell a truncated or
        // altered entry from a good one rather than handing on bad bytes.
        let mut assets: BTreeMap<&str, &[u8]> = self
            .assets
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_slice()))
            .collect();
        for (path, file) in &self.mapped {
            assets.insert(path.as_str(), file.verified(path)?);
        }
        write_u32(&mut out, assets.len() as u32);
        for (k, v) in assets {
            write_bytes(&mut out, k.as_bytes());
            write_bytes(&mut out, content_hash(v).as_bytes());
            write_bytes(&mut out, v);
        }
        write_u32(&mut out, self.api.len() as u32);
        for line in &self.api {
            write_bytes(&mut out, line.as_bytes());
        }
        Ok(out)
    }

    pub fn decode(data: &[u8]) -> Result<Self> {
        if data.starts_with(seal::MAGIC) {
            return Self::decode_sealed(
                data,
                &seal::key().ok_or_else(|| anyhow!("sealed pack requires a keyed runtime"))?,
            );
        }
        parse(data, |pack, key, want, bytes| {
            let bytes = checked(&key, &want, bytes)?.to_vec();
            pack.assets.insert(key, bytes);
            Ok(())
        })
    }

    /// The pack in `source`, its game's assets left there to be read when
    /// asked for: a mapped pack is not copied into memory, and only what the
    /// game reads of it is paged in. Each asset's hash is checked on its first
    /// read; the engine's entries are checked and copied here.
    ///
    /// # Errors
    /// If `source` is not a whole pack, or an engine entry is corrupt.
    pub fn decode_in_place(source: &PackBytes) -> Result<Self> {
        let data = (**source).as_ref();
        if data.starts_with(seal::MAGIC) {
            return Self::decode_sealed_in_place(
                source,
                &seal::key().ok_or_else(|| anyhow!("sealed pack requires a keyed runtime"))?,
            );
        }
        let start = data.as_ptr() as usize;
        parse(data, |pack, key, want, bytes| {
            if key.starts_with(ENGINE_ENTRIES) {
                let bytes = checked(&key, &want, bytes)?.to_vec();
                pack.assets.insert(key, bytes);
                return Ok(());
            }
            let file = PackedFile {
                source: source.clone(),
                at: bytes.as_ptr() as usize - start,
                len: bytes.len(),
                sealed: None,
                hash: Some(want),
                checked: std::sync::Arc::default(),
            };
            pack.mapped.insert(key, file);
            Ok(())
        })
    }
}

/// `bytes`, if they hash to `want`.
fn checked<'a>(key: &str, want: &str, bytes: &'a [u8]) -> Result<&'a [u8]> {
    let got = content_hash(bytes);
    if got != want {
        return Err(anyhow!(
            "pack asset '{key}' is corrupt: expected {want}, got {got}"
        ));
    }
    Ok(bytes)
}

/// The pack in `data`, each asset handed to `asset` with its key and the hash
/// it was written with.
fn parse(
    data: &[u8],
    mut asset: impl FnMut(&mut Pack, String, String, &[u8]) -> Result<()>,
) -> Result<Pack> {
    let mut cursor = data;
    let magic = take(&mut cursor, MAGIC.len())?;
    if magic != MAGIC {
        return Err(anyhow!("not a balaur pack (bad magic)"));
    }
    let manifest = String::from_utf8(read_bytes(&mut cursor)?.to_vec())?;
    let mut pack = Pack {
        manifest,
        ..Default::default()
    };
    for _ in 0..read_u32(&mut cursor)? {
        let k = String::from_utf8(read_bytes(&mut cursor)?.to_vec())?;
        let v = String::from_utf8(read_bytes(&mut cursor)?.to_vec())?;
        pack.scenes.insert(k, v);
    }
    for _ in 0..read_u32(&mut cursor)? {
        let k = String::from_utf8(read_bytes(&mut cursor)?.to_vec())?;
        let v = read_bytes(&mut cursor)?.to_vec();
        pack.scripts.insert(k, v);
    }
    for _ in 0..read_u32(&mut cursor)? {
        let k = String::from_utf8(read_bytes(&mut cursor)?.to_vec())?;
        let want = String::from_utf8(read_bytes(&mut cursor)?.to_vec())?;
        let v = read_bytes(&mut cursor)?;
        asset(&mut pack, k, want, v)?;
    }
    for _ in 0..read_u32(&mut cursor)? {
        let line = String::from_utf8(read_bytes(&mut cursor)?.to_vec())?;
        pack.api.push(line);
    }
    Ok(pack)
}

fn write_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn write_bytes(out: &mut Vec<u8>, data: &[u8]) {
    write_u32(out, data.len() as u32);
    out.extend_from_slice(data);
}

fn take<'a>(cursor: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    if cursor.len() < n {
        return Err(anyhow!("truncated pack"));
    }
    let (head, tail) = cursor.split_at(n);
    *cursor = tail;
    Ok(head)
}

fn read_u32(cursor: &mut &[u8]) -> Result<u32> {
    let bytes = take(cursor, 4)?;
    // take() either returned exactly 4 bytes or already returned Err.
    Ok(u32::from_le_bytes(
        bytes.try_into().expect("take(4) yields 4 bytes"),
    ))
}

fn read_bytes<'a>(cursor: &mut &'a [u8]) -> Result<&'a [u8]> {
    let len = read_u32(cursor)? as usize;
    take(cursor, len)
}
