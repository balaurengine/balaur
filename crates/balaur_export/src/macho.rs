//! The OS a Mach-O was built for, the SDK it was linked against and the
//! libraries it loads, read off its load commands: what a macOS template's
//! binary will not start below, since a flat runtime carries no `Info.plist`
//! to say so, the SDK an iOS template's plist must name, and whether dyld
//! will open a library at all.

/// A universal binary's header, big-endian on disk.
pub(crate) const FAT_MAGIC: u32 = 0xcafe_babe;
/// A 64-bit slice's header, little-endian on every architecture shipped.
pub(crate) const MH_MAGIC_64: u32 = 0xfeed_facf;
/// Where a slice's load commands start, after its header.
const LOAD_COMMANDS: usize = 32;
/// `fat_arch`: five words a slice, its offset the third.
const FAT_ARCH: usize = 20;
const FAT_OFFSET: usize = 8;
/// The command naming the platform and the minimum OS, and the older one
/// a Mac binary built before it carried.
pub(crate) const LC_BUILD_VERSION: u32 = 0x32;
const LC_VERSION_MIN_MACOSX: u32 = 0x24;
const LC_VERSION_MIN_IPHONEOS: u32 = 0x25;
/// The command naming a library the slice loads, its name's offset the third word.
const LC_LOAD_DYLIB: u32 = 0xc;
/// The command mapping a segment: its name sixteen bytes from the third
/// word, its flags the last word, where `SG_READ_ONLY` says dyld locks it
/// once it has fixed its pointers.
const LC_SEGMENT_64: u32 = 0x19;
const SEGMENT_FLAGS: usize = 68;
const SG_READ_ONLY: u32 = 0x10;
const DATA_CONST: &[u8; 16] = b"__DATA_CONST\0\0\0\0";

/// The lowest OS every slice of `bin` starts on, as `(major, minor)`; `None`
/// for bytes that are not a Mach-O this reads, or one that names no minimum.
pub(crate) fn minimum_os(bin: &[u8]) -> Option<(u32, u32)> {
    slices(bin, |slice| versions(slice).map(|(minimum, _)| minimum))?
        .into_iter()
        .max()
}

/// The oldest SDK a slice of `bin` was linked against, as `minimum_os` reads
/// it: what Xcode's `DTPlatformVersion` names for the same build.
pub(crate) fn sdk(bin: &[u8]) -> Option<(u32, u32)> {
    slices(bin, |slice| versions(slice).map(|(_, sdk)| sdk))?
        .into_iter()
        .min()
}

/// `read` of each slice of a universal binary, or of `bin` alone; `None`
/// where any slice answers none.
pub(crate) fn slices<T>(bin: &[u8], read: impl Fn(&[u8]) -> Option<T>) -> Option<Vec<T>> {
    let big = |at: usize| Some(u32::from_be_bytes(bin.get(at..at + 4)?.try_into().ok()?));
    if big(0)? != FAT_MAGIC {
        return Some(vec![read(bin)?]);
    }
    (0..big(4)? as usize)
        .map(|slice| {
            let offset = big(8 + slice * FAT_ARCH + FAT_OFFSET)? as usize;
            let size = big(8 + slice * FAT_ARCH + FAT_OFFSET + 4)? as usize;
            read(bin.get(offset..offset.checked_add(size)?)?)
        })
        .collect()
}

/// Whether every slice of `bin` loads the library installed as `dylib`.
pub(crate) fn loads(bin: &[u8], dylib: &str) -> bool {
    slices(bin, |slice| {
        command(slice, |kind, at| {
            if kind != LC_LOAD_DYLIB {
                return None;
            }
            let (size, name) = (word(slice, at + 4)?, word(slice, at + 8)?);
            let name = slice.get(at + name as usize..at + size as usize)?;
            (name.split(|b| *b == 0).next()? == dylib.as_bytes()).then_some(())
        })
    })
    .is_some()
}

/// Whether a slice of `bin` holds a `__DATA_CONST` segment dyld may write to
/// for good, which it opens no library built against a current SDK with.
pub(crate) fn const_data_stays_writable(bin: &[u8]) -> bool {
    let writable = |slice: &[u8]| {
        command(slice, |kind, at| {
            if kind != LC_SEGMENT_64 || slice.get(at + 8..at + 24)? != DATA_CONST {
                return None;
            }
            (word(slice, at + SEGMENT_FLAGS)? & SG_READ_ONLY == 0).then_some(())
        })
        .is_some()
    };
    slices(bin, |slice| Some(writable(slice))).is_some_and(|each| each.contains(&true))
}

/// A slice's minimum OS and its SDK, each `(major, minor)`.
fn versions(bin: &[u8]) -> Option<((u32, u32), (u32, u32))> {
    let word = |at: usize| word(bin, at);
    let (minimum, sdk) = command(bin, |kind, at| match kind {
        // platform, then minos, then sdk
        LC_BUILD_VERSION => Some((word(at + 12)?, word(at + 16)?)),
        LC_VERSION_MIN_MACOSX | LC_VERSION_MIN_IPHONEOS => Some((word(at + 8)?, word(at + 12)?)),
        _ => None,
    })?;
    Some((major_minor(minimum), major_minor(sdk)))
}

/// What `read` makes of the first load command of a 64-bit slice it answers
/// for, given each one's kind and where it starts.
pub(crate) fn command<T>(bin: &[u8], read: impl Fn(u32, usize) -> Option<T>) -> Option<T> {
    if word(bin, 0)? != MH_MAGIC_64 {
        return None;
    }
    let mut at = LOAD_COMMANDS;
    for _ in 0..word(bin, 16)? {
        let (kind, size) = (word(bin, at)?, word(bin, at + 4)? as usize);
        if let Some(found) = read(kind, at) {
            return Some(found);
        }
        at += size.max(8);
    }
    None
}

/// The little-endian word of a slice `at` a byte offset.
pub(crate) fn word(bin: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bin.get(at..at + 4)?.try_into().ok()?))
}

/// xxxx.yy.zz, the patch never deciding anything here.
const fn major_minor(version: u32) -> (u32, u32) {
    (version >> 16, (version >> 8) & 0xff)
}

#[cfg(test)]
mod tests {
    use super::{
        DATA_CONST, FAT_MAGIC, LC_BUILD_VERSION, LC_LOAD_DYLIB, LC_SEGMENT_64, MH_MAGIC_64,
        SG_READ_ONLY, const_data_stays_writable, loads, minimum_os, sdk,
    };

    /// A 64-bit slice with one `LC_BUILD_VERSION` naming `major.minor`,
    /// linked against the SDK of `major + 12`.
    fn slice(major: u32, minor: u32) -> Vec<u8> {
        let mut bin = Vec::new();
        for word in [MH_MAGIC_64, 0x0100_000c, 0, 2, 1, 24, 0, 0] {
            bin.extend_from_slice(&word.to_le_bytes());
        }
        let sdk = (major + 12) << 16;
        for word in [
            LC_BUILD_VERSION,
            24,
            1,
            (major << 16) | (minor << 8),
            sdk,
            0,
        ] {
            bin.extend_from_slice(&word.to_le_bytes());
        }
        bin
    }

    #[test]
    fn a_slice_names_the_os_it_was_built_for() {
        assert_eq!(minimum_os(&slice(12, 0)), Some((12, 0)));
        assert_eq!(minimum_os(&slice(15, 4)), Some((15, 4)));
        assert_eq!(minimum_os(b"\x7fELF"), None);
    }

    #[test]
    fn a_slice_names_the_sdk_it_was_linked_against() {
        assert_eq!(sdk(&slice(15, 0)), Some((27, 0)));
        assert_eq!(sdk(b"\x7fELF"), None);
    }

    #[test]
    fn a_slice_names_the_libraries_it_loads() {
        let mut bin = slice(15, 0);
        assert!(!loads(&bin, "/usr/lib/libSystem.B.dylib"));
        let name = b"/usr/lib/libSystem.B.dylib\0\0\0\0\0\0";
        for word in [LC_LOAD_DYLIB, 24 + name.len() as u32, 24, 0, 0, 0] {
            bin.extend_from_slice(&word.to_le_bytes());
        }
        bin.extend_from_slice(name);
        bin[16..20].copy_from_slice(&2u32.to_le_bytes());
        assert!(loads(&bin, "/usr/lib/libSystem.B.dylib"));
        assert!(!loads(&bin, "/usr/lib/libSystem.B"));
        assert!(!loads(b"\x7fELF", "/usr/lib/libSystem.B.dylib"));
    }

    #[test]
    fn a_slice_says_whether_its_const_data_stays_writable() {
        let with = |flags: u32| {
            let mut bin = slice(15, 0);
            for word in [LC_SEGMENT_64, 72] {
                bin.extend_from_slice(&word.to_le_bytes());
            }
            bin.extend_from_slice(DATA_CONST);
            bin.extend_from_slice(&[0; 44]);
            bin.extend_from_slice(&flags.to_le_bytes());
            bin[16..20].copy_from_slice(&2u32.to_le_bytes());
            bin
        };
        assert!(const_data_stays_writable(&with(0)));
        assert!(!const_data_stays_writable(&with(SG_READ_ONLY)));
        assert!(!const_data_stays_writable(&slice(15, 0)));
    }

    // A universal binary starts where its newest slice does.
    #[test]
    fn a_universal_binary_starts_where_its_newest_slice_does() {
        let (arm, intel) = (slice(12, 0), slice(13, 1));
        let mut fat = Vec::new();
        for word in [FAT_MAGIC, 2] {
            fat.extend_from_slice(&word.to_be_bytes());
        }
        let first = 8 + 2 * 20;
        for (offset, size) in [(first, arm.len()), (first + arm.len(), intel.len())] {
            for word in [0, 0, offset as u32, size as u32, 0] {
                fat.extend_from_slice(&word.to_be_bytes());
            }
        }
        fat.extend_from_slice(&arm);
        fat.extend_from_slice(&intel);
        assert_eq!(minimum_os(&fat), Some((13, 1)));
    }
}
