# Forks

Every crate the workspace takes from a fork rather than crates.io: the root
`Cargo.toml`'s `[patch.crates-io]` pins it, `deny.toml`'s `allow-git` admits
it. A fork goes when upstream carries its change and the workspace moves to
that release.

| Crate | Fork, branch | On | What it changes | Upstream |
|---|---|---|---|---|
| kiss3d | `Ughuuu/kiss3d`, `balaur-wrapped-surface` | master | the engine's window loop, platforms, egui, 2D, post-processing, the opaque web canvas, IME events, UIKit's safe area | dimforge/kiss3d#411 (open) |
| cosmic-text | `Ughuuu/cosmic-text`, `balaur-harfrust-0.12` | 0.19.0 | built on the harfrust and skrifa epaint uses, so one copy of each links | not offered |
| egui, egui-wgpu, epaint, epaint_default_fonts, emath, ecolor | `Ughuuu/egui`, `balaur-zeno-glyphs` | 0.37.0 | outline glyphs filled by zeno; vello_cpu only behind `color_fonts` (1.4 MB less on the web); a scroll offset set by code stops the fling and stays inside the content; `ScrollArea::content_drag`, a drag the caller tracks | not offered |
| accesskit, accesskit_consumer, accesskit_android | `balaurengine/accesskit`, `balaur-android9-loader` | accesskit_android 0.10.0 | the Java delegate's dex loads under the system class loader: under a null parent Android 8 and 9 resolve no framework class and the game aborts as AccessKit starts. accesskit and accesskit_consumer come along unchanged, so one copy of each links | AccessKit/accesskit#880 (open) |
