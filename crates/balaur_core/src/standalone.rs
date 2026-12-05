//! Standalone games: a pack carried inside the executable that runs it.
//!
//! A `.bpak` is data: it needs an engine binary to run it. Handing a player two
//! files and a command line is not shipping a game, so `balaur export
//! --target <platform>` takes a *template* — the engine binary CI built for
//! that platform — and appends the pack to it:
//!
//! ```text
//! [ template executable ][ pack bytes ][ pack length: u64 LE ][ "BPAKSELF" ]
//! ```
//!
//! Every desktop executable format (ELF, Mach-O, PE) ignores trailing bytes,
//! so the result still runs. On startup the engine reads its own file, finds
//! the trailer, and boots the pack instead of parsing a command line — the
//! same binary is the CLI when nothing is appended and the game when something
//! is.
//!
//! A signature can never cover appended bytes (codesign rewrites the file and
//! fails strict validation), so a *signed* macOS game is a `.app` bundle with
//! the pack in Contents/Resources — `balaur export --bundle app`. Authenticode is the
//! exception: it appends its own certificate table after the pack and records
//! where, so a signed Windows game is read at the end of what it signed.

use std::path::{Path, PathBuf};

use crate::vocabulary::words;
use anyhow::{Context, Result};

/// Trailer marker. Deliberately not the `.bpak` magic: this identifies an
/// executable carrying a pack, and mistaking one for the other should be
/// impossible.
const MAGIC: &[u8; 8] = b"BPAKSELF";
/// Pack length plus the marker.
const TRAILER: usize = 8 + MAGIC.len();

/// Append `pack` to `template`, producing a standalone game executable.
pub fn build(template: &[u8], pack: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(template.len() + pack.len() + TRAILER);
    out.extend_from_slice(template);
    out.extend_from_slice(pack);
    out.extend_from_slice(&(pack.len() as u64).to_le_bytes());
    out.extend_from_slice(MAGIC);
    out
}

/// The pack carried in `bytes`, or `None` if this is a plain executable.
///
/// Every failure is `None` rather than an error: an ordinary binary ends in
/// whatever it ends in, and that is not a corrupt game, just not a game.
#[must_use]
pub fn extract(bytes: &[u8]) -> Option<&[u8]> {
    if let Some(pack) = trailer_before(bytes, bytes.len()) {
        return Some(pack);
    }
    // Signing happens after fusing, because a signature cannot cover bytes
    // added later, so on Windows the trailer ends before the certificate table.
    let table = pe_certificate_table(bytes)?;
    (0..=CERTIFICATE_ALIGN).find_map(|pad| trailer_before(bytes, table.checked_sub(pad)?))
}

/// The pack whose trailer ends at `end`, or `None` when nothing ends there.
fn trailer_before(bytes: &[u8], end: usize) -> Option<&[u8]> {
    let head = bytes.get(..end)?;
    if head.len() < TRAILER {
        return None;
    }
    let (head, marker) = head.split_at(head.len() - MAGIC.len());
    if marker != MAGIC {
        return None;
    }
    let (head, len) = head.split_at(head.len() - 8);
    let len = u64::from_le_bytes(len.try_into().ok()?);
    let len = usize::try_from(len).ok()?;
    // A length longer than the file is a truncated or forged trailer, not a
    // pack; refusing beats panicking on the slice.
    head.len().checked_sub(len).map(|start| &head[start..])
}

/// What a certificate table is padded to, and so how far back the trailer
/// that ends before it may sit.
const CERTIFICATE_ALIGN: usize = 8;

/// The file offset of a PE's Authenticode certificate table, when the file
/// ends with it. `None` for every other file, a PE with no signature
/// included — the security directory holds a file offset, not an address.
fn pe_certificate_table(bytes: &[u8]) -> Option<usize> {
    let word = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let long =
        |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize);
    if !bytes.starts_with(b"MZ") {
        return None;
    }
    let pe = long(0x3c)?;
    if bytes.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let optional = pe.checked_add(24)?;
    // The data directories follow the optional header, whose length differs
    // between PE32 and PE32+ by the fields a 64-bit image widens.
    let directories = match word(optional)? {
        0x10b => optional.checked_add(96)?,
        0x20b => optional.checked_add(112)?,
        _ => return None,
    };
    if long(directories - 4)? <= SECURITY_DIRECTORY {
        return None;
    }
    let entry = directories.checked_add(SECURITY_DIRECTORY * 8)?;
    let offset = long(entry)?;
    let size = long(entry + 4)?;
    let end = offset.checked_add(size)?;
    // A table that does not run to the end of the file was not appended after
    // a pack, so the trailer is not in front of it.
    (size != 0 && end <= bytes.len() && bytes.len() - end < CERTIFICATE_ALIGN).then_some(offset)
}

/// `IMAGE_DIRECTORY_ENTRY_SECURITY`: the fifth data directory.
const SECURITY_DIRECTORY: usize = 4;

/// Where a bundled game keeps its pack, next to the executable.
pub const BUNDLED_PACK: &str = "game.bpak";
/// The tail of a pack in pieces, beside the head: off the `*.bpak` a page or
/// a script lists games by ([`crate::pack_tail`]).
pub const BUNDLED_TAIL: &str = "game.bpak.tail";

/// The pack carried by the running executable, if this is a shipped game.
///
/// Desktop games carry it appended. A signed bundle cannot: appending is
/// exactly what invalidates a signature — so on iOS, and on macOS when the
/// executable lives inside a `.app`, the pack is a resource beside the
/// executable. A flat desktop binary never looks beside itself, because a
/// stray `game.bpak` next to the CLI must not silently turn it into a game.
pub fn own_pack() -> Result<Option<crate::pack::PackBytes>> {
    let exe = std::env::current_exe().context("locating the running executable")?;
    if let Some(pack) = extract_from(&exe)? {
        return Ok(Some(pack));
    }
    // An iOS bundle is flat: the pack sits beside the executable. A macOS
    // .app keeps it in Contents/Resources, where codesign seals data files.
    #[cfg(target_os = "ios")]
    let bundled = exe.parent().map(|dir| dir.join(BUNDLED_PACK));
    #[cfg(target_os = "macos")]
    let bundled = macos_bundled_pack(&exe);
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    if let Some(pack) = bundled.filter(|p| p.is_file()) {
        return map_pack(&pack).map(Some);
    }
    Ok(None)
}

/// `Contents/Resources/game.bpak`, but only for an executable that really is
/// inside `<Name>.app/Contents/MacOS/`.
#[cfg(target_os = "macos")]
fn macos_bundled_pack(exe: &Path) -> Option<PathBuf> {
    app_contents(exe).map(|contents| contents.join("Resources").join(BUNDLED_PACK))
}

/// `<Name>.app/Contents`, for an executable in its `Contents/MacOS/`.
fn app_contents(exe: &Path) -> Option<&Path> {
    let macos_dir = exe
        .parent()
        .filter(|d| d.file_name() == Some("MacOS".as_ref()))?;
    let contents = macos_dir
        .parent()
        .filter(|d| d.file_name() == Some("Contents".as_ref()))?;
    contents
        .parent()
        .filter(|d| d.extension() == Some("app".as_ref()))?;
    Some(contents)
}

/// A project's extension libraries, and a flat game's beside its executable.
pub const EXTENSIONS_DIR: &str = "extensions";

/// Where a shipped game loads its extensions from, and so where the exporter
/// puts them: `Contents/PlugIns` in a `.app`, where codesign signs them as
/// code, else `extensions/` beside the executable.
#[must_use]
pub fn extensions_beside(exe: &Path) -> PathBuf {
    app_contents(exe).map_or_else(
        || exe.with_file_name(EXTENSIONS_DIR),
        |contents| contents.join("PlugIns"),
    )
}

/// The name a native build of a game's scripts goes by.
pub const NATIVE_SCRIPTS: &str = "BalaurScripts";

/// The file a native build of the scripts is on `os`, spelled as
/// `std::env::consts::OS` spells it.
#[must_use]
pub fn native_scripts_file(os: &str) -> String {
    match os {
        words::platforms::IOS => format!("{NATIVE_SCRIPTS}.framework/{NATIVE_SCRIPTS}"),
        words::platforms::MACOS => format!("lib{NATIVE_SCRIPTS}.dylib"),
        words::platforms::WINDOWS => format!("{NATIVE_SCRIPTS}.dll"),
        _ => format!("lib{NATIVE_SCRIPTS}.so"),
    }
}

/// Where a game on `os` loads the native build of its scripts from, and so
/// where the exporter puts it: in `Frameworks/` beside an iOS executable or
/// in a `.app`'s `Contents/Frameworks`, where signing covers it, else beside
/// the executable. An Android game opens it by name from its own libraries.
#[must_use]
pub fn native_scripts_beside(exe: &Path, os: &str) -> PathBuf {
    let file = native_scripts_file(os);
    match (os, app_contents(exe)) {
        (words::platforms::IOS, _) => exe.with_file_name("Frameworks").join(file),
        (_, Some(contents)) => contents.join("Frameworks").join(file),
        _ => exe.with_file_name(file),
    }
}

/// Where a download keeps its data, given the directory its binary is in:
/// beside the binary, and in `Contents/Resources` when that binary is inside
/// a `.app`, where a bundle's non-code belongs.
#[must_use]
pub fn data_roots(exe_dir: &Path) -> Vec<PathBuf> {
    let mut roots = vec![exe_dir.to_path_buf()];
    if exe_dir.ends_with("Contents/MacOS") {
        roots.push(exe_dir.with_file_name("Resources"));
    }
    roots
}

/// `own_pack`, against a named file — the same logic a test can drive.
pub fn extract_from(exe: &Path) -> Result<Option<crate::pack::PackBytes>> {
    // Mapped, not read: only the trailer, a PE header and what the game reads
    // of the pack page in. A binary we cannot read is not a standalone game;
    // let the CLI carry on.
    let Some(map) = mapped(exe) else {
        return Ok(None);
    };
    let Some(pack) = extract(&map) else {
        return Ok(None);
    };
    let at = pack.as_ptr() as usize - map.as_ptr() as usize;
    let range = at..at + pack.len();
    Ok(Some(std::sync::Arc::new(Region { map, range })))
}

/// The pack at `path`, mapped: read in place as the game asks for its files.
///
/// # Errors
/// If the file cannot be opened or mapped.
#[cfg(not(target_family = "wasm"))]
pub fn map_pack(path: &Path) -> Result<crate::pack::PackBytes> {
    let file = std::fs::File::open(path) // os files: a game's own pack
        .with_context(|| format!("opening the pack {}", path.display()))?;
    // SAFETY: mapped read-only. A game's pack is installed with it and not
    // rewritten while it runs; one replaced by renaming over the path leaves
    // this mapping on the old file.
    let map = unsafe { memmap2::Mmap::map(&file) }
        .with_context(|| format!("mapping the pack {}", path.display()))?;
    Ok(std::sync::Arc::new(map))
}

/// The pack at `path`, read whole: a browser maps nothing.
///
/// # Errors
/// If the file cannot be read.
#[cfg(target_family = "wasm")]
pub fn map_pack(path: &Path) -> Result<crate::pack::PackBytes> {
    let bytes = std::fs::read(path) // os files: a game's own pack
        .with_context(|| format!("reading the pack {}", path.display()))?;
    Ok(std::sync::Arc::new(bytes))
}

/// `len` bytes of `file` from `offset`, mapped: a pack stored uncompressed
/// inside another file, as an APK keeps its assets.
///
/// # Errors
/// If the range cannot be mapped.
#[cfg(not(target_family = "wasm"))]
pub fn map_part(file: &std::fs::File, offset: u64, len: usize) -> Result<crate::pack::PackBytes> {
    // SAFETY: mapped read-only from a file installed with the game, which
    // nothing rewrites while it runs.
    let map = unsafe {
        memmap2::MmapOptions::new()
            .offset(offset)
            .len(len)
            .map(file)
    }
    .context("mapping the pack")?;
    Ok(std::sync::Arc::new(map))
}

/// The part of a mapped file that holds a pack.
struct Region<M> {
    map: M,
    range: std::ops::Range<usize>,
}

impl<M: AsRef<[u8]>> AsRef<[u8]> for Region<M> {
    fn as_ref(&self) -> &[u8] {
        &self.map.as_ref()[self.range.clone()]
    }
}

#[cfg(not(target_family = "wasm"))]
fn mapped(exe: &Path) -> Option<memmap2::Mmap> {
    let file = std::fs::File::open(exe).ok()?; // os files: the running executable
    // SAFETY: mapped read-only, and kept while the game runs from the pack in
    // it; an executable replaced by renaming over the path leaves this
    // mapping on the old one.
    unsafe { memmap2::Mmap::map(&file) }.ok()
}

/// A browser runs no executable file.
#[cfg(target_family = "wasm")]
fn mapped(_: &Path) -> Option<Vec<u8>> {
    None
}

/// Write a standalone executable, and make sure it can actually be run.
///
/// The template's own mode is a starting point, not the answer: a template
/// that arrived through a zip or a CI artifact store has usually lost its
/// executable bit, and inheriting that produces a game the player cannot
/// launch. The execute bits go on regardless.
pub fn write_executable(path: &Path, bytes: &[u8], template: &Path) -> Result<()> {
    crate::whole::write_cached(path, bytes)
        .with_context(|| format!("writing {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(template).map_or(0o644, |m| m.permissions().mode());
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | 0o755))
            .with_context(|| format!("making {} executable", path.display()))?;
    }
    #[cfg(not(unix))]
    let _ = template;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_platform_finds_its_native_scripts_where_signing_reaches_them() {
        let at = |exe: &str, os: &str| native_scripts_beside(Path::new(exe), os);
        assert_eq!(
            at("/games/Run.app/Contents/MacOS/Run", "macos"),
            Path::new("/games/Run.app/Contents/Frameworks/libBalaurScripts.dylib")
        );
        assert_eq!(
            at("/games/run", "macos"),
            Path::new("/games/libBalaurScripts.dylib")
        );
        assert_eq!(
            at("/var/Run.app/Run", "ios"),
            Path::new("/var/Run.app/Frameworks/BalaurScripts.framework/BalaurScripts")
        );
        assert_eq!(
            at("/opt/run/run", "linux"),
            Path::new("/opt/run/libBalaurScripts.so")
        );
        assert_eq!(
            at(r"C:\run\run.exe", "windows").file_name().unwrap(),
            "BalaurScripts.dll"
        );
        assert_eq!(native_scripts_file("android"), "libBalaurScripts.so");
    }

    #[test]
    fn a_bundled_binary_also_looks_in_resources() {
        assert_eq!(
            data_roots(Path::new("/Applications/Balaur.app/Contents/MacOS")),
            [
                PathBuf::from("/Applications/Balaur.app/Contents/MacOS"),
                PathBuf::from("/Applications/Balaur.app/Contents/Resources"),
            ]
        );
        assert_eq!(
            data_roots(Path::new("/opt/balaur")),
            [PathBuf::from("/opt/balaur")]
        );
    }
}
