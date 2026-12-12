//! Launch the Tarahi desktop app: `dc-ui [file.vsdx|vstx|vssx]`.
//! Desktop-only — the browser entry point is the `dc-web` crate
//! (#511); this stub keeps a stray `--target wasm32` build of the
//! package coherent instead of failing on `eframe::run_native`.

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    if let Err(error) = run() {
        // A GUI launch has no console, so the failure must not exit
        // silently (#422): the last renderer error reaches the user as
        // a dialog, and stderr keeps the same text for bug reports.
        eprintln!("{error}");
        rfd::MessageDialog::new()
            .set_title(dc_ui::i18n::strs().msg_about_name())
            .set_level(rfd::MessageLevel::Error)
            .set_description(dc_ui::i18n::strs().msg_launch_renderer_failed(error.to_string()))
            .show();
        std::process::exit(1);
    }
}

/// Run the app: the preferred renderer first, then the other one once.
///
/// Older graphics drivers (Intel UHD on Windows 10, #422) can fail
/// wgpu's D3D12/Vulkan initialization; eframe returns that as an
/// `Err` from `run_native`, and glow's OpenGL path then still runs.
/// An `AppCreation` error is the app's own constructor failing —
/// the renderer is not the suspect, so it is not retried.
fn run() -> eframe::Result<()> {
    let path = std::env::args().nth(1).map(std::path::PathBuf::from);
    // TARAHI_RENDERER=glow|wgpu pins the renderer for diagnosis; the
    // default is wgpu (eframe's own default) with the retry above.
    let requested = match std::env::var("TARAHI_RENDERER") {
        Ok(value) if value.eq_ignore_ascii_case("glow") => eframe::Renderer::Glow,
        Ok(value) if value.eq_ignore_ascii_case("wgpu") => eframe::Renderer::Wgpu,
        Ok(other) => {
            eprintln!("ignoring unrecognized TARAHI_RENDERER={other} (expected glow or wgpu)");
            eframe::Renderer::Wgpu
        }
        Err(_) => eframe::Renderer::Wgpu,
    };
    match run_with(requested, path.clone()) {
        Ok(()) => Ok(()),
        Err(error)
            if requested == eframe::Renderer::Wgpu
                && !matches!(error, eframe::Error::AppCreation(_)) =>
        {
            eprintln!("wgpu failed to start ({error}); retrying with the glow (OpenGL) renderer");
            run_with(eframe::Renderer::Glow, path)
        }
        Err(error) => Err(error),
    }
}

fn run_with(renderer: eframe::Renderer, path: Option<std::path::PathBuf>) -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        renderer,
        viewport: app_viewport(),
        ..Default::default()
    };
    eframe::run_native(
        &dc_ui::i18n::strs().msg_about_name(),
        options,
        Box::new(move |cc| Ok(Box::new(dc_ui::app::App::new(cc, path)))),
    )
}

/// The root window's viewport: size, title, WM class, and the app icon.
///
/// The window class is "Tarahi" to match the desktop entry's
/// StartupWMClass (#261 naming alignment). Wayland's toplevel
/// app_id is the class; eframe also wires the same app_id into
/// X11's WM_CLASS class part (verified live: WM_CLASS = ("",
/// "Tarahi") — winit's binary-basename class never applies), so
/// both backends group under Tarahi. Title stays the product
/// name. Note: the app_id also names eframe's persistence dir,
/// so window-state state moves from the diagramcraft dir once.
fn app_viewport() -> egui::ViewportBuilder {
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([980.0, 640.0])
        .with_title(dc_ui::i18n::strs().msg_about_name())
        // Title stays the product name.
        .with_app_id("Tarahi");
    // Runtime window/taskbar icon (#424): eframe draws its own logo
    // when none is set — most visible in X11 docks/taskbars. macOS
    // ignores the hint (the bundle icns owns the Dock). A decode
    // failure of the committed asset can only fall back to that
    // default; it is never fatal.
    match window_icon() {
        Some(icon) => viewport.with_icon(icon),
        None => viewport,
    }
}

/// Decodes the embedded brand icon into egui's RGBA format — the
/// 256px entry of the same hicolor set the packages install
/// (`packaging/icons/hicolor/`), so window and menu match.
fn window_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../../../packaging/icons/hicolor/256x256/apps/tarahi.png");
    let image = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    Some(egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

#[cfg(target_arch = "wasm32")]
fn main() {
    // Building the desktop binary for wasm is a packaging mistake;
    // the honest failure is a message, not a link error.
    eprintln!("tarahi (dc-ui) is the desktop binary; the browser build is crates/dc-web (trunk).");
}
