//! The browser entry point.
//!
//! `scripts/package_runtime.sh web` builds this binary for
//! `wasm32-unknown-unknown` and runs wasm-bindgen over it; the page it ships
//! with imports `balaur.js` and calls [`start`] with the id of a `<canvas>`
//! and the URL of a `.bpak`. The pack is fetched, decoded and booted exactly
//! as `boot_pack` boots an embedded one on desktop, on the windowed loop —
//! spawned rather than blocked on, since a page may never block.
use std::path::Path;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

/// The panic hook and the log capture, installed once when the page
/// instantiates the module.
///
/// Not per entry point: the page reaches `import_project_files` and
/// `delete_project` before it boots an engine, and a panic with no hook in
/// place surfaces as `RuntimeError: unreachable` carrying no message at all.
#[wasm_bindgen(start)]
fn on_load() {
    console_error_panic_hook::set_once();
    balaur::logbuf::capture(tracing::level_filters::LevelFilter::INFO);
}

/// Fetch `pack_url` and run it on the canvas with id `canvas_id`. Resolves
/// when the game quits; rejects with the error's message when it cannot
/// start — a bad URL, a pack the engine cannot decode, no GPU adapter.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub async fn start(canvas_id: String, pack_url: String) -> Result<(), JsValue> {
    drawable()?;
    let fetched_from = on_this_page(&pack_url);
    let bytes = fetch_bytes(&fetched_from).await?;
    // The pack's URL names the game on this origin: the user directory an
    // earlier visit kept under it comes back before the first scene loads.
    let fs = crate::web_store::ProjectFs::open(&format!("game:{pack_url}"), Path::new(USER_DATA))
        .await?;
    fs.install();
    balaur::files::set_default(fs);
    let source: balaur::PackBytes = std::sync::Arc::new(bytes);
    let pack = balaur::Pack::decode_in_place(&source).map_err(err)?;
    let open = crate::web_packs::opener(&pack, &fetched_from).await?;
    let config = balaur::AppConfig::packed(pack).with_packs(open);
    Box::pin(balaur::boot_packed_on_canvas(config, &canvas_id))
        .await
        .map_err(err)
}

/// Where a page keeps its WebGPU entry point: `navigator.gpu`.
const NAVIGATOR: &str = "navigator";
const GPU: &str = "gpu";

/// A page without WebGPU draws only through the WebGL2 fallback, which a
/// build without `webgl` leaves out: say so, rather than fail on no adapter.
fn drawable() -> Result<(), JsValue> {
    if cfg!(feature = "webgl") {
        return Ok(());
    }
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    let navigator = js_sys::Reflect::get(&window, &JsValue::from_str(NAVIGATOR))?;
    if js_sys::Reflect::get(&navigator, &JsValue::from_str(GPU))?.is_undefined() {
        return Err(JsValue::from_str(
            "this browser has no WebGPU, and this game's runtime has no WebGL2 fallback",
        ));
    }
    Ok(())
}

/// `url` against the page as it was when the game started: a game that moves
/// the address (`browser::replace_location`) fetches its named packs from
/// where the page was opened, not from where it moved to.
fn on_this_page(url: &str) -> String {
    web_sys::window()
        .and_then(|window| window.location().href().ok())
        .and_then(|page| web_sys::Url::new_with_base(url, &page).ok())
        .map_or_else(|| url.to_string(), |resolved| resolved.href())
}

/// `file` in the directory of the URL `of` names.
pub(crate) fn beside(of: &str, file: &str) -> String {
    match of.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/{file}"),
        None => file.to_string(),
    }
}

/// Where a packed game's user directory lands on a platform with no data
/// directory: `user_data` under the project root, which for a pack is `.`.
/// The one directory a running game writes, and so the one that is kept.
const USER_DATA: &str = "user_data";

#[allow(
    clippy::needless_pass_by_value,
    reason = "the argument of `map_err`, which hands the error over"
)]
pub(crate) fn err(e: anyhow::Error) -> JsValue {
    JsValue::from_str(&format!("{e:#}"))
}

pub(crate) async fn fetch_bytes(url: &str) -> Result<Vec<u8>, JsValue> {
    let fetched = match request(url) {
        Ok(request) => whole(request).await,
        Err(why) => Err(why),
    };
    fetched.map_err(|why| JsValue::from_str(&refused(url, &why)))
}

/// Send for `url`. The request leaves now, whenever its answer is awaited.
pub(crate) fn request(url: &str) -> Result<JsFuture, JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    Ok(JsFuture::from(window.fetch_with_str(url)))
}

/// The answer to a [`request`], unless it is an error's.
pub(crate) async fn answer(request: JsFuture) -> Result<web_sys::Response, JsValue> {
    let response: web_sys::Response = request.await?.dyn_into()?;
    if response.ok() {
        return Ok(response);
    }
    Err(JsValue::from_str(&format!("HTTP {}", response.status())))
}

/// Every byte a [`request`] brings.
pub(crate) async fn whole(request: JsFuture) -> Result<Vec<u8>, JsValue> {
    let buffer = JsFuture::from(answer(request).await?.array_buffer()?).await?;
    Ok(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// What a page threw over `url`, as words.
pub(crate) fn refused(url: &str, why: &JsValue) -> String {
    let said = why
        .as_string()
        .or_else(|| {
            why.dyn_ref::<js_sys::Error>()
                .map(|e| String::from(e.message()))
        })
        .unwrap_or_else(|| format!("{why:?}"));
    format!("{url}: {said}")
}
