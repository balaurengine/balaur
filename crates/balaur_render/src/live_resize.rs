//! A Mac window's frames while a drag resizes it. AppKit shows the new size
//! at once and stretches the last frame over it until the next is presented,
//! so a frame drawn inside a resize is presented with the resize itself.

/// Present the window's frames with `AppKit`'s own changes to the window, or
/// as each is ready, the quicker way.
#[cfg(target_os = "macos")]
pub(crate) fn present_with_window(on: bool) {
    let layer = crate::titlebar::app_window()
        .and_then(|(_, window)| window.contentView())
        .and_then(|view| view.layer())
        .and_then(|layer| metal_layer(&layer));
    if let Some(layer) = layer {
        layer.setPresentsWithTransaction(on);
    }
}

/// The layer the GPU draws into: `layer` itself, or the one wgpu put in it.
#[cfg(target_os = "macos")]
fn metal_layer(
    layer: &objc2_quartz_core::CALayer,
) -> Option<objc2::rc::Retained<objc2_quartz_core::CAMetalLayer>> {
    use objc2::Message;
    if let Some(metal) = layer.downcast_ref::<objc2_quartz_core::CAMetalLayer>() {
        return Some(metal.retain());
    }
    // SAFETY: read on the main thread, which alone changes the window's layers.
    let within = unsafe { layer.sublayers() }?;
    within.iter().find_map(|layer| metal_layer(&layer))
}

#[cfg(not(target_os = "macos"))]
pub(crate) const fn present_with_window(_: bool) {}
