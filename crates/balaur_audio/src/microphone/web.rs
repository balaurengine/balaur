//! A page's microphone: `getUserMedia` into an audio worklet, which hands
//! over what it heard in blocks. The page asks the person as it opens.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use balaur_core::replay::report;
use wasm_bindgen::prelude::*;

use super::capture::Hardware;
use super::{Capture, Opened, Permission, Refusal, Take};
use crate::vocabulary::words::microphone as word;

/// `NotAllowedError` is the person's no, or the page's own policy.
const DENIED: &str = "NotAllowedError";

#[wasm_bindgen(inline_js = r#"
const worklet = `registerProcessor("balaur-microphone", class extends AudioWorkletProcessor {
  constructor() { super(); this.block = new Float32Array(2048); this.at = 0; }
  process([input]) {
    if (!input.length) return true;
    const [left, right = left] = input;
    for (let i = 0; i < left.length; i++) {
      this.block[this.at++] = left[i];
      this.block[this.at++] = right[i];
    }
    if (this.at + 2 * left.length > this.block.length) {
      this.port.postMessage(this.block.slice(0, this.at));
      this.at = 0;
    }
    return true;
  }
});`;
let named = [];
let permission = null;
let watched = false;

async function name_devices() {
  const all = await navigator.mediaDevices.enumerateDevices();
  named = all.filter((device) => device.kind === "audioinput" && device.label);
}

export function bm_devices() {
  if (!navigator.mediaDevices) return [];
  if (!watched) {
    watched = true;
    const again = () => name_devices().catch(() => {});
    navigator.mediaDevices.addEventListener("devicechange", again);
    again();
  }
  return named.map((device) => device.label);
}

export function bm_permission() {
  if (!navigator.mediaDevices) return "denied";
  if (!permission) {
    permission = { state: "prompt" };
    navigator.permissions?.query({ name: "microphone" })
      .then((status) => { permission = status; }).catch(() => {});
  }
  return permission.state;
}

export function bm_open(device, channels, on_open, on_sound, on_failed, on_lost) {
  const live = { closed: false };
  (async () => {
    if (!navigator.mediaDevices) {
      throw new Error("a page opens a microphone only over https");
    }
    const audio = {
      channelCount: channels,
      autoGainControl: false, echoCancellation: false, noiseSuppression: false,
    };
    if (device) {
      await name_devices();
      const found = named.find((one) => one.label === device);
      if (found) audio.deviceId = { exact: found.deviceId };
    }
    live.stream = await navigator.mediaDevices.getUserMedia({ audio });
    name_devices().catch(() => {});
    for (const track of live.stream.getTracks()) {
      track.onended = () => { if (!live.closed) on_lost("the microphone went away"); };
    }
    live.context = new AudioContext();
    const code = URL.createObjectURL(new Blob([worklet], { type: "text/javascript" }));
    try {
      await live.context.audioWorklet.addModule(code);
    } finally {
      URL.revokeObjectURL(code);
    }
    const node = new AudioWorkletNode(live.context, "balaur-microphone", {
      numberOfOutputs: 0, channelCount: 2, channelCountMode: "max",
    });
    node.port.onmessage = (heard) => { if (!live.closed) on_sound(heard.data); };
    live.node = node;
    live.source = live.context.createMediaStreamSource(live.stream);
    if (live.closed) return bm_close(live);
    on_open(live.context.sampleRate);
    live.source.connect(node);
    await live.context.resume();
  })().catch((err) => {
    if (live.closed) return;
    bm_close(live);
    on_failed(String(err?.name ?? ""), String(err?.message ?? err));
  });
  return live;
}

export function bm_close(live) {
  live.closed = true;
  live.stream?.getTracks().forEach((track) => track.stop());
  live.source?.disconnect();
  if (live.context && live.context.state !== "closed") live.context.close();
}
"#)]
extern "C" {
    fn bm_devices() -> Vec<String>;
    fn bm_permission() -> String;
    fn bm_open(
        device: &str,
        channels: u32,
        on_open: &Closure<dyn FnMut(f32)>,
        on_sound: &Closure<dyn FnMut(Vec<f32>)>,
        on_failed: &Closure<dyn FnMut(String, String)>,
        on_lost: &Closure<dyn FnMut(String)>,
    ) -> JsValue;
    fn bm_close(live: &JsValue);
}

/// One open microphone, and what it calls back.
struct Live {
    handle: JsValue,
    _open: Closure<dyn FnMut(f32)>,
    _sound: Closure<dyn FnMut(Vec<f32>)>,
    _failed: Closure<dyn FnMut(String, String)>,
    _lost: Closure<dyn FnMut(String)>,
}

thread_local! {
    /// The page's objects stay on its thread; what crosses is their number.
    static LIVE: RefCell<(u32, HashMap<u32, Live>)> = RefCell::default();
}

/// An open microphone by its number. Dropped, it is closed.
struct Held(u32);

impl Drop for Held {
    fn drop(&mut self) {
        let live = LIVE.with_borrow_mut(|(_, live)| live.remove(&self.0));
        if let Some(live) = live {
            bm_close(&live.handle);
        }
    }
}

impl Capture for Hardware {
    fn permission(&self) -> Permission {
        match bm_permission().as_str() {
            word::GRANTED => Permission::Granted,
            word::DENIED => Permission::Denied,
            _ => Permission::Unasked,
        }
    }

    /// Opening asks.
    fn ask(&self, reply: Sender<bool>) {
        report(&reply, true);
    }

    fn open(&self, device: &str, take: &Arc<Take>, reply: Sender<Result<Opened, Refusal>>) {
        let id = LIVE.with_borrow_mut(|(last, _)| {
            *last += 1;
            *last
        });
        let (filled, failed) = (take.clone(), reply.clone());
        let open = Closure::new(move |rate: f32| {
            filled.begin(rate as u32);
            // Dropped, and so closed, when nobody waits for it any more.
            report(&reply, Ok(Box::new(Held(id)) as Opened));
        });
        let heard = take.clone();
        let sound = Closure::new(move |samples: Vec<f32>| {
            let frames = samples.as_chunks::<2>().0;
            heard.hear(frames.iter().copied());
        });
        let failed = Closure::new(move |name: String, message: String| {
            let refusal = if name == DENIED {
                Refusal::Denied
            } else {
                Refusal::Lost(message)
            };
            report(&failed, Err(refusal));
            drop(Held(id));
        });
        let gone = take.clone();
        let lost = Closure::new(move |why: String| gone.lose(why));
        let handle = bm_open(device, take.channels(), &open, &sound, &failed, &lost);
        let live = Live {
            handle,
            _open: open,
            _sound: sound,
            _failed: failed,
            _lost: lost,
        };
        LIVE.with_borrow_mut(|(_, all)| all.insert(id, live));
    }

    fn devices(&self) -> Vec<String> {
        bm_devices()
    }
}
