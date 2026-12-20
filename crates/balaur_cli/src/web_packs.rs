//! A page's named packs: the ones the start needs fetched before the engine
//! boots, the others when the engine asks for them.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use balaur::packs::{Delivery, Load, NamedPacks, OpenFn};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::web::beside;

/// What opens the packs `default` lists, each beside the URL it came from.
///
/// # Errors
/// If the list does not read, or a pack the start needs does not arrive.
pub(crate) async fn opener(default: &balaur::Pack, fetched_from: &str) -> Result<OpenFn, JsValue> {
    let list = NamedPacks::of(default).map_err(crate::web::err)?;
    // Every request leaves before the first answer is waited for.
    let mut started = Vec::new();
    for pack in list.packs.iter().filter(|pack| pack.load == Load::Start) {
        let url = beside(fetched_from, &pack.file);
        // copy: the answer is kept under the name past the list.
        started.push((pack.file.clone(), request(&url)?, url));
    }
    let mut at_start = BTreeMap::new();
    for (file, request, url) in started {
        let bytes = body(request, |_, _| {})
            .await
            .map_err(|why| JsValue::from_str(&refused(&url, &why)))?;
        at_start.insert(file, bytes);
    }
    let at_start = RefCell::new(at_start);
    let fetched_from = fetched_from.to_string();
    Ok(Rc::new(move |file: &str, delivery: Delivery| {
        if let Some(bytes) = at_start.borrow_mut().remove(file) {
            delivery.done(Ok(std::sync::Arc::new(bytes)));
            return;
        }
        let url = beside(&fetched_from, file);
        wasm_bindgen_futures::spawn_local(async move {
            let fetched = match request(&url) {
                Ok(request) => {
                    let progress = |received, total| delivery.progress(received, total);
                    body(request, progress).await
                }
                Err(why) => Err(why),
            };
            delivery.done(match fetched {
                Ok(bytes) => Ok(std::sync::Arc::new(bytes)),
                Err(why) => Err(anyhow::anyhow!(refused(&url, &why))),
            });
        });
    }))
}

fn request(url: &str) -> Result<JsFuture, JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    Ok(JsFuture::from(window.fetch_with_str(url)))
}

/// What a page threw over `url`, as words.
fn refused(url: &str, why: &JsValue) -> String {
    let said = why
        .as_string()
        .or_else(|| {
            why.dyn_ref::<js_sys::Error>()
                .map(|e| String::from(e.message()))
        })
        .unwrap_or_else(|| format!("{why:?}"));
    format!("{url}: {said}")
}

/// A response's bytes, `progress` told of each part with what came so far and
/// the whole.
async fn body(request: JsFuture, progress: impl Fn(u64, Option<u64>)) -> Result<Vec<u8>, JsValue> {
    let response: web_sys::Response = request.await?.dyn_into()?;
    if !response.ok() {
        return Err(JsValue::from_str(&format!("HTTP {}", response.status())));
    }
    let headers = response.headers();
    // The length a server gives is of what it sends, compressed or not; the
    // parts are of what that unpacks to.
    let total = match headers.get("content-encoding")? {
        Some(_) => None,
        None => headers
            .get("content-length")?
            .and_then(|length| length.parse::<u64>().ok()),
    };
    let mut bytes = Vec::new();
    let Some(stream) = response.body() else {
        return Ok(bytes);
    };
    let reader: web_sys::ReadableStreamDefaultReader = stream.get_reader().dyn_into()?;
    loop {
        let part = JsFuture::from(reader.read()).await?;
        if js_sys::Reflect::get(&part, &JsValue::from_str("done"))?.is_truthy() {
            return Ok(bytes);
        }
        let part: js_sys::Uint8Array =
            js_sys::Reflect::get(&part, &JsValue::from_str("value"))?.dyn_into()?;
        let at = bytes.len();
        bytes.resize(at + part.length() as usize, 0);
        part.copy_to(&mut bytes[at..]);
        progress(bytes.len() as u64, total);
    }
}
