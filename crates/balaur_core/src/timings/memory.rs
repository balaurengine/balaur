//! What the process holds, read from each platform's own counters.

/// A field of `statm`, which counts in pages, in bytes: the second is the
/// resident set, the third its part that is files mapped in or memory shared
/// with other processes.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn statm_bytes(field: usize) -> Option<u64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?; // os files: the kernel's, never a game's
    let pages: u64 = statm.split_whitespace().nth(field)?.parse().ok()?;
    // SAFETY: `sysconf` reads a constant of the system and touches no memory of ours.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    Some(pages * u64::try_from(page).ok()?)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn resident() -> Option<u64> {
    statm_bytes(1)
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(super) fn resident() -> Option<u64> {
    use mach2::task_info::{MACH_TASK_BASIC_INFO, MACH_TASK_BASIC_INFO_COUNT};
    let mut info = std::mem::MaybeUninit::<mach2::task_info::mach_task_basic_info>::zeroed();
    let mut count = MACH_TASK_BASIC_INFO_COUNT;
    // SAFETY: the buffer is a zeroed `mach_task_basic_info` of the count
    // passed, which is what `MACH_TASK_BASIC_INFO` fills.
    let answered = unsafe {
        mach2::task::task_info(
            mach2::traps::mach_task_self(),
            MACH_TASK_BASIC_INFO,
            info.as_mut_ptr().cast(),
            &raw mut count,
        )
    };
    if answered != mach2::kern_return::KERN_SUCCESS {
        return None;
    }
    // SAFETY: `task_info` succeeded, so it filled the struct.
    Some(unsafe { info.assume_init() }.resident_size)
}

#[cfg(windows)]
pub(super) fn resident() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut counters = std::mem::MaybeUninit::<PROCESS_MEMORY_COUNTERS>::zeroed();
    let size = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS>()).ok()?;
    // SAFETY: the buffer is a zeroed `PROCESS_MEMORY_COUNTERS` of the size
    // passed, and the pseudo handle of the current process needs no closing.
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), counters.as_mut_ptr(), size) };
    if ok == 0 {
        return None;
    }
    // SAFETY: the call succeeded, so it filled the struct.
    let counters = unsafe { counters.assume_init() };
    u64::try_from(counters.WorkingSetSize).ok()
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "ios",
    windows
)))]
pub(super) fn resident() -> Option<u64> {
    None
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) fn detail() -> Option<super::Memory> {
    // `status` names the resident set and its high-water mark in kB.
    let status = std::fs::read_to_string("/proc/self/status").ok()?; // os files: the kernel's, never a game's
    let field = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
            .map(|kb| kb * 1024)
    };
    Some(super::Memory {
        used: field("VmRSS:").or_else(resident)?,
        peak: field("VmHWM:"),
        left: None,
        graphics: None,
        files: statm_bytes(2),
    })
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(super) fn detail() -> Option<super::Memory> {
    use mach2::task_info::{TASK_VM_INFO, task_vm_info};
    let mut info = std::mem::MaybeUninit::<task_vm_info>::zeroed();
    let mut count = u32::try_from(
        std::mem::size_of::<task_vm_info>() / std::mem::size_of::<mach2::vm_types::natural_t>(),
    )
    .ok()?;
    // SAFETY: the buffer is a zeroed `task_vm_info` of the count passed;
    // an older kernel fills fewer of its words and says how many.
    let answered = unsafe {
        mach2::task::task_info(
            mach2::traps::mach_task_self(),
            TASK_VM_INFO,
            info.as_mut_ptr().cast(),
            &raw mut count,
        )
    };
    if answered != mach2::kern_return::KERN_SUCCESS {
        return None;
    }
    // SAFETY: `task_info` succeeded and zeroed words stand for the rest.
    let info = unsafe { info.assume_init() };
    // A field is the kernel's only when the words it answered reach past it.
    let filled = count as usize * std::mem::size_of::<mach2::vm_types::natural_t>();
    let reached = |end: usize| end <= filled;
    let peak = reached(std::mem::offset_of!(task_vm_info, ledger_phys_footprint_peak) + 8)
        .then(|| u64::try_from(info.ledger_phys_footprint_peak).ok())
        .flatten();
    let graphics = reached(std::mem::offset_of!(task_vm_info, ledger_tag_graphics_footprint) + 8)
        .then(|| u64::try_from(info.ledger_tag_graphics_footprint).ok())
        .flatten();
    // Zero where the OS sets no limit: a Mac.
    let left = reached(std::mem::offset_of!(task_vm_info, limit_bytes_remaining) + 8)
        .then_some(info.limit_bytes_remaining)
        .filter(|left| *left > 0);
    Some(super::Memory {
        used: info.phys_footprint,
        peak,
        left,
        graphics,
        files: None,
    })
}

#[cfg(windows)]
pub(super) fn detail() -> Option<super::Memory> {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut counters = std::mem::MaybeUninit::<PROCESS_MEMORY_COUNTERS>::zeroed();
    let size = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS>()).ok()?;
    // SAFETY: as in `resident`.
    let ok = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), counters.as_mut_ptr(), size) };
    if ok == 0 {
        return None;
    }
    // SAFETY: the call succeeded, so it filled the struct.
    let counters = unsafe { counters.assume_init() };
    Some(super::Memory {
        used: u64::try_from(counters.WorkingSetSize).ok()?,
        peak: u64::try_from(counters.PeakWorkingSetSize).ok(),
        left: None,
        graphics: None,
        files: None,
    })
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "ios",
    windows
)))]
pub(super) fn detail() -> Option<super::Memory> {
    None
}
