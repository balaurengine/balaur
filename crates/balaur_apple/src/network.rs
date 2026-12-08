//! Whether the device has a network, by Network framework's path monitor:
//! its handler runs on a dispatch queue whenever the path changes, and once
//! as it starts, and each word becomes `balaur_platform`'s network arrival.

use std::ffi::c_void;
use std::sync::Once;

use block2::RcBlock;

/// `nw_path_status_satisfied`: a path the system can send on.
const SATISFIED: i32 = 1;
/// `QOS_CLASS_UTILITY`, for a queue that only says what changed.
const UTILITY: isize = 0x11;

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_path_monitor_create() -> *mut c_void;
    fn nw_path_monitor_set_update_handler(
        monitor: *mut c_void,
        handler: &block2::Block<dyn Fn(*mut c_void)>,
    );
    fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
    fn nw_path_monitor_start(monitor: *mut c_void);
    fn nw_path_get_status(path: *mut c_void) -> i32;
}

unsafe extern "C" {
    fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
}

static WATCHING: Once = Once::new();

/// Start the monitor, once for the process; it runs as long as the process.
pub(crate) fn watch() {
    WATCHING.call_once(|| {
        let changed = RcBlock::new(|path: *mut c_void| {
            // SAFETY: the monitor hands its handler a path alive for the call.
            let online = unsafe { nw_path_get_status(path) } == SATISFIED;
            crate::queue::push_device(balaur_platform::network::arrival(online));
            balaur_core::wake::wake();
        });
        // SAFETY: the monitor copies the handler and keeps it; the global
        // queue is the system's own; the monitor is never released, as it
        // watches until the process ends.
        unsafe {
            let monitor = nw_path_monitor_create();
            if monitor.is_null() {
                tracing::warn!("no network path monitor: the network stays unknown");
                return;
            }
            nw_path_monitor_set_update_handler(monitor, &changed);
            nw_path_monitor_set_queue(monitor, dispatch_get_global_queue(UTILITY, 0));
            nw_path_monitor_start(monitor);
        }
    });
}
