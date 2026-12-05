//! The browser's side of Move: today's date, pictures picked from the
//! phone (shrunk before they are sent) and the Health Connect upload.

use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = "
export function local_today() {
  const d = new Date();
  const two = (n) => String(n).padStart(2, '0');
  return d.getFullYear() + '-' + two(d.getMonth() + 1) + '-' + two(d.getDate());
}
// The file chosen in `input`, drawn no larger than `max` pixels a side and
// sent as a JPEG: phone photos are 5-12 MB, far more than a scan sheet or a
// progress picture needs. Resolves to JSON {mime, data} (base64), or '' when
// nothing was chosen.
export function picked_picture(input, max) {
  return new Promise((resolve, reject) => {
    const file = input.files && input.files[0];
    if (!file) return resolve('');
    const reader = new FileReader();
    reader.onerror = () => reject('The picture could not be read.');
    reader.onload = () => {
      const img = new Image();
      img.onerror = () => reject('That file is not a picture this browser can open.');
      img.onload = () => {
        const scale = Math.min(1, max / Math.max(img.width, img.height));
        const canvas = document.createElement('canvas');
        canvas.width = Math.round(img.width * scale);
        canvas.height = Math.round(img.height * scale);
        const ctx = canvas.getContext('2d');
        ctx.fillStyle = '#fff';
        ctx.fillRect(0, 0, canvas.width, canvas.height);
        ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
        const url = canvas.toDataURL('image/jpeg', 0.88);
        resolve(JSON.stringify({ mime: 'image/jpeg', data: url.slice(url.indexOf(',') + 1) }));
      };
      img.src = reader.result;
    };
    reader.readAsDataURL(file);
  });
}
export function clear_input(input) { input.value = ''; }
// The file chosen in `input`, sent whole to `path`. Resolves to the
// server's JSON answer as text.
export async function upload_picked(input, path) {
  const file = input.files && input.files[0];
  if (!file) throw 'Choose the export file first.';
  let r;
  try {
    r = await fetch(path, { method: 'POST', body: file });
  } catch (_) {
    throw 'The upload did not reach the server.';
  }
  if (r.status === 413) throw 'The export is too large to upload (96 MB at most).';
  const body = await r.text();
  if (!r.ok) {
    let why = body;
    try { why = JSON.parse(body); } catch (_) {}
    throw typeof why === 'string' && why ? why : 'The server refused the upload.';
  }
  return body;
}
export function set_accent(name) { document.documentElement.dataset.accent = name; }
export function set_title(title) { document.title = title; }
export function host_name() { return location.hostname; }
export function hash() { return location.hash; }
export function set_hash(value) {
  if (location.hash === value || (!value && !location.hash)) return;
  history.pushState(null, '', value || location.pathname + location.search);
}
")]
extern "C" {
    /// Today on this device, `YYYY-MM-DD`.
    pub fn local_today() -> String;
    #[wasm_bindgen(catch)]
    pub async fn picked_picture(
        input: &web_sys::HtmlInputElement,
        max: u32,
    ) -> Result<JsValue, JsValue>;
    pub fn clear_input(input: &web_sys::HtmlInputElement);
    #[wasm_bindgen(catch)]
    pub async fn upload_picked(
        input: &web_sys::HtmlInputElement,
        path: &str,
    ) -> Result<JsValue, JsValue>;
    pub fn set_accent(name: &str);
    pub fn set_title(title: &str);
    pub fn host_name() -> String;
    pub fn hash() -> String;
    pub fn set_hash(value: &str);
}

/// A rejected promise's reason as text.
pub fn reason(error: &JsValue) -> String {
    error
        .as_string()
        .unwrap_or_else(|| "Something went wrong in the browser.".to_owned())
}
