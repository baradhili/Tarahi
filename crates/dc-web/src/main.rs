//! Tarahi in the browser (#511): the thin web crate around dc-ui's
//! platform seam — the same `App` as the desktop build, started
//! through eframe's web runner (wgpu: WebGPU where available,
//! WebGL2 otherwise). Build with `trunk build --release` from this
//! directory (output in `dist/web`).
//!
//! Differences from the desktop app (documented in `docs/web.md`):
//! Open reads the picked file's bytes; Save downloads the package;
//! the export pane downloads its files; the template catalog, OS
//! clipboard-image paste, and AutoRecover are native-only in v1.
//!
//! URL query flags: `?webgl` forces the WebGL2 backend (a WebGPU
//! driver workaround, the same escape hatch the desktop build's
//! `TARAHI_RENDERER=glow` gives).

#[cfg(target_arch = "wasm32")]
fn main() {
    web::start();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("tarahi-web only runs in the browser: build it with `trunk build --release` in crates/dc-web");
}

#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::JsCast as _;

    const CANVAS_ID: &str = "tarahi_canvas";
    const LOADING_ID: &str = "tarahi_loading";

    /// Start the eframe web runner on the page's canvas: wgpu device
    /// limits relaxed to the adapter's own (browsers report tighter
    /// limits than the desktop defaults request), an optional WebGL2
    /// override from `?webgl`, and the shared `App` with no startup
    /// document. The loading overlay leaves on success and turns
    /// into the failure note on error.
    pub fn start() {
        wasm_bindgen_futures::spawn_local(async {
            let Some(document) = web_sys::window().and_then(|w| w.document()) else {
                return;
            };
            let Some(canvas) = document
                .get_element_by_id(CANVAS_ID)
                .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            else {
                return;
            };
            let mut options = eframe::WebOptions::default();
            if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) =
                &mut options.wgpu_options.wgpu_setup
            {
                let default_descriptor = std::sync::Arc::clone(&setup.device_descriptor);
                setup.device_descriptor = std::sync::Arc::new(move |adapter| {
                    let mut descriptor = default_descriptor(adapter);
                    descriptor.required_limits = descriptor
                        .required_limits
                        .or_worse_values_from(&adapter.limits());
                    descriptor
                });
            }
            if query().contains("webgl") {
                if let eframe::egui_wgpu::WgpuSetup::CreateNew(create) =
                    &mut options.wgpu_options.wgpu_setup
                {
                    create.instance_descriptor.backends = eframe::wgpu::Backends::GL;
                }
            }
            let result = eframe::WebRunner::new()
                .start(
                    canvas,
                    options,
                    Box::new(move |cc| Ok(Box::new(dc_ui::app::App::new(cc, None)))),
                )
                .await;
            if let Some(el) = document.get_element_by_id(LOADING_ID) {
                match result {
                    Ok(()) => el.remove(),
                    Err(e) => el.set_inner_html(&format!(
                        "<p>Tarahi failed to start: {e:?}</p><p>A browser with WebGPU or WebGL2 is required.</p>"
                    )),
                }
            }
        });
    }

    fn query() -> String {
        web_sys::window()
            .and_then(|w| w.location().search().ok())
            .unwrap_or_default()
    }
}
