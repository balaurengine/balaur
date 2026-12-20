//! AES-SIV export packs. The authenticated directory precedes the mapped asset bodies.

use super::{ENGINE_ENTRIES, Pack, PackBytes, PackedFile, read_bytes, take, write_bytes};
use aes_siv::{KeyInit, siv::Aes256Siv};
use anyhow::{Context, Result, anyhow, ensure};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

pub const MAGIC: &[u8; 5] = b"BSEA\x01";
pub type Key = [u8; 64];
pub const KEY_ENV: &str = "BALAUR_PACK_KEY";

include!(concat!(env!("OUT_DIR"), "/template_key.rs"));

pub fn parse_key(text: &str) -> Result<Key> {
    let text = text.trim();
    ensure!(
        text.len() == 128 && text.bytes().all(|b| b.is_ascii_hexdigit()),
        "pack key needs 128 hex digits"
    );
    let mut key = [0; 64];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).context("invalid pack key hex")?;
    }
    Ok(key)
}

fn cipher(key: &Key) -> Aes256Siv {
    Aes256Siv::new(key.into())
}

pub(super) struct Asset {
    key: Arc<Key>,
    path: String,
    tag: [u8; 16],
    plain: OnceLock<Option<Vec<u8>>>,
}

impl Asset {
    /// The tag, which no other content at this path has.
    pub(super) fn mark(&self) -> String {
        super::hex(&self.tag)
    }

    pub(super) fn open(&self, bytes: &[u8]) -> Result<&[u8]> {
        self.plain
            .get_or_init(|| {
                if !bytes.starts_with(&self.tag) {
                    return None;
                }
                cipher(&self.key)
                    .decrypt([MAGIC.as_slice(), b"asset", self.path.as_bytes()], bytes)
                    .ok()
            })
            .as_deref()
            .with_context(|| format!("sealed asset '{}' failed authentication", self.path))
    }
}

impl Pack {
    pub fn encode_sealed(&self, key: &Key) -> Result<Vec<u8>> {
        let mut out = std::io::Cursor::new(Vec::new());
        self.write_sealed(key, &mut out)?;
        Ok(out.into_inner())
    }

    /// Write to a new, empty file. Only the index and one asset need scratch space.
    pub fn write_sealed(
        &self,
        key: &Key,
        out: &mut (impl std::io::Write + std::io::Seek),
    ) -> Result<()> {
        let mut index = self.shell();
        index.scripts.clone_from(&self.scripts);
        index.api.clone_from(&self.api);
        let mut assets: BTreeMap<_, _> =
            self.assets.iter().map(|(p, b)| (p, b.as_slice())).collect();
        for (path, file) in &self.mapped {
            assets.insert(path, file.verified(path)?);
        }
        assets.retain(|path, bytes| {
            if path.starts_with(ENGINE_ENTRIES) {
                index.assets.insert((*path).clone(), bytes.to_vec());
                false
            } else {
                true
            }
        });
        let mut plain = Vec::new();
        let header = index.try_encode()?;
        u32::try_from(header.len()).context("sealed index too large")?;
        write_bytes(&mut plain, &header);
        // Each entry holds a length-prefixed path, the body length and its SIV.
        let directory = assets
            .keys()
            .try_fold(0usize, |n, path| {
                n.checked_add(4 + 8 + 16)?.checked_add(path.len())
            })
            .context("sealed directory too large")?;
        let size = plain
            .len()
            .checked_add(16)
            .and_then(|n| n.checked_add(directory))
            .and_then(|n| u32::try_from(n).ok())
            .context("sealed index too large")?;
        out.write_all(MAGIC)?;
        out.write_all(&size.to_le_bytes())?;
        let start = out.stream_position()?;
        out.seek(std::io::SeekFrom::Start(start + u64::from(size)))?;
        let mut cipher = cipher(key);
        let mut body = Vec::new();
        for (path, bytes) in assets {
            body.clear();
            body.reserve(bytes.len() + 16);
            body.extend_from_slice(bytes);
            cipher
                .encrypt_in_place([MAGIC.as_slice(), b"asset", path.as_bytes()], &mut body)
                .map_err(|_| anyhow!("sealing asset '{path}'"))?;
            write_bytes(&mut plain, path.as_bytes());
            plain.extend_from_slice(&(body.len() as u64).to_le_bytes());
            plain.extend_from_slice(&body[..16]);
            out.write_all(&body)?;
        }
        cipher
            .encrypt_in_place([MAGIC.as_slice(), b"index"], &mut plain)
            .map_err(|_| anyhow!("sealing index"))?;
        ensure!(
            plain.len() == size as usize,
            "sealed directory size mismatch"
        );
        out.seek(std::io::SeekFrom::Start(start))?;
        out.write_all(&plain)?;
        out.seek(std::io::SeekFrom::End(0))?;
        Ok(())
    }

    /// Verify a completed file without retaining decrypted assets between reads.
    pub fn verify_sealed(source: &PackBytes, key: &Key) -> Result<()> {
        for (path, file) in Self::decode_sealed_in_place(source, key)?.mapped {
            file.verified(&path)?;
        }
        Ok(())
    }

    pub fn decode_sealed_in_place(source: &PackBytes, key: &Key) -> Result<Self> {
        let data = (**source).as_ref();
        let mut bodies = data
            .strip_prefix(MAGIC)
            .context("invalid sealed pack header")?;
        let index = cipher(key)
            .decrypt([MAGIC.as_slice(), b"index"], read_bytes(&mut bodies)?)
            .map_err(|_| anyhow!("sealed pack index failed authentication"))?;
        let mut directory = index.as_slice();
        let header = read_bytes(&mut directory)?;
        ensure!(header.starts_with(super::MAGIC), "invalid sealed index");
        let mut pack = Self::decode(header)?;
        let key = Arc::new(*key);
        while !directory.is_empty() {
            let path = std::str::from_utf8(read_bytes(&mut directory)?)?.to_owned();
            let len = usize::try_from(u64::from_le_bytes(take(&mut directory, 8)?.try_into()?))?;
            ensure!(len >= 16, "invalid sealed asset length");
            let tag = take(&mut directory, 16)?.try_into()?;
            let at = data.len() - bodies.len();
            take(&mut bodies, len)?;
            let asset = Asset {
                key: key.clone(),
                path: path.clone(),
                tag,
                plain: OnceLock::new(),
            };
            ensure!(
                !pack.assets.contains_key(&path) && !pack.mapped.contains_key(&path),
                "duplicate sealed asset path"
            );
            pack.mapped.insert(
                path,
                PackedFile {
                    source: source.clone(),
                    at,
                    len,
                    hash: None,
                    checked: Arc::default(),
                    sealed: Some(Arc::new(asset)),
                },
            );
        }
        ensure!(bodies.is_empty(), "trailing sealed asset data");
        Ok(pack)
    }

    pub fn decode_sealed(data: &[u8], key: &Key) -> Result<Self> {
        let source: PackBytes = Arc::new(data.to_vec());
        let mut pack = Self::decode_sealed_in_place(&source, key)?;
        for (path, file) in std::mem::take(&mut pack.mapped) {
            let bytes = file.verified(&path)?.to_vec();
            pack.assets.insert(path, bytes);
        }
        Ok(pack)
    }
}

/// Project key files for every target, including targets other than the one being exported.
pub fn key_paths(manifest: &toml::Table) -> Vec<std::path::PathBuf> {
    let mut keys = vec![std::path::PathBuf::from("pack.key")];
    let mut add = |table: &toml::Table| {
        if let Some(key) = table
            .get(crate::vocabulary::keys::EXPORT)
            .and_then(|v| v.get(crate::vocabulary::keys::PACK_KEY))
            .and_then(toml::Value::as_str)
        {
            keys.push(key.into());
        }
    };
    add(manifest);
    if let Some(overrides) = manifest
        .get(crate::tags::OVERRIDE)
        .and_then(toml::Value::as_table)
    {
        for table in overrides.values().filter_map(toml::Value::as_table) {
            add(table);
        }
    }
    keys
}
