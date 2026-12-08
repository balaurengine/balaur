//! Whether a desktop has a network, by the OS's own word, for
//! `device::network()`: Windows' connectivity hint and Linux's route
//! changes. Each OS calls back when it changes; nothing is asked on a timer.
//! A watcher thread keeps what it heard here, and the platform's pump hands
//! it on as arrivals.
//!
//! Unverified: written without a run on either OS (2026-12-07). The tests
//! move the network through the stand-in, never through this.

use std::sync::Mutex;
use std::sync::mpsc::Sender;

use crate::PlatformEvent;

/// What the watcher heard since the last pump, oldest first.
static HEARD: Mutex<Vec<bool>> = Mutex::new(Vec::new());
static WATCHING: std::sync::Once = std::sync::Once::new();

/// What the OS said since the last frame, as arrivals; the watcher starts
/// on the first call.
pub(crate) fn pump(report: &Sender<PlatformEvent>) {
    WATCHING.call_once(watch);
    let said = std::mem::take(
        &mut *HEARD
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    for online in said {
        balaur_core::replay::report(report, crate::network::arrival(online));
    }
}

/// What the OS said during a replay is not this run's to deliver.
pub(crate) fn discard() {
    HEARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}

fn heard(online: bool) {
    HEARD
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(online);
    balaur_core::wake::wake();
}

/// Windows (10 2004 and later): the connectivity hint, said once at once
/// and again on each change. No network, or one that reaches only the
/// local link, is offline.
#[cfg(windows)]
fn watch() {
    use windows_sys::Win32::Foundation::{HANDLE, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::NotifyNetworkConnectivityHintChange;
    use windows_sys::Win32::Networking::WinSock::{
        NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintLocalAccess,
        NetworkConnectivityLevelHintNone,
    };

    unsafe extern "system" fn changed(
        _context: *const core::ffi::c_void,
        hint: NL_NETWORK_CONNECTIVITY_HINT,
    ) {
        let level = hint.ConnectivityLevel;
        heard(
            level != NetworkConnectivityLevelHintNone
                && level != NetworkConnectivityLevelHintLocalAccess,
        );
    }

    let mut handle: HANDLE = std::ptr::null_mut();
    // SAFETY: the callback is a plain function that touches only `HEARD`;
    // the handle is kept for the process's life, so it is never cancelled.
    let status = unsafe {
        NotifyNetworkConnectivityHintChange(Some(changed), std::ptr::null(), 1, &raw mut handle)
    };
    if status != NO_ERROR {
        tracing::warn!(
            status,
            "network: no connectivity hint on this Windows; device::network() stays unknown"
        );
    }
}

/// Linux: a route socket that hears every link and route change, read on a
/// thread of its own. Online while a route leads off this machine: a
/// default route on an interface other than the loopback.
#[cfg(target_os = "linux")]
fn watch() {
    let spawned = std::thread::Builder::new()
        .name("balaur-network".into())
        .spawn(|| {
            if let Err(err) = listen() {
                tracing::warn!(%err, "network: no route socket; device::network() stays unknown");
            }
        });
    if let Err(err) = spawned {
        tracing::warn!(%err, "network: no thread for the route socket");
    }
}

#[cfg(target_os = "linux")]
fn listen() -> std::io::Result<()> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    // SAFETY: plain socket calls on a descriptor this function owns.
    let fd = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_CLOEXEC,
            libc::NETLINK_ROUTE,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `fd` was just made and is owned here alone.
    let socket = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: a zeroed `sockaddr_nl` is a valid one before its fields are set.
    let mut address: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    address.nl_family = libc::AF_NETLINK as libc::sa_family_t;
    address.nl_groups =
        (libc::RTMGRP_LINK | libc::RTMGRP_IPV4_ROUTE | libc::RTMGRP_IPV6_ROUTE) as u32;
    // SAFETY: `address` is a whole `sockaddr_nl` and its size is passed.
    let bound = unsafe {
        libc::bind(
            socket.as_raw_fd(),
            (&raw const address).cast(),
            std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    };
    if bound < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut last = routed();
    heard(last);
    let mut buffer = [0u8; 8192];
    loop {
        // SAFETY: `buffer` is writable for its whole length.
        let read = unsafe {
            libc::recv(
                socket.as_raw_fd(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                0,
            )
        };
        if read < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        let now = routed();
        if now != last {
            last = now;
            heard(now);
        }
    }
}

/// The loopback interface, as the kernel names it.
#[cfg(target_os = "linux")]
const LOOPBACK: &str = "lo";

/// Whether a default route leaves through an interface other than the
/// loopback, IPv4 or IPv6, as the kernel's route tables list them.
#[cfg(target_os = "linux")]
fn routed() -> bool {
    let v4 = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let by_v4 = v4.lines().skip(1).any(|line| {
        let mut fields = line.split_whitespace();
        let iface = fields.next().unwrap_or(LOOPBACK);
        fields.next() == Some("00000000") && iface != LOOPBACK
    });
    let v6 = std::fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
    let by_v6 = v6.lines().any(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        fields.len() >= 10
            && fields[0].bytes().all(|b| b == b'0')
            && fields[1] == "00"
            && fields[9] != LOOPBACK
    });
    by_v4 || by_v6
}
