//! The #511 platform seam: everything that differs between the
//! desktop app and the browser (wasm32) build behind one module, so
//! the shell code stays target-free. Three pieces live here:
//!
//! - [`Picked`]: what a file dialog resolved to — a real path
//!   (native picker) or the picked file's name and bytes (the
//!   browser picker hands over bytes, not paths; there is no
//!   filesystem to read later).
//! - [`is_web`]: the one boolean the shell needs for gating native
//!   surface (the Browse button, the gallery's catalog section).
//! - The wasm half (`download`, `spawn_pick`, `open_url`,
//!   `note_app_context`): the browser implementations of save
//!   (web-sys Blob + anchor download, the storytold gridcraft
//!   `host_save.rs` pattern reimplemented from evidence), open
//!   (rfd's async JS dialogs — the sync API is unusable on wasm),
//!   and link opening (`window.open` with `noopener`).
//!
//! The wasm build swaps `std::time::Instant` for `web_time::Instant`
//! throughout the app (std's panics on wasm32-unknown-unknown) — that
//! substitution is a Cargo-level concern, not a seam function.

use std::path::PathBuf;

/// Whether this build runs in the browser (wasm32). The desktop
/// features gated on this: the OS clipboard-image paste, the
/// template-catalog download, the export Browse button (the browser
/// save dialog IS the download bar), and the OS theme detection
/// (the web build starts in the light theme).
pub fn is_web() -> bool {
    cfg!(target_arch = "wasm32")
}

/// What a file dialog resolved to.
pub enum Picked {
    /// The native picker's result: a filesystem path to read or write.
    Path(PathBuf),
    /// The browser picker's result: the picked file's name and its
    /// bytes, read before the picker's file handle went away. The
    /// name doubles as the pseudo-path (Save names the download
    /// after it; the document's "path" is just its display name).
    Bytes { name: String, bytes: Vec<u8> },
}

/// Persist the edited document: to `path` on disk (native — dc-core's
/// crash-safe atomic write), or as a browser download under the
/// path's file name (web, #511 — the browser's download bar is the
/// save dialog). One formatted error string either way.
pub fn write_document(ed: &dc_core::Editor, path: &std::path::Path) -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "drawing.vsdx".into());
        let mut buf = Vec::new();
        vsdx::write::save_with(&ed.doc, &mut std::io::Cursor::new(&mut buf))
            .map_err(|e| format!("{e:#}"))?;
        download(&name, &buf)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        ed.save_as(path).map_err(|e| format!("{e:#}"))
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use super::Picked;
    use std::sync::mpsc::Sender;
    use std::sync::OnceLock;

    use egui::Context;
    use wasm_bindgen::JsCast as _;

    /// The app's egui context, noted once at construction so a picker
    /// future landing between frames can request the repaint that
    /// drains its result (egui web only paints on request).
    static APP_CONTEXT: OnceLock<Context> = OnceLock::new();

    /// Record the app context for [`repaint`] (called from
    /// `App::new` before the first frame).
    pub fn note_app_context(ctx: &Context) {
        let _ = APP_CONTEXT.set(ctx.clone());
    }

    fn repaint() {
        if let Some(ctx) = APP_CONTEXT.get() {
            ctx.request_repaint();
        }
    }

    /// The browser file picker (rfd's async JS dialogs): one optional
    /// filter group, the picked file read to bytes before the future
    /// ends — the handle is worthless after it. `None` = cancelled.
    async fn pick(filters: Option<(&str, &[&str])>) -> Option<(String, Vec<u8>)> {
        let mut dlg = rfd::AsyncFileDialog::new();
        if let Some((label, exts)) = filters {
            dlg = dlg.add_filter(label, exts);
        }
        let file = dlg.pick_file().await?;
        Some((file.file_name(), file.read().await))
    }

    /// Arm the async picker and deliver its result over the app's
    /// dialog channel, then repaint so the poll lands. `label` =
    /// `None` offers any file (the Hyperlinks address browse).
    pub fn spawn_pick(label: Option<String>, exts: Vec<String>, tx: Sender<Option<Picked>>) {
        wasm_bindgen_futures::spawn_local(async move {
            let picked = match label {
                // The owned Strings live in the future; the borrows
                // are built inside it.
                Some(label) => {
                    let exts: Vec<&str> = exts.iter().map(String::as_str).collect();
                    pick(Some((label.as_str(), &exts))).await
                }
                None => pick(None).await,
            };
            let _ = tx.send(picked.map(|(name, bytes)| Picked::Bytes { name, bytes }));
            repaint();
        });
    }

    /// The download MIME per file extension — browsers key nothing
    /// critical on it (the `download` attribute names the file), but
    /// a truthful type serves any host that intercepts the download.
    fn mime_for(name: &str) -> &'static str {
        match name
            .rsplit('.')
            .next()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("vsdx") => "application/vnd.ms-visio.drawing.main+xml",
            Some("vstx") => "application/vnd.ms-visio.template.main+xml",
            Some("vssx") => "application/vnd.ms-visio.stencil.main+xml",
            Some("svg") => "image/svg+xml",
            Some("png") => "image/png",
            Some("pdf") => "application/pdf",
            _ => "application/octet-stream",
        }
    }

    /// Save in the browser: a Blob object URL behind a hidden anchor
    /// with `download` set — the standard programmatic-download
    /// shape, working from any origin the app is served from.
    pub fn download(name: &str, bytes: &[u8]) -> Result<(), String> {
        let js = |e: wasm_bindgen::JsValue| format!("{e:?}");
        let window = web_sys::window().ok_or("no window")?;
        let document = window.document().ok_or("no document")?;
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type(mime_for(name));
        let blob =
            web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts).map_err(js)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(js)?;
        let anchor: web_sys::HtmlAnchorElement = document
            .create_element("a")
            .map_err(js)?
            .dyn_into()
            .map_err(|_| "not an anchor".to_string())?;
        anchor.set_href(&url);
        anchor.set_download(name);
        anchor.style().set_property("display", "none").map_err(js)?;
        let body = document.body().ok_or("no body")?;
        body.append_child(&anchor).map_err(js)?;
        anchor.click();
        anchor.remove();
        // The URL must outlive the click; revoke late rather than
        // never (ten seconds is far past any browser's pickup).
        let revoke = wasm_bindgen::closure::Closure::once_into_js(move || {
            web_sys::Url::revoke_object_url(&url).ok();
        });
        window
            .set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 10_000)
            .map_err(js)?;
        Ok(())
    }

    /// Follow a link in the browser: `window.open` with `noopener,
    /// noreferrer` — as a window FEATURE, not inside the target
    /// string, so the new browsing context cannot hold a reference
    /// back to the editor window.
    pub fn open_url(url: &str) -> Result<(), String> {
        let window = web_sys::window().ok_or("no window")?;
        window
            .open_with_url_and_target_and_features(url, "_blank", "noopener,noreferrer")
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
pub use web::{download, note_app_context, open_url, spawn_pick};
