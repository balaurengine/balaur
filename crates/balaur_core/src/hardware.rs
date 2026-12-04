//! The machine a run is on, as `engine::device` answers it: the OS's version,
//! the model, the CPU and the memory. Each read from the OS at the call, and
//! nil where the platform does not say. Presentation only, like `memory`:
//! nothing records it, so a replay reads the machine it runs on.

use balaur_script::Value;

const OS_VERSION: &str = "os_version";
const MODEL: &str = "model";
const ARCH: &str = "arch";
const CORES: &str = "cores";
const PERFORMANCE_CORES: &str = "performance_cores";
const MEMORY: &str = "memory";

/// What this machine says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hardware {
    /// The OS's own version: `15.2` on macOS and iOS, `10.0.26100` on Windows,
    /// `14` on Android, the distribution's name and version on Linux.
    pub os_version: Option<String>,
    /// The maker's model id: `Mac15,8`, `iPhone16,1`, `Google Pixel 8`, or the
    /// firmware's product name on a PC.
    pub model: Option<String>,
    /// The CPU architecture this build runs as: `aarch64`, `x86_64`, `wasm32`.
    pub arch: &'static str,
    /// Logical cores the process may run on.
    pub cores: Option<u64>,
    /// The performance cores, where the CPU has more than one kind or says.
    pub performance_cores: Option<u64>,
    /// The device's physical memory in bytes; on the web the browser's
    /// rounded figure, `navigator.deviceMemory`.
    pub memory: Option<u64>,
}

/// This machine, read now.
#[must_use]
pub fn current() -> Hardware {
    Hardware {
        os_version: os::version(),
        model: os::model(),
        arch: std::env::consts::ARCH,
        cores: os::cores(),
        performance_cores: crate::task::performance_cores().and_then(|n| u64::try_from(n).ok()),
        memory: os::memory(),
    }
}

/// `engine::device`'s record.
#[must_use]
pub fn table() -> Value {
    let hardware = current();
    let text = |s: Option<String>| s.map_or(Value::Nil, Value::text);
    let count = |n: Option<u64>| {
        n.map_or(Value::Nil, |n| {
            Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
        })
    };
    Value::Map(vec![
        (OS_VERSION.to_string(), text(hardware.os_version)),
        (MODEL.to_string(), text(hardware.model)),
        (ARCH.to_string(), Value::text(hardware.arch)),
        (CORES.to_string(), count(hardware.cores)),
        (
            PERFORMANCE_CORES.to_string(),
            count(hardware.performance_cores),
        ),
        (MEMORY.to_string(), count(hardware.memory)),
    ])
}

/// A machine with threads counts its cores the way the std library does.
#[cfg(not(target_family = "wasm"))]
mod cores {
    pub(super) fn logical() -> Option<u64> {
        std::thread::available_parallelism()
            .ok()
            .and_then(|n| u64::try_from(n.get()).ok())
    }
}

#[cfg(target_vendor = "apple")]
mod os {
    pub(super) use super::cores::logical as cores;

    /// A `sysctl` value by name, as the bytes it answers.
    fn sysctl(name: &str) -> Option<Vec<u8>> {
        let name = std::ffi::CString::new(name).ok()?;
        let mut size = 0usize;
        // SAFETY: a null buffer asks only for the size, written to `size`.
        let asked = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                std::ptr::null_mut(),
                &raw mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if asked != 0 || size == 0 {
            return None;
        }
        let mut bytes = vec![0u8; size];
        // SAFETY: the buffer holds the `size` bytes the call asks to write.
        let read = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                bytes.as_mut_ptr().cast(),
                &raw mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (read == 0).then(|| {
            bytes.truncate(size);
            bytes
        })
    }

    fn text(name: &str) -> Option<String> {
        let bytes = sysctl(name)?;
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        let text = String::from_utf8_lossy(&bytes[..end]).trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    pub(super) fn version() -> Option<String> {
        text("kern.osproductversion")
    }

    /// `hw.model` names a Mac; a phone keeps its model id in `hw.machine`.
    pub(super) fn model() -> Option<String> {
        if cfg!(target_os = "macos") {
            text("hw.model")
        } else {
            text("hw.machine")
        }
    }

    pub(super) fn memory() -> Option<u64> {
        let bytes: [u8; 8] = sysctl("hw.memsize")?.try_into().ok()?;
        Some(u64::from_ne_bytes(bytes))
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod os {
    pub(super) use super::cores::logical as cores;

    pub(super) fn memory() -> Option<u64> {
        // SAFETY: `sysconf` reads a constant of the system and touches no memory of ours.
        let (pages, page) = unsafe {
            (
                libc::sysconf(libc::_SC_PHYS_PAGES),
                libc::sysconf(libc::_SC_PAGESIZE),
            )
        };
        u64::try_from(pages)
            .ok()?
            .checked_mul(u64::try_from(page).ok()?)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn version() -> Option<String> {
        let release = std::fs::read_to_string("/etc/os-release").ok()?; // os files: the distribution's, never a game's
        release.lines().find_map(|line| {
            let value = line.strip_prefix("PRETTY_NAME=")?.trim_matches('"').trim();
            (!value.is_empty()).then(|| value.to_string())
        })
    }

    /// The firmware's product name on a PC, the device tree's model on a board.
    #[cfg(target_os = "linux")]
    pub(super) fn model() -> Option<String> {
        ["/sys/class/dmi/id/product_name", "/proc/device-tree/model"]
            .into_iter()
            .find_map(|path| {
                let text = std::fs::read_to_string(path).ok()?; // os files: the kernel's, never a game's
                let text = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
                (!text.is_empty()).then(|| text.to_string())
            })
    }

    /// A system property, as `getprop` reads it.
    #[cfg(target_os = "android")]
    fn property(name: &str) -> Option<String> {
        /// `PROP_VALUE_MAX`: the longest value a property holds, its nul included.
        const VALUE_MAX: usize = 92;
        let name = std::ffi::CString::new(name).ok()?;
        let mut value = [0u8; VALUE_MAX];
        // SAFETY: the buffer is `PROP_VALUE_MAX` bytes, the most the call writes.
        let length =
            unsafe { libc::__system_property_get(name.as_ptr(), value.as_mut_ptr().cast()) };
        let length = usize::try_from(length).ok().filter(|n| *n > 0)?;
        let text = String::from_utf8_lossy(&value[..length.min(VALUE_MAX)])
            .trim()
            .to_string();
        (!text.is_empty()).then_some(text)
    }

    #[cfg(target_os = "android")]
    pub(super) fn version() -> Option<String> {
        property("ro.build.version.release")
    }

    #[cfg(target_os = "android")]
    pub(super) fn model() -> Option<String> {
        let model = property("ro.product.model")?;
        Some(match property("ro.product.manufacturer") {
            Some(maker) if !model.to_lowercase().starts_with(&maker.to_lowercase()) => {
                format!("{maker} {model}")
            }
            _ => model,
        })
    }
}

#[cfg(windows)]
mod os {
    pub(super) use super::cores::logical as cores;

    pub(super) fn version() -> Option<String> {
        use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
        use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
        let mut info = OSVERSIONINFOW {
            dwOSVersionInfoSize: u32::try_from(std::mem::size_of::<OSVERSIONINFOW>()).ok()?,
            ..OSVERSIONINFOW::default()
        };
        // SAFETY: the struct is sized as its first field says; `RtlGetVersion`
        // answers the real version, where `GetVersionEx` answers the manifest's.
        let status = unsafe { RtlGetVersion(&raw mut info) };
        (status == 0).then(|| {
            format!(
                "{}.{}.{}",
                info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber
            )
        })
    }

    /// The firmware's product name, as the BIOS key of the registry keeps it.
    pub(super) fn model() -> Option<String> {
        use windows_sys::Win32::System::Registry::{
            HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
        };
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let key = wide(r"HARDWARE\DESCRIPTION\System\BIOS");
        let name = wide("SystemProductName");
        let mut buffer = [0u16; 256];
        let mut size = u32::try_from(std::mem::size_of_val(&buffer)).ok()?;
        // SAFETY: the key and name are nul-terminated, and `size` is the
        // buffer's length in bytes, which the call writes no further than.
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &raw mut size,
            )
        };
        if status != 0 {
            return None;
        }
        let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
        let text = String::from_utf16_lossy(&buffer[..end]).trim().to_string();
        (!text.is_empty()).then_some(text)
    }

    pub(super) fn memory() -> Option<u64> {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX {
            dwLength: u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).ok()?,
            ..MEMORYSTATUSEX::default()
        };
        // SAFETY: the struct is sized as its first field says.
        let ok = unsafe { GlobalMemoryStatusEx(&raw mut status) };
        (ok != 0).then_some(status.ullTotalPhys)
    }
}

/// A page knows its cores and a rounded memory, and nothing of the machine.
#[cfg(target_family = "wasm")]
mod os {
    fn navigator(field: &str) -> Option<f64> {
        let navigator = js_sys::Reflect::get(&js_sys::global(), &"navigator".into()).ok()?;
        js_sys::Reflect::get(&navigator, &field.into())
            .ok()?
            .as_f64()
    }

    pub(super) fn cores() -> Option<u64> {
        navigator("hardwareConcurrency")
            .filter(|n| *n >= 1.0)
            .map(|n| n as u64)
    }

    /// `deviceMemory` is in gigabytes, rounded by the browser.
    pub(super) fn memory() -> Option<u64> {
        const GIGABYTE: f64 = 1024.0 * 1024.0 * 1024.0;
        navigator("deviceMemory")
            .filter(|n| *n > 0.0)
            .map(|n| (n * GIGABYTE) as u64)
    }

    pub(super) const fn version() -> Option<String> {
        None
    }

    pub(super) const fn model() -> Option<String> {
        None
    }
}

#[cfg(not(any(
    target_vendor = "apple",
    target_os = "linux",
    target_os = "android",
    windows,
    target_family = "wasm"
)))]
mod os {
    pub(super) use super::cores::logical as cores;

    pub(super) const fn version() -> Option<String> {
        None
    }

    pub(super) const fn model() -> Option<String> {
        None
    }

    pub(super) const fn memory() -> Option<u64> {
        None
    }
}
