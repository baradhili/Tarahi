//! Backstage export, the context-menu bar, right-click menus, pan/marquee selection, and undo/redo of the selection.

use super::*;

// Visio anchors the context menu just outside the shape's top-right
// corner (menu growing right/down); near the right screen edge it
// mirrors to just outside the top-left corner (GitHub #49).
/// The blank harness at a taller viewport (#25): the context menu grew
/// by its master-Actions rows, and the beside-the-shape anchoring
/// tests need room for the full menu below the anchor.
fn tall_harness_with_blank() -> Harness<'static, App> {
    dc_ui::svgimg::pin_determinism_for_tests();
    common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 1100.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        )
}

/// #35: the backstage Export page writes the picked file — Browse…
/// (preset dialog), path adoption, Export… click, worker lands.
#[test]
fn backstage_export_writes_the_picked_file() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("exported.png");
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        );
    h.run();
    {
        let app = h.state_mut();
        // The native save dialog is untestable headless: the preset
        // answers the Browse… dialog with the export target.
        app.preset_file_dialog_for_test(Some(out.clone()));
        app.open_backstage_for_test();
        app.set_backstage_page_for_test("export");
    }
    h.run();
    h.run();
    // Browse… hands the pane path to the preset answer. The answer
    // rides a worker thread — pump until it lands (#218 review
    // round 3: two frames raced the channel).
    h.get_by_label("Browse…").click();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while h.state().debug_export_pane_path().is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the preset answer never reached the pane"
        );
        h.run();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        h.state().debug_export_pane_path(),
        out.to_string_lossy(),
        "the picked path lands in the pane"
    );
    assert_eq!(
        h.state().debug_export_pane_note(),
        None,
        "no stale note before exporting"
    );
    // Export… spawns the worker; the first export also pays the
    // shared font-database build (system font scan), so wait on
    // wall-clock time, not frame count.
    h.get_by_label("Export…").click();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
        h.run();
        std::thread::sleep(std::time::Duration::from_millis(20));
        // The worker sends its result only after the write COMPLETES
        // — `out.exists()` fires on a half-written file whose poll
        // has not landed yet (#218 review).
        if h.state().debug_export_pane_note().is_some() {
            break;
        }
    }
    let note = h.state().debug_export_pane_note().unwrap_or("");
    assert!(out.exists(), "the worker wrote the PNG (note: {note:?})");
    let note = strip_bidi(note);
    assert!(
        note.contains("Exported 1 file"),
        "pane reports the export: {note:?}"
    );
    // PNG sanity through the shipped decoder: the blank drawing page.
    let img = image::open(&out).unwrap();
    assert!(img.width() >= 800, "96 dpi letter page: {img:?}");
}

#[test]
fn stencil_drag_places_shape() {
    let mut h = harness_with_blank();
    h.run();
    let cells = h.state().debug_master_cells();
    assert!(!cells.is_empty(), "blank template exposes starter masters");
    let from = cells[0].1.center();
    let to = h.state().debug_canvas_rect().center();

    // Press on the stencil cell, then move across frames (so
    // drag_started fires on the cell), then release over the canvas.
    h.hover_at(from);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(from + (to - from) * 0.25);
    h.run();
    for t in [0.5, 0.75, 1.0] {
        h.hover_at(from + (to - from) * t);
        h.run();
    }
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();

    assert_eq!(
        h.state().debug_shape_count(),
        1,
        "drag from stencil placed a shape"
    );
}

/// GitHub #77: the icon action bar heads the shape context menu —
/// icons dispatch the same commands as the text rows, and enablement
/// mirrors them. (The bar's accessible labels are exact: the text
/// rows carry leading-space layout text, so `get_by_label` picks the
/// icon and `…_contains` sees both.)
#[test]
fn ctx_menu_icon_bar_dispatches_and_mirrors_enablement() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let (_page, a) = place_master(&mut h, 2);

    // Open the menu: the bar renders above the rows. Two runs settle
    // the popup's screen-edge re-anchoring before rects are read.
    let to = h.state().debug_shape_screen_rect(a).unwrap().center();
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.run();
    assert!(
        h.get_all_by_label_contains("Edit Text…").count() >= 2,
        "the bar icon and the text row are both present"
    );
    let bar_icon = h.get_by_label("Edit Text…").rect();

    // The Group icon mirrors the row's enablement: one selected shape
    // cannot group — the click does nothing and the menu stays open.
    // (Icon vs row vs the ribbon's own Group button: the icon is the
    // narrow node INSIDE the menu rect.)
    let menu = h.state().debug_ctx_menu_rect().expect("menu open");
    let group_icon = h
        .get_all_by_label("Group")
        .into_iter()
        .find(|n| n.rect().width() < 40.0 && menu.expand(2.0).contains_rect(n.rect()))
        .expect("the Group bar icon");
    group_icon.click();
    h.run();
    assert!(
        h.state().debug_ctx_menu_rect().is_some(),
        "no dispatch, menu open"
    );
    assert_eq!(h.state().debug_shape_count(), 1, "nothing grouped");

    // The Edit-Text icon opens the in-place editor (#20 path).
    click_at(&mut h, bar_icon.center(), egui::PointerButton::Primary);
    h.run();
    assert!(
        h.state().debug_text_edit().is_some(),
        "the bar icon opened the text editor"
    );
    h.key_press(egui::Key::Escape);
    h.run();

    // A multi-selection enables the Group icon: it groups through the
    // same Act::Group dispatch as the text row. (The two placements
    // overlap at the canvas center, so a marquee is the reliable
    // multi-select — a shift-click at a's center would hit the
    // topmost shape and toggle it off.)
    let (_p2, b) = place_master(&mut h, 2);
    let _ = b;
    let c = h.state().debug_canvas_rect().center();
    let s0 = c + egui::vec2(-120.0, -120.0);
    let s1 = c + egui::vec2(120.0, 120.0);
    h.hover_at(s0);
    h.event(egui::Event::PointerButton {
        pos: s0,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(s0 + (s1 - s0) * 0.5);
    h.run();
    h.hover_at(s1);
    h.event(egui::Event::PointerButton {
        pos: s1,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    assert_eq!(h.state().debug_sel_set_len(), 2, "both shapes selected");
    let ca = h.state().debug_shape_screen_rect(a).unwrap().center();
    click_at(&mut h, ca, egui::PointerButton::Secondary);
    h.run();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu open");
    let group_icon = h
        .get_all_by_label("Group")
        .into_iter()
        .find(|n| n.rect().width() < 40.0 && menu.expand(2.0).contains_rect(n.rect()))
        .expect("the Group bar icon");
    group_icon.click();
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        1,
        "the enabled Group icon grouped the selection"
    );

    // The Rotate icon matches its label's direction: the text row
    // "Rotate Right 90°" is Rot(−π/2) — page coordinates are y-up, so
    // clockwise is NEGATIVE radians (branch review: the bar had it
    // backwards).
    let (_, gid) = h.state().debug_sel().expect("group selected");
    let cg = h.state().debug_shape_screen_rect(gid).unwrap().center();
    click_at(&mut h, cg, egui::PointerButton::Secondary);
    h.run();
    h.run();
    h.get_by_label("Rotate Right 90°").click();
    h.run();
    let angle = h
        .state()
        .debug_cell_for_test(gid, "Angle")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(999.0);
    assert!(
        (angle + std::f64::consts::FRAC_PI_2).abs() < 1e-6,
        "Rotate Right is clockwise: −π/2, got {angle}"
    );
}

/// #149 item 1: the mini-toolbar's Flip slot is a DROPDOWN — one
/// glyph cannot pick Vertical vs Horizontal, so the click opens a
/// two-entry flyout whose items dispatch the text rows' flips.
#[test]
fn ctx_bar_flip_flyout_flips_both_orientations() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    // Flip cells start ABSENT on the blank rectangle (default 0).
    let cell = |h: &Harness<'_, App>, n: &str| {
        h.state()
            .debug_cell(page, a, n)
            .and_then(|(v, _)| v.parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let flip = |h: &mut Harness<'_, App>, which: &str| {
        let to = h.state().debug_shape_screen_rect(a).unwrap().center();
        click_at(h, to, egui::PointerButton::Secondary);
        h.run();
        h.run();
        let menu = h.state().debug_ctx_menu_rect().expect("menu open");
        let btn = h
            .get_all_by_label("Flip")
            .into_iter()
            .find(|n| n.rect().width() < 40.0 && menu.expand(2.0).contains_rect(n.rect()))
            .expect("the Flip dropdown button");
        btn.click();
        h.run();
        // The flyout renders at the panel (the menu's top); the menu's
        // own Flip text rows sit far below — the topmost match is the
        // flyout entry.
        let entry = h
            .get_all_by_label_contains(which)
            .min_by(|a, b| {
                a.rect()
                    .top()
                    .partial_cmp(&b.rect().top())
                    .expect("finite rects")
            })
            .unwrap_or_else(|| panic!("the {which} flyout entry"));
        entry.click();
        h.run();
    };
    flip(&mut h, "Flip Vertical");
    let fy = cell(&h, "FlipY");
    assert!(
        (fy - 1.0).abs() < 1e-6,
        "Flip Vertical wrote FlipY=1, got {fy}"
    );
    // The menu consumed, so a second open + flip lands Horizontal.
    flip(&mut h, "Flip Horizontal");
    let fx = cell(&h, "FlipX");
    assert!(
        (fx - 1.0).abs() < 1e-6,
        "Flip Horizontal wrote FlipX=1, got {fx}"
    );
    // One undo removes the last flip.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let fx = cell(&h, "FlipX");
    assert!(fx.abs() < 1e-6, "undo restored FlipX=0, got {fx}");
}

/// #149 item 2: the three Format icons open the Format Shape pane
/// FOCUSED on their section (Fill / Line / Text), not generically.
/// The seam reports the LAST targeted section (the one-shot scroll
/// focus is consumed by the pane's first render, which can land in
/// the same frame as the click) — so the Fill icon is additionally
/// pinned END-TO-END (Greptile PR #277): the pane actually opens
/// with the section expanded, and the one-shot focus forces a
/// collapsed target back open. (The scroll half of the focus is
/// inert in the tall harness pane by design — scroll_to_me on a
/// non-overflowing area is a no-op.)
#[test]
fn ctx_bar_format_icons_focus_their_pane_section() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_page, a) = place_master(&mut h, 2);
    // End-to-end on the Fill icon: the click opens the pane with the
    // Fill section expanded (its Foreground row renders).
    let to = h.state().debug_shape_screen_rect(a).unwrap().center();
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.run();
    h.get_by_label("Format Shape Fill…").click();
    h.run();
    assert!(
        h.query_all_by_label("Format Shape").next().is_some(),
        "the pane opened (its heading renders)"
    );
    assert!(
        h.query_all_by_label_contains("Foreground").next().is_some(),
        "the Fill section renders expanded"
    );
    // Collapse the pane's Fill header (the right-side "Fill" — the
    // ribbon carries its own) and confirm the body disappears.
    let fill_hdr = h
        .get_all_by_label("Fill")
        .into_iter()
        .find(|n| n.rect().left() > 1000.0)
        .expect("the pane's Fill header");
    fill_hdr.click();
    h.run();
    assert!(
        h.query_all_by_label_contains("Foreground").next().is_none(),
        "collapsed: the section body is gone"
    );
    // The icon again: the one-shot focus forces the section open.
    // (Re-read the shape's center — the opened pane narrowed the
    // canvas and shifted every screen position.)
    let to = h.state().debug_shape_screen_rect(a).unwrap().center();
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.run();
    h.get_by_label("Format Shape Fill…").click();
    h.run();
    assert!(
        h.query_all_by_label_contains("Foreground").next().is_some(),
        "the focused section is forced back open"
    );
    // The per-icon targets, via the seam.
    for (bar_label, section) in [
        ("Format Shape Fill…", "fill"),
        ("Format Shape Line…", "line"),
        ("Format Shape Text…", "text"),
    ] {
        let to = h.state().debug_shape_screen_rect(a).unwrap().center();
        click_at(&mut h, to, egui::PointerButton::Secondary);
        h.run();
        h.run();
        // Exact match picks the bar icon (the text rows carry
        // leading-space layout text).
        h.get_by_label(bar_label).click();
        h.run();
        assert_eq!(
            h.state().debug_format_pane_focus(),
            Some(section),
            "{bar_label} targets the {section} section"
        );
    }
}

#[test]
fn right_click_menu_delete_removes_shape() {
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    // click-to-arm then click-to-place (the other placement path)
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    assert_eq!(h.state().debug_shape_count(), 1);

    // Right-click the placed shape.
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    assert!(
        h.state().debug_sel().is_some(),
        "right-click selects the shape"
    );

    // The Visio context menu shows Delete; the row is the short node
    // (the menu container's aggregated label also contains the word).
    let row = h
        .get_all_by_label_contains("Delete")
        .into_iter()
        .find(|n| n.rect().height() < 30.0)
        .expect("Delete menu row");
    row.click();
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        0,
        "menu Delete removed the shape"
    );
}

#[test]
fn right_click_menu_duplicate_creates_shape() {
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    assert_eq!(h.state().debug_shape_count(), 1);

    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();

    h.get_by_label_contains("Duplicate").click();
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        2,
        "menu Duplicate cloned the shape"
    );
    // And it is undoable like every command-layer action.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "duplicate undoes");
}

#[test]
fn right_click_menu_opens_beside_shape() {
    let mut h = tall_harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    // High on the canvas so the tall menu fits below the shape (egui
    // clamps popups into the viewport; tops stay level when it fits).
    let canvas = h.state().debug_canvas_rect();
    let to = egui::pos2(canvas.center().x, canvas.top() + 80.0);
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();

    let (_, shape) = h.state().debug_sel().expect("right-click selects");
    let s = h
        .state()
        .debug_shape_screen_rect(shape)
        .expect("shape rect");
    let m = h.state().debug_ctx_menu_rect().expect("menu shown");
    // Menu's top-left sits ~2 px right of the shape's top-right corner,
    // tops level: the menu never covers the shape.
    assert!(
        (m.left() - (s.right() + 2.0)).abs() <= 0.5,
        "menu left {} should sit 2px right of shape right {}",
        m.left(),
        s.right()
    );
    assert!(
        (m.top() - s.top()).abs() <= 0.5,
        "menu top {} should align with shape top {}",
        m.top(),
        s.top()
    );
}

#[test]
fn right_click_menu_flips_near_right_edge() {
    let mut h = tall_harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    // The flip decision compares the menu's width against the
    // window's right edge; the canvas must reach the CLIENT edge for
    // this placement to force the mirror. With the drawing as an MDI
    // child window (#192) the canvas stops at the window's frame
    // (~1265 in a 1280 harness) — still no room for a 232 px menu to
    // the right of a shape placed here. High on the canvas so the
    // menu fits below (see test above).
    assert!(canvas.right() >= 1250.0, "canvas reaches the client edge");
    // #283: the vertical scrollbar owns the rightmost 14 px band —
    // the drop lands just inside the CONTENT edge, still near enough
    // to the screen edge to exercise the menu flip.
    let to = egui::pos2(
        canvas.right() - dc_ui::canvas::SCROLLBAR - 6.0,
        canvas.top() + 80.0,
    );
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();

    let (_, shape) = h.state().debug_sel().expect("right-click selects");
    let s = h
        .state()
        .debug_shape_screen_rect(shape)
        .expect("shape rect");
    let m = h.state().debug_ctx_menu_rect().expect("menu shown");
    // Mirrored: the menu's top-right sits ~2 px LEFT of the shape's
    // top-left corner, tops still level.
    assert!(
        (m.right() - (s.left() - 2.0)).abs() <= 0.5,
        "menu right {} should sit 2px left of shape left {}",
        m.right(),
        s.left()
    );
    assert!(
        (m.top() - s.top()).abs() <= 0.5,
        "menu top {} should align with shape top {}",
        m.top(),
        s.top()
    );
}

/// A Ctrl/Cmd press starts a pan (canvas.rs pan_drag): it must not arm
/// a marquee or a move-drag, or panning clobbers the selection with an
/// empty marquee band and drags the shape under the press along.
#[test]
fn ctrl_drag_pans_without_marquee_or_move() {
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    let to = canvas.center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    let pin_before = h.state().debug_cell_for_test(sid, "PinX");

    // Ctrl as the platform integrations deliver it: on Linux/Windows
    // `command` mirrors `ctrl` (egui's Modifiers::CTRL leaves the
    // command field false), and the canvas keys the pan off `command`.
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let ctrl_drag = |h: &mut Harness<'_, App>, a: egui::Pos2, b: egui::Pos2| {
        // Hold Ctrl across the gesture: ModifiersChanged persists in
        // the input state until cleared.
        h.event(egui::Event::ModifiersChanged(ctrl));
        h.hover_at(a);
        h.event(egui::Event::PointerButton {
            pos: a,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: ctrl,
        });
        h.hover_at(a + (b - a) * 0.5);
        h.run();
        h.hover_at(b);
        h.event(egui::Event::PointerButton {
            pos: b,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: ctrl,
        });
        h.run();
        h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    };

    // Ctrl+drag over empty page: a pan — no marquee commits, so the
    // selection survives.
    let a = egui::pos2(canvas.left() + 15.0, canvas.bottom() - 15.0);
    ctrl_drag(&mut h, a, canvas.center() + egui::vec2(60.0, -30.0));
    assert!(
        h.state().debug_sel().is_some(),
        "pan did not commit a selection-clobbering marquee"
    );

    // Ctrl+drag ON the shape: still a pan — no move-drag armed. The
    // first drag panned the view, so re-locate the shape on screen;
    // a short drag keeps it on the canvas.
    let on_shape = h
        .state()
        .debug_shape_screen_rect_for_test(sid)
        .expect("shape screen rect after pan")
        .center();
    ctrl_drag(&mut h, on_shape, on_shape + egui::vec2(20.0, -10.0));
    assert_eq!(
        h.state().debug_cell_for_test(sid, "PinX"),
        pin_before,
        "pan did not move the shape under the press"
    );
}

#[test]
fn marquee_selects_multiple_and_delete_removes_all() {
    let mut h = harness_with_blank();
    h.run();
    // Two shapes at DIFFERENT heights, so a mirrored (y-flipped)
    // selection band would pick the wrong one.
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2);

    // Upper shape only: a band around the upper-left placement picks
    // exactly one — this fails if the band is mirrored vertically.
    let c = canvas.center();
    let a = c + egui::vec2(10.0, -80.0);
    let b = c + egui::vec2(110.0, -20.0);
    h.hover_at(a);
    h.event(egui::Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(a + (b - a) * 0.5);
    h.run();
    h.hover_at(b);
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    assert_eq!(
        h.state().debug_sel_set().len(),
        1,
        "upper band selects exactly the upper shape (mirroring would pick the lower)"
    );

    // Full marquee over both.
    let a = egui::pos2(c.x - 120.0, c.y - 90.0);
    let b = egui::pos2(c.x + 120.0, c.y + 90.0);
    h.hover_at(a);
    h.event(egui::Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(a + (b - a) * 0.5);
    h.run();
    h.hover_at(b);
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    assert!(
        h.state().debug_sel_set().len() >= 2,
        "marquee selected multiple shapes, got {:?}",
        h.state().debug_sel_set()
    );

    // Clicking a member keeps the multi-selection alive (Visio: dragging
    // a selected shape moves the whole selection).
    let c = canvas.center();
    click_at(
        &mut h,
        c + egui::vec2(40.0, -40.0),
        egui::PointerButton::Primary,
    );
    assert_eq!(
        h.state().debug_sel_set().len(),
        2,
        "clicking a member preserves the multi-selection"
    );

    // One Delete removes the whole selection (single undo step).
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 0);
}

/// Redo wiring (#97 item 7): undo was exercised ~20x across the
/// suites, redo never. Keyboard (Ctrl+Y) and the QAT Redo button must
/// both restore a move.
#[test]
fn redo_restores_an_undone_move_via_keyboard_and_the_qat_button() {
    let mut h = harness_with_blank();
    h.run();
    place_master(&mut h, 2);
    let (page, shape) = h.state().debug_sel().expect("placed shape selected");
    let x0 = cell_of(&h, page, shape, "PinX");

    // Move it right.
    let c = h
        .state()
        .debug_shape_screen_rect(shape)
        .expect("shape rect");
    drag_naturally(&mut h, c.center(), egui::vec2(60.0, 0.0));
    let x1 = cell_of(&h, page, shape, "PinX");
    assert!(x1 > x0 + 0.1, "drag moved the shape: {x0} -> {x1}");

    // Undo, then redo via Ctrl+Y: the move returns.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        (cell_of(&h, page, shape, "PinX") - x0).abs() < 1e-6,
        "undo restored the original pin"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    assert!(
        (cell_of(&h, page, shape, "PinX") - x1).abs() < 1e-6,
        "Ctrl+Y redid the move"
    );

    // And via the QAT Redo button after another undo.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    h.get_by_label_contains("Redo").click();
    h.run();
    assert!(
        (cell_of(&h, page, shape, "PinX") - x1).abs() < 1e-6,
        "QAT Redo redid the move"
    );
}

/// GitHub #136: undo/redo restores the shapes the command touched
/// instead of clearing the selection. Move undo/redo keeps the shape
/// selected (handles stay visible); undoing a placement clears (its id
/// no longer resolves); undoing a delete restores *and selects* the
/// shape (observed Visio 2016 behavior).
#[test]
fn undo_redo_restores_the_touched_selection() {
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = place_master(&mut h, 2);
    let x0 = cell_of(&h, page, shape, "PinX");

    // Move it right; the drag keeps it selected.
    let c = h
        .state()
        .debug_shape_screen_rect(shape)
        .expect("shape rect");
    drag_naturally(&mut h, c.center(), egui::vec2(60.0, 0.0));
    assert_eq!(
        h.state().debug_sel(),
        Some((page, shape)),
        "the moved shape is still selected"
    );

    // Ctrl+Z: the move reverts AND the shape stays selected, handles
    // live.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        (cell_of(&h, page, shape, "PinX") - x0).abs() < 1e-6,
        "undo restored the original pin"
    );
    assert_eq!(
        h.state().debug_sel(),
        Some((page, shape)),
        "#136: undo keeps the moved shape selected"
    );
    assert!(
        h.state().debug_sel_br_corner().is_some(),
        "the selection still resolves (handles visible) after undo"
    );

    // Ctrl+Shift+Z: the move returns and the shape stays selected.
    h.key_press_modifiers(egui::Modifiers::SHIFT | egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_sel(),
        Some((page, shape)),
        "#136: redo keeps the moved shape selected"
    );

    // Undo the move, then the placement: the shape leaves the page and
    // the selection clears naturally.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 0, "the placement is undone");
    assert_eq!(
        h.state().debug_sel(),
        None,
        "#136: undoing a placement clears the selection"
    );

    // Redo the placement: the shape comes back selected (a placed
    // shape lands selected in Visio).
    h.key_press_modifiers(egui::Modifiers::SHIFT | egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "the placement is redone");
    assert_eq!(
        h.state().debug_sel(),
        Some((page, shape)),
        "#136: redoing a placement selects the restored shape"
    );

    // Delete, then undo the delete: the shape returns SELECTED.
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 0, "deleted");
    assert_eq!(h.state().debug_sel(), None, "delete cleared the selection");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "the delete is undone");
    assert_eq!(
        h.state().debug_sel(),
        Some((page, shape)),
        "#136: undoing a delete restores AND selects the shape"
    );
    assert_eq!(
        h.state().debug_sel_set(),
        vec![(page, shape)],
        "the restored selection set is exactly the touched shape"
    );
    assert!(
        h.state().debug_sel_br_corner().is_some(),
        "handles are live on the restored shape"
    );
}
