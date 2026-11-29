//! Launch the Tarahi desktop app: `dc-ui [file.vsdx|vstx|vssx]`.

fn main() -> eframe::Result<()> {
    let path = std::env::args().nth(1).map(std::path::PathBuf::from);
    let options = eframe::NativeOptions {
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
