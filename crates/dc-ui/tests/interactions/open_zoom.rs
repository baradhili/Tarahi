//! File open, the QAT About entry, the splash screen, and zoom (wheel-anchored and zoom-to-selection).

use super::*;

/// #224: a document open parses on the worker thread and lands through
/// the poll — the overlay/status run while in flight, and the editor
/// arrives complete (the deterministic seam: open_file_for_test
/// presets the dialog; frames pump the poll).
#[test]
fn file_open_parses_on_the_worker_and_lands() {
    let mut h = harness_with_blank();
    h.run();
    let shapes_before = h.state().debug_shape_count();
    let tmp = tempfile::tempdir().unwrap();
    // A one-page .vsdx with a visible rectangle master.
    use vsdx::model::*;
    let mut doc = Document::default();
    let mut page_sheet = Sheet::default();
    page_sheet.set_cell("PageWidth", Cell::value("8.5"));
    page_sheet.set_cell("PageHeight", Cell::value("11"));
    doc.pages.push(Page {
        id: 0,
        name: "Page-1".into(),
        attrs: vec![("ID".into(), "0".into()), ("NameU".into(), "Page-1".into())],
        children: vec![IndexChild::Sheet {
            tag: "PageSheet".into(),
            sheet: page_sheet,
        }],
        part: "visio/pages/page1.xml".into(),
        contents_attrs: vec![(
            "xmlns".to_string(),
            "http://schemas.microsoft.com/office/visio/2012/main".to_string(),
        )],
        ..Page::default()
    });
    let path = tmp.path().join("worker-open.vsdx");
    vsdx::write::save(&doc, &path).unwrap();
    h.state_mut().open_file_for_test(path);
    // The parse is async now: pump frames until the editor lands.
    // Wall-clock deadline, sleeping every iteration (#218 review
    // round 3): iteration counts race slow machines and spin fast
    // ones.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !h.state().debug_doc_open() {
        assert!(
            std::time::Instant::now() < deadline,
            "the worker parse never landed"
        );
        h.run();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(
        h.state().debug_shape_count(),
        shapes_before,
        "the empty template opened (no shapes)"
    );
    assert!(
        !h.state().debug_loading_for_test(),
        "the loading state cleared on landing"
    );
    // #242: the scrim runs until the first RENDER completes — pump
    // until the rendering phase clears too (the layer store drained).
    // Same wall-clock deadline pattern as the parse loop above.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while h.state().debug_rendering_for_test() {
        assert!(
            std::time::Instant::now() < deadline,
            "the rendering phase never drained"
        );
        h.run();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// #242: the QAT Help button opens the About window (the mark,
/// wordmark, version) and its close button dismisses it.
#[test]
fn qat_help_opens_about() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    h.get_by_label("Help / About").click();
    h.run();
    assert!(
        h.state().debug_about_open_for_test(),
        "the QAT Help button opened About"
    );
    // The window is titled, and Escape closes it.
    h.get_by_label_contains("About Tarahi");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        !h.state().debug_about_open_for_test(),
        "Escape closed About"
    );
}

/// #242: the 7-second splash is skippable — any click hands off to the
/// shell immediately.
#[test]
fn splash_is_skippable_by_click() {
    let mut h = harness_with_blank();
    h.run();
    h.state_mut()
        .debug_splash_for_test(Some(std::time::Instant::now()));
    h.run();
    assert!(h.state().debug_splash_active_for_test());
    // A click anywhere (the splash scrim eats it) skips the boot
    // moment.
    h.state_mut().debug_click_for_test();
    h.run();
    assert!(
        !h.state().debug_splash_active_for_test(),
        "the click skipped the splash"
    );
}

/// #224: the splash shows on arming and hands off to the shell after
/// SPLASH_SECS (the headless ctors pin none; this arms it directly).
#[test]
fn splash_shows_then_hands_off() {
    let mut h = harness_with_blank();
    h.run();
    assert!(
        !h.state().debug_splash_active_for_test(),
        "headless ctors pin no splash"
    );
    h.state_mut()
        .debug_splash_for_test(Some(std::time::Instant::now()));
    h.run();
    assert!(
        h.state().debug_splash_active_for_test(),
        "the splash is up inside the window"
    );
    // Aged past the window: the next frame hands off to the shell.
    h.state_mut().debug_splash_for_test(Some(
        std::time::Instant::now()
            - std::time::Duration::from_millis((dc_ui::loading::SPLASH_SECS * 1000.0) as u64 + 200),
    ));
    h.run();
    assert!(
        !h.state().debug_splash_active_for_test(),
        "the splash handed off after SPLASH_SECS"
    );
}

/// #237: with a selection active, the wheel zoom anchors on the
/// selection's center — the selected content stays put on screen while
/// the zoom changes. Without the selection anchor, zooming at the
/// hovered canvas center pushes the off-center selection outward.
#[test]
fn wheel_zoom_anchors_on_the_selection() {
    let mut h = harness_with_blank();
    h.run();
    let (_, shape) = place_master(&mut h, 2); // Rectangle
                                              // Move it off the canvas center so the hovered-point anchor and
                                              // the selection anchor differ.
    let center = h.state().debug_shape_screen_rect(shape).unwrap().center();
    drag_naturally(&mut h, center, egui::vec2(-180.0, -120.0));
    // Zoom IN a few steps first (#283): the scroll EXTENT bounds pan
    // to the page plus a margin band, so an anchored zoom reached
    // straight from the fitted view can push pan past the bound — the
    // clamp then moves the view exactly like Visio's scroll range
    // does. The stationary-anchor property is asserted in the
    // interior of the extent: page overflowing the view, one
    // ctrl+wheel-out step (its anchored pan moves INWARD, away from
    // every bound).
    for _ in 0..3 {
        h.hover_at(h.state().debug_canvas_rect().center());
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 120.0),
            modifiers: egui::Modifiers::CTRL,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        h.run();
    }
    let before = h.state().debug_shape_screen_rect(shape).unwrap();
    let zoom0 = h.state().debug_zoom();
    let drift = before.center().to_vec2() - h.state().debug_canvas_rect().center().to_vec2();
    assert!(
        drift.length() > 60.0,
        "the shape sits off-center (the selection anchor must differ from the hover anchor): {drift:?}"
    );
    // Ctrl+wheel OUT, hovering AWAY from the shape: the zoom anchors
    // at the SELECTION's center (not the hover, #237).
    h.hover_at(h.state().debug_canvas_rect().center());
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -120.0),
        modifiers: egui::Modifiers::CTRL,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    });
    h.run();
    let after = h.state().debug_shape_screen_rect(shape).unwrap();
    assert!(
        before.center().distance(after.center()) < 1.5,
        "the selection center is stationary across the wheel zoom: {:?} → {:?}",
        before.center(),
        after.center()
    );
    assert!(h.state().debug_zoom() < zoom0, "the zoom changed");
}

/// #237: the zoom-to-selection affordance (Shift+Z / the View ▸ Zoom
/// ▸ Selection button — Visio's Zoom dialog's Selected option)
/// centers the selection and fills the view with it.
#[test]
fn zoom_to_selection_centers_the_selection() {
    let mut h = harness_with_blank();
    h.run();
    let (_, shape) = place_master(&mut h, 2);
    let center = h.state().debug_shape_screen_rect(shape).unwrap().center();
    // A small offset: the zoom-to-selection centers the shape, and
    // the #283 scroll extent bounds the pan to page+margin — a shape
    // dragged to the page's far left cannot CENTER without leaving
    // the range (the clamp binds, Visio's Zoom Selected behaves the
    // same near the paper edge).
    drag_naturally(&mut h, center, egui::vec2(30.0, -20.0));
    // Shift+Z — the keyboard affordance (Ctrl+Shift+Z is redo).
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Z);
    h.run();
    let rect = h.state().debug_shape_screen_rect(shape).unwrap();
    let (origin, content) = dc_ui::canvas::content_area(h.state().debug_canvas_rect(), true);
    // The selection's center sits at the content-area center.
    assert!(
        (rect.center().to_vec2() - (origin.to_vec2() + content / 2.0)).length() < 3.0,
        "the selection centers in the content area: {:?} vs {:?}",
        rect.center(),
        origin.to_vec2() + content / 2.0
    );
    // The governing (smaller) axis fills the content: the bucket-
    // floored fill zoom keeps ≥ 99 % of the axis.
    assert!(
        rect.height() > content.y * 0.99,
        "fills the content height: {} vs {}",
        rect.height(),
        content.y
    );
}
