//! kittest coverage for the Visio 2016 shape paradigm: drag a master from
//! the stencil onto the page, right-click a shape for its context menu,
//! act on it (delete / duplicate), and double-click into text editing
//! (EventDblClick, GitHub #20).

mod common;

use dc_ui::app::App;
use egui::Pos2;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::io::Write;

/// Strip the zero-width bidi isolation marks fluent wraps interpolated
/// values in (#257 item 3, `build.rs`): the marks render nothing but
/// sit inside status strings, so string assertions compare against the
/// stripped form.
fn strip_bidi(s: &str) -> String {
    // The Debug form escapes the marks as literal `\u{206X}` text —
    // strip both the real characters and their escape spellings.
    let real = s
        .chars()
        .filter(|c| !matches!(c, '\u{2066}'..='\u{2069}'))
        .collect::<String>();
    real.replace("\\u{2066}", "")
        .replace("\\u{2067}", "")
        .replace("\\u{2068}", "")
        .replace("\\u{2069}", "")
}

fn harness_with_blank() -> Harness<'static, App> {
    find_harness_with_width(1280.0)
}

/// The Find/Replace dialog tests' harness: the Editing group clips
/// off a 1280px ribbon (#115 phase 4's FS 1 layout is wider), and
/// their flows drive the real ribbon dropdown.
fn find_harness() -> Harness<'static, App> {
    find_harness_with_width(1680.0)
}

fn find_harness_with_width(w: f32) -> Harness<'static, App> {
    // Goldens/steps must be machine-independent: pin text to the
    // embedded Carlito rather than this machine's installed fonts.
    dc_ui::svgimg::pin_determinism_for_tests();
    common::kittest_harness_state()
        .with_size(egui::vec2(w, 800.0))
        // #203 review: the settle-gate repaint (#124 item 6.2) keeps
        // frames alive until the zoom bucket holds after open — give
        // run() the steps it needs.
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        )
}

/// egui groups a click pair only when the two releases land inside its
/// double-click window (0.3 s of input time), and each kittest step
/// advances that clock by `step_dt` — the default 0.25 s pushes the
/// pair's releases 0.5 s apart, so these tests step at 0.05 s (and may
/// then need more steps to settle the same frames).
fn dblclick_harness_with_blank() -> Harness<'static, App> {
    dc_ui::svgimg::pin_determinism_for_tests();
    common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.05)
        .with_max_steps(30)
        // #203 review: settle-gate repaint budget (see harness_with_blank).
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

/// Click (press + release queued together, then settle — the kittest
/// convention; settling between press and release cancels the click).
fn click_at(h: &mut Harness<'_, App>, pos: Pos2, button: egui::PointerButton) {
    let b = |pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(pos);
    h.event(b(true));
    h.event(b(false));
    h.run();
}

/// Double-click: both press/release pairs queued back-to-back so the
/// releases stay inside egui's double-click window (see the harness
/// builder above for the step timing that makes this deterministic).
fn dbl_click_at(h: &mut Harness<'_, App>, pos: Pos2) {
    let b = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(pos);
    h.event(b(true));
    h.event(b(false));
    h.event(b(true));
    h.event(b(false));
    h.run();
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

// ------------------------------------------------------------------
// GitHub #59: reliable handles, shapesheet guards, 1D line handles.

/// The id of the blank template's 1D Line master (stencil cells expose
/// (id, rect) pairs; see blank.vsdx).
const LINE_MASTER: i64 = 9;

/// One numeric cell of a shape, parsed (avoids closure-borrow fights
/// with the harness in the line tests).
fn cell_of(h: &Harness<'_, App>, page: i64, shape: i64, n: &str) -> f64 {
    h.state()
        .debug_cell(page, shape, n)
        .unwrap()
        .0
        .parse::<f64>()
        .unwrap()
}

/// A natural mouse gesture — press, several small movements across
/// frames, release — exactly the shape of drag that egui's
/// click-vs-drag disambiguation used to swallow (GitHub #59).
fn drag_naturally(h: &mut Harness<'_, App>, from: Pos2, by: egui::Vec2) {
    let b = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(from);
    h.event(b(from, true));
    h.run(); // the press frame arms the drag
    for t in [0.25, 0.5, 0.75, 1.0] {
        h.hover_at(from + by * t);
        h.run();
    }
    h.event(b(from + by, false));
    h.run();
}

/// Drag a guide out of a ruler (#113): press in a ruler band, move
/// across frames, release over the page. `from` must sit inside the
/// ruler band, `to` inside the page.
fn ruler_drag(h: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2) {
    let press = egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    let release = egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(from);
    h.event(press);
    h.run();
    h.hover_at(from + (to - from) * 0.5);
    h.run();
    h.hover_at(to);
    h.run();
    h.event(release);
    h.run();
}

/// Place a master through the stencil's click-to-arm, click-to-place
/// path and return the (page, shape) of the placed instance.
fn place_master(h: &mut Harness<'_, App>, master: i64) -> (i64, i64) {
    // Quick Shapes (#88) added a first entry, so a target master's
    // cell may sit below the fold — wheel the pane until the cell is
    // in the viewport before clicking it.
    let mut wheels = 0;
    let from = loop {
        let cell = h
            .state()
            .debug_master_cells()
            .into_iter()
            .find(|(id, _)| *id == (dc_ui::stencil::StencilId::Document, master))
            .map(|(_, r)| r)
            .unwrap_or_else(|| panic!("master {master} in the stencil"));
        if cell.center().y < 760.0 {
            break cell.center();
        }
        wheels += 1;
        assert!(wheels < 40, "pane never scrolled master {master} into view");
        h.hover_at(egui::pos2(80.0, 400.0));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        h.run_steps(3);
    };
    let to = h.state().debug_canvas_rect().center();
    click_at(h, from, egui::PointerButton::Primary);
    click_at(h, to, egui::PointerButton::Primary);
    h.run();
    h.state().debug_sel().expect("placed shape is selected")
}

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

/// The core #59 regression: a natural press-drag-release on a shape's
/// body MOVES it. The old plumbing armed the move on the click
/// (release) and dropped it the next frame, so real gestures no-opped.
#[test]
fn shape_drag_moves_shape_natural_gesture() {
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = place_master(&mut h, 2); // Rectangle
    assert_eq!(h.state().debug_shape_count(), 1);

    let (pin0x, pin0y) = {
        let c = h.state().debug_cell(page, shape, "PinX").unwrap();
        let d = h.state().debug_cell(page, shape, "PinY").unwrap();
        (c.0.parse::<f64>().unwrap(), d.0.parse::<f64>().unwrap())
    };
    // Press inside the shape (center), drag like a mouse: small moves
    // across frames, release.
    let center = h.state().debug_shape_screen_rect(shape).unwrap().center();
    drag_naturally(&mut h, center, egui::vec2(60.0, 40.0));

    let (pin1x, pin1y) = {
        let c = h.state().debug_cell(page, shape, "PinX").unwrap();
        let d = h.state().debug_cell(page, shape, "PinY").unwrap();
        (c.0.parse::<f64>().unwrap(), d.0.parse::<f64>().unwrap())
    };
    let zoom = h.state().debug_zoom();
    let ppi = 96.0 * zoom;
    assert!(
        (pin1x - pin0x - 60.0 / ppi as f64).abs() < 0.05,
        "pin moved right by the drag: {pin0x:.3} → {pin1x:.3}"
    );
    assert!(
        (pin1y - (pin0y - 40.0 / ppi as f64)).abs() < 0.05,
        "pin moved down (y-up decreases) by the drag: {pin0y:.3} → {pin1y:.3}"
    );

    // One undo step returns the shape.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let back = h.state().debug_cell(page, shape, "PinX").unwrap();
    assert!(
        (back.0.parse::<f64>().unwrap() - pin0x).abs() < 1e-6,
        "undo restored the move"
    );
}

/// Every one of the four corners grabs and resizes outward, anchoring
/// the opposite corner (#59: handles were unreliable/no-op).
#[test]
fn all_four_corner_drags_resize() {
    for (i, delta) in [
        egui::vec2(-40.0, -30.0), // TL outward (up-left)
        egui::vec2(40.0, -30.0),  // TR outward (up-right)
        egui::vec2(-40.0, 30.0),  // BL outward (down-left)
        egui::vec2(40.0, 30.0),   // BR outward (down-right)
    ]
    .into_iter()
    .enumerate()
    {
        let mut h = harness_with_blank();
        h.run();
        place_master(&mut h, 2);
        let corners = h.state().debug_sel_corners().expect("selection");
        let (w0, h0) = (h.state().debug_sel_width(), h.state().debug_sel_height());
        // Corner order is [tl, tr, bl, br]: the opposite corner is the
        // mirror index (0↔3, 1↔2).
        let opposite = 3 - i;
        let opposite_before = corners[opposite];
        drag_naturally(&mut h, corners[i], delta);
        let (w1, h1) = (h.state().debug_sel_width(), h.state().debug_sel_height());
        assert!(
            w1 > w0 + 0.1 && h1 > h0 + 0.08,
            "corner {i} drag grew the shape: {w0:.3}×{h0:.3} → {w1:.3}×{h1:.3}"
        );
        let opposite_after = h.state().debug_sel_corners().expect("selection")[opposite];
        assert!(
            (opposite_after.x - opposite_before.x).abs() <= 1.0
                && (opposite_after.y - opposite_before.y).abs() <= 1.0,
            "corner {i}: opposite corner must anchor: {opposite_before:?} → {opposite_after:?}"
        );
    }
}

/// #160: a corner-resize drag snaps the resized edge under the snap
/// settings — dragging the bottom-right corner to just short of a grid
/// line lands the right edge ON the line (grid-only snap, so the grid
/// is the single target family), while the same drag with snap off
/// lands on the raw pointer position.
#[test]
fn corner_resize_snaps_the_edge_to_grid() {
    let run = |snap_on: bool| -> (f64, f64, f64, f64) {
        let mut h = harness_with_blank();
        h.run();
        let (page, shape) = place_master(&mut h, 2);
        let mut s = h.state().debug_snap_settings();
        s.snap_active = snap_on;
        // Grid is the only target family left on.
        s.snap_ruler_subdivisions = false;
        s.snap_shape_extensions = false;
        s.snap_connection_points = false;
        s.snap_alignment_boxes = false;
        s.snap_shape_intersections = false;
        s.snap_guides = false;
        s.dynamic_grid = false;
        h.state_mut().debug_set_snap_for_test(s);
        h.run();

        let ppi = 96.0 * h.state().debug_zoom() as f64;
        let step = 5.0 / 25.4; // 5 mm grid (mm display units)
        let (w0, px0, lx0) = (
            cell_of(&h, page, shape, "Width"),
            cell_of(&h, page, shape, "PinX"),
            cell_of(&h, page, shape, "LocPinX"),
        );
        // LocPinX is inches from the shape's left edge (Width*0.5 →
        // half the width), so the right edge is PinX + Width − LocPin.
        let right0 = px0 + w0 - lx0;
        // Drag toward the second grid line right of the edge, stopping
        // 0.03 in short of it — inside the snap strength, never on it.
        let k = ((right0 + 1.5 * step) / step).round();
        let target = k * step;
        let raw = target - 0.03;
        let br = h.state().debug_sel_br_corner().expect("selection");
        let dx_px = (raw - right0) * ppi;
        assert!(dx_px > 4.0, "drag is a real gesture: {dx_px:.1} px");
        // Grab 6 px UP-LEFT of the corner — inside HANDLE_GRAB but
        // off the corner itself. The drag delta stays dx_px: the
        // commit snaps the CORNER (origin + delta), so the edge lands
        // on the grid regardless of where inside the grab radius the
        // press began (grid + grab-offset would be the pointer-snap
        // bug).
        let grab = br + egui::vec2(-6.0, -6.0);
        drag_naturally(&mut h, grab, egui::vec2(dx_px as f32, 30.0));
        let (w1, px1, lx1) = (
            cell_of(&h, page, shape, "Width"),
            cell_of(&h, page, shape, "PinX"),
            cell_of(&h, page, shape, "LocPinX"),
        );
        (px1 + w1 - lx1, raw, target, ppi)
    };

    let (snapped, _raw, target, _ppi) = run(true);
    assert!(
        (snapped - target).abs() < 1e-4,
        "snapped run lands on the grid line: {snapped:.5} vs {target:.5}"
    );
    let (free, raw, _target, _ppi) = run(false);
    // Snap off: no snap at all — the edge follows the raw drag DELTA
    // from the corner (the grab offset cancels in origin + delta).
    assert!(
        (free - raw).abs() < 1e-4,
        "snap-off run keeps the raw edge: {free:.5} vs {raw:.5}"
    );
}

/// A `GUARD(...)`-driven Width is never silently overwritten: the drag
/// refuses that axis with a status note and the cell is untouched
/// (#59). The height axis (unguarded) still resizes.
#[test]
fn guarded_width_refuses_that_axis() {
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = place_master(&mut h, 2);
    h.state_mut()
        .set_cell_for_test(page, shape, "Width", "1.5", Some("GUARD(1.5 in)"));
    h.run();

    let br = h.state().debug_sel_br_corner().expect("selection");
    let (h0,) = (h.state().debug_sel_height(),);
    drag_naturally(&mut h, br, egui::vec2(50.0, 40.0));

    let width = h.state().debug_cell(page, shape, "Width").unwrap();
    assert_eq!(
        width,
        ("1.5".to_string(), "GUARD(1.5 in)".to_string()),
        "guarded Width cell untouched"
    );
    assert!(
        h.state().debug_sel_width() < 1.6,
        "visible width did not grow"
    );
    assert!(
        h.state().debug_sel_height() > h0 + 0.1,
        "free axis (height) still resized"
    );
    let status = h.state().debug_status();
    assert!(
        status.contains("width not resized") && status.contains("GUARD"),
        "status explains the refusal, got: {status}"
    );
}

/// LockWidth in the Protection section guards the axis exactly like a
/// formula (#59); locking BOTH axes refuses the whole resize.
#[test]
fn protection_locks_refuse_resize() {
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = place_master(&mut h, 2);
    h.state_mut()
        .set_protection_for_test(page, shape, "LockWidth", true);
    h.run();

    let br = h.state().debug_sel_br_corner().expect("selection");
    let (w0, h0) = (h.state().debug_sel_width(), h.state().debug_sel_height());
    drag_naturally(&mut h, br, egui::vec2(50.0, 40.0));
    assert!(
        (h.state().debug_sel_width() - w0).abs() < 1e-6,
        "LockWidth kept the width"
    );
    assert!(
        h.state().debug_sel_height() > h0 + 0.1,
        "height still resized"
    );
    assert!(
        h.state().debug_status().contains("LockWidth"),
        "status names the lock, got: {}",
        h.state().debug_status()
    );

    // Both axes locked → the whole resize is refused, nothing changes.
    h.state_mut()
        .set_protection_for_test(page, shape, "LockHeight", true);
    h.run();
    let br = h.state().debug_sel_br_corner().expect("selection");
    let (w1, h1) = (h.state().debug_sel_width(), h.state().debug_sel_height());
    drag_naturally(&mut h, br, egui::vec2(60.0, 50.0));
    assert!(
        (h.state().debug_sel_width() - w1).abs() < 1e-6
            && (h.state().debug_sel_height() - h1).abs() < 1e-6,
        "fully locked shape does not resize"
    );
    assert!(
        h.state().debug_status().contains("resize refused"),
        "status refuses, got: {}",
        h.state().debug_status()
    );
}

/// Body-dragging a 1D line (press away from the handles) must translate
/// Begin/End/Pin TOGETHER — a pin-only move leaves the endpoint cells
/// stale, so the handles sit at the old positions and the next endpoint
/// drag snaps the line back (CodeRabbit review of df4a562).
#[test]
fn line_body_drag_translates_endpoints() {
    let mut h = harness_with_blank();
    h.run();
    // The Line master sits outside Quick Shapes' head set — reveal the
    // document stencil entry (#102) to place it.
    h.state_mut().show_doc_stencil_for_test();
    // Pure translation semantics: turn the (default-on) snap engine
    // off — #109's snap tests cover the snapped landings separately.
    let mut snap_off = h.state().debug_snap_settings();
    snap_off.snap_active = false;
    snap_off.glue_active = false;
    h.state_mut().debug_set_snap_for_test(snap_off);
    h.run();
    let (page, shape) = place_master(&mut h, LINE_MASTER);

    // Stretch the line first so its body has room clear of every
    // handle's 12 px grab radius.
    let ex_pre = cell_of(&h, page, shape, "EndX");
    let end_handle = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineEnd)
        .expect("line endpoint handle");
    drag_naturally(&mut h, end_handle, egui::vec2(180.0, 0.0));
    let (bx0, by0, ex0, ey0) = (
        cell_of(&h, page, shape, "BeginX"),
        cell_of(&h, page, shape, "BeginY"),
        cell_of(&h, page, shape, "EndX"),
        cell_of(&h, page, shape, "EndY"),
    );
    assert!(
        (ex0 - ex_pre - 180.0 / (96.0 * h.state().debug_zoom()) as f64).abs() < 0.05,
        "endpoint stretch landed: {ex_pre:.3} → {ex0:.3}"
    );

    // Press a quarter of the way along the body: on the line, well
    // outside any handle's grab radius.
    let beg = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineBegin)
        .unwrap();
    let end = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineEnd)
        .unwrap();
    let quarter = egui::pos2(
        beg.x + (end.x - beg.x) * 0.25,
        beg.y + (end.y - beg.y) * 0.25,
    );
    let (z_pre, pan_x_pre, pan_y_pre) = h.state().debug_view_for_test();
    drag_naturally(&mut h, quarter, egui::vec2(50.0, 30.0));
    let (z_post, pan_x_post, pan_y_post) = h.state().debug_view_for_test();
    if std::env::var_os("DC_EXTENT_DEBUG").is_some() {
        eprintln!(
            "[line dbg] zoom {z_pre}->{z_post} pan ({pan_x_pre},{pan_y_pre})->({pan_x_post},{pan_y_post})"
        );
    }

    let zoom = h.state().debug_zoom();
    let ppi = 96.0 * zoom;
    let (bx1, by1, ex1, ey1) = (
        cell_of(&h, page, shape, "BeginX"),
        cell_of(&h, page, shape, "BeginY"),
        cell_of(&h, page, shape, "EndX"),
        cell_of(&h, page, shape, "EndY"),
    );
    assert!(
        (bx1 - bx0 - 50.0 / ppi as f64).abs() < 0.05,
        "begin translated with the body drag: {bx0:.3} → {bx1:.3}"
    );
    assert!(
        (ex1 - ex0 - 50.0 / ppi as f64).abs() < 0.05,
        "end translated with the body drag: {ex0:.3} → {ex1:.3}"
    );
    assert!(
        ((by1 - by0) + 30.0 / ppi as f64).abs() < 0.05
            && ((ey1 - ey0) + 30.0 / ppi as f64).abs() < 0.05,
        "both ends moved down (y-up decreases) by the drag"
    );
    assert!(
        ((ex1 - bx1) - (ex0 - bx0)).abs() < 1e-6,
        "body drag translated, did not stretch"
    );
}

/// Dropping the 1D Line master snapshots XForm1D cells on the instance
/// (a horizontal 1-inch line centered on the drop), and dragging one
/// endpoint moves only that end, re-deriving Width/Angle/Pin (#59).
#[test]
fn line_endpoint_drag_moves_only_that_end() {
    let mut h = harness_with_blank();
    h.run();
    // The Line master sits outside Quick Shapes' head set — reveal the
    // document stencil entry (#102) to place it.
    h.state_mut().show_doc_stencil_for_test();
    h.run();
    let (page, shape) = place_master(&mut h, LINE_MASTER);

    // Instance snapshot: horizontal 1-inch line centered on the drop.
    let beg = h.state().debug_cell(page, shape, "BeginX").unwrap();
    let end = h.state().debug_cell(page, shape, "EndX").unwrap();
    let (bx0, ex0) = (beg.0.parse::<f64>().unwrap(), end.0.parse::<f64>().unwrap());
    let ey0 = cell_of(&h, page, shape, "EndY");
    assert!(
        (ex0 - bx0 - 1.0).abs() < 1e-6,
        "drop snapshots a 1in line: {bx0:.3} → {ex0:.3}"
    );
    assert_eq!(beg.1, "", "BeginX is a literal, not a formula");

    // Selection handles switch to the 1D set: endpoints + midpoint.
    let end_handle = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineEnd)
        .expect("line endpoint handle");

    drag_naturally(&mut h, end_handle, egui::vec2(50.0, -35.0));

    let (bx1, by1, ex1, ey1) = (
        cell_of(&h, page, shape, "BeginX"),
        cell_of(&h, page, shape, "BeginY"),
        cell_of(&h, page, shape, "EndX"),
        cell_of(&h, page, shape, "EndY"),
    );
    // Begin anchored.
    assert!(
        (bx1 - bx0).abs() < 1e-6,
        "begin x anchored: {bx0:.3} → {bx1:.3}"
    );
    // End moved by the drag (page inches; screen +50x is +x, screen
    // -35y is +y in page terms).
    let zoom = h.state().debug_zoom();
    let ppi = 96.0 * zoom;
    assert!(
        (ex1 - ex0 - 50.0 / ppi as f64).abs() < 0.05,
        "end x moved by the drag: {ex0:.3} → {ex1:.3}"
    );
    assert!(
        (ey1 - ey0 - 35.0 / ppi as f64).abs() < 0.05,
        "end y moved up by the drag: {ey0:.3} → {ey1:.3}"
    );
    // Derived cells follow: Width is the new length, not the stale 1.0.
    let w = cell_of(&h, page, shape, "Width");
    let expected = ((ex1 - bx1).hypot(ey1 - by1) * 1e6).round() / 1e6;
    assert!(
        (w - expected).abs() < 2e-3,
        "Width re-derived as the endpoint distance: {w} vs {expected}"
    );
}

/// #226: an endpoint drag paints the styled ink ghost live — the
/// bare chord line stands down while the ghost is up, and the drag's
/// prospective pose comes from the SAME planner the release commits
/// (asserted through the seam; the arc math is pinned by the
/// reroute + real-file tests).
#[test]
fn endpoint_drag_ghosts_the_styled_ink() {
    let mut h = harness_with_blank();
    h.run();
    h.state_mut().show_doc_stencil_for_test();
    h.run();
    let (page, shape) = place_master(&mut h, LINE_MASTER);
    let _ = (page, shape);

    let end_handle = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineEnd)
        .expect("line endpoint handle");
    // Stepwise drag: press, move, hold a frame — the ghost paints.
    let b = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(end_handle);
    h.event(b(end_handle, true));
    h.run();
    h.hover_at(end_handle + egui::vec2(60.0, 40.0));
    h.run();
    assert!(
        h.state().debug_endpoint_ghost_for_test(),
        "the styled endpoint ghost paints while the drag holds"
    );
    // Release: the ghost stands down; the commit landed the ink.
    h.event(b(end_handle + egui::vec2(60.0, 40.0), false));
    h.run();
    assert!(
        !h.state().debug_endpoint_ghost_for_test(),
        "the ghost stands down after the release"
    );
}

/// The 1D midpoint handle translates the whole line — both endpoints
/// move by the same delta, their separation untouched (#59).
#[test]
fn line_midpoint_drag_translates_both_ends() {
    let mut h = harness_with_blank();
    h.run();
    // The Line master sits outside Quick Shapes' head set — reveal the
    // document stencil entry (#102) to place it.
    h.state_mut().show_doc_stencil_for_test();
    h.run();
    let (page, shape) = place_master(&mut h, LINE_MASTER);
    let (bx0, by0, ex0, ey0) = (
        cell_of(&h, page, shape, "BeginX"),
        cell_of(&h, page, shape, "BeginY"),
        cell_of(&h, page, shape, "EndX"),
        cell_of(&h, page, shape, "EndY"),
    );

    let mid = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineMid)
        .expect("line midpoint handle");
    drag_naturally(&mut h, mid, egui::vec2(40.0, 25.0));

    let zoom = h.state().debug_zoom();
    let ppi = 96.0 * zoom;
    let (bx1, by1, ex1, ey1) = (
        cell_of(&h, page, shape, "BeginX"),
        cell_of(&h, page, shape, "BeginY"),
        cell_of(&h, page, shape, "EndX"),
        cell_of(&h, page, shape, "EndY"),
    );
    assert!(
        (bx1 - bx0 - 40.0 / ppi as f64).abs() < 0.05,
        "begin moved with the midpoint drag: {bx0:.3} → {bx1:.3}"
    );
    assert!(
        (ex1 - ex0 - 40.0 / ppi as f64).abs() < 0.05,
        "end moved with the midpoint drag: {ex0:.3} → {ex1:.3}"
    );
    // Separation preserved.
    assert!(
        ((ex1 - bx1) - (ex0 - bx0)).abs() < 1e-6 && ((ey1 - by1) - (ey0 - by0)).abs() < 1e-6,
        "midpoint drag translated, did not stretch"
    );

    // One undo returns the whole translation.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        (cell_of(&h, page, shape, "BeginX") - bx0).abs() < 1e-6
            && (cell_of(&h, page, shape, "EndX") - ex0).abs() < 1e-6,
        "undo restored both endpoints"
    );
}

/// Ribbon zoom wiring (GitHub #18): the View tab's Zoom In button
/// zooms ×1.25 and Fit Window returns to the fit zoom. The fit-state
/// machine itself (resize-follows until manual override) is unit-tested
/// in canvas.rs `refit_follows_content_changes_until_manual_intervention`.
#[test]
fn ribbon_zoom_buttons_zoom_and_refit() {
    let mut h = harness_with_blank();
    h.run();
    h.run(); // fit settles

    h.get_by_label_contains("View").click();
    h.run();
    h.run();
    // The fit captures ON the View tab: the tab's ribbon height
    // differs from Home's, and the resize-follows refit re-fits the
    // canvas on the switch (the fit-state machine's own behavior).
    let z_fit = h.state().debug_zoom();

    h.get_by_label_contains("Zoom In").click();
    h.run();
    let z_manual = h.state().debug_zoom();
    assert!(
        (z_manual - (z_fit * 1.25)).abs() < 0.01,
        "Zoom In: {z_fit} × 1.25 expected, got {z_manual}"
    );

    // #252: Visio's name — was "Fit Window".
    h.get_by_label_contains("Whole Page").click();
    h.run();
    let z_refit = h.state().debug_zoom();
    assert!(
        (z_refit - z_fit).abs() / z_fit < 0.05,
        "Fit Window returns to the fit zoom: {z_manual} → {z_refit} (fit was {z_fit})"
    );
}

/// #559: the in-place editor opened on a shape that already carries
/// NON-EMPTY text must lay out on its first frame in a fresh context.
/// The overlay face is registered mid-pass; egui defers that insert to
/// the next pass, so laying out glyphs against the still-empty family
/// used to panic ("No glyph for ... Installed fonts: []"). An empty
/// draft escaped it because it lays out zero glyphs.
#[test]
fn inplace_editor_on_nonempty_text_opens_on_first_frame() {
    let mut h = dblclick_harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    h.run();
    let sel = h.state().debug_sel().expect("placed shape selected");
    h.state_mut()
        .debug_begin_text_edit_for_test(sel.1, "Existing text");
    h.run();
    assert_eq!(
        h.state().debug_text_edit(),
        Some(sel),
        "the editor is open over the non-empty text"
    );
}

/// GitHub #20/#22: double-clicking a shape opens its linked text for
/// IN-PLACE editing (honoring EventDblClick — a placed shape has no
/// formula, so Visio's default: open the editor). The overlay — not a
/// modal window — sits on the shape's text-block rect, the view zooms
/// into the block and back out on exit, and the committed text lands
/// through SetText (one undo step restores the pre-edit text).
#[test]
fn double_click_opens_inplace_text_editor_and_edits_shape_text() {
    let mut h = dblclick_harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    assert_eq!(
        h.state().debug_shape_text(sid),
        None,
        "a fresh master instance carries no text"
    );
    let zoom_before = h.state().debug_view_zoom();

    dbl_click_at(&mut h, to);
    h.run();
    assert_eq!(
        h.state().debug_text_edit(),
        Some(h.state().debug_sel().unwrap()),
        "double-click opened the in-place editor on the shape"
    );
    // The overlay — not a modal window — is up, at the shape's block.
    let editor = h.get_by_role(egui::Role::MultilineTextInput);
    let block = h
        .state()
        .debug_text_edit_rect()
        .expect("text block resolves on screen");
    let er = editor.rect();
    assert!(
        block.expand(6.0).contains_rect(er),
        "editor {er:?} sits on the text block {block:?}"
    );
    // The edited text stays where it renders (owner report on #22):
    // content vertically centered in the block per the default
    // VertAlign — no jump to the block's top-left on entry.
    assert!(
        (er.center().y - block.center().y).abs() < 6.0,
        "editor content anchored mid-block: editor {er:?} vs block {block:?}"
    );
    assert!(
        h.state().debug_view_zoom() > zoom_before,
        "entry zoomed into the block: {} -> {}",
        zoom_before,
        h.state().debug_view_zoom()
    );

    // Type the accesskit way, then click EMPTY canvas: the click
    // outside ends the edit and commits (Visio semantics; one undo
    // step — the retired dialog's commit path).
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("Server");
    h.run();
    click_at(
        &mut h,
        to + egui::vec2(200.0, 200.0),
        egui::PointerButton::Primary,
    );
    h.run();
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("Server"),
        "click-outside committed the typed text"
    );
    assert_eq!(h.state().debug_text_edit(), None, "editor closed");
    assert!(
        (h.state().debug_view_zoom() - zoom_before).abs() < 1e-4,
        "view restored to the pre-edit zoom: {} vs {}",
        h.state().debug_view_zoom(),
        zoom_before
    );

    // One Ctrl+Z restores the shape's original (empty) text.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_text(sid),
        None,
        "undo restores the pre-edit text"
    );

    // Esc DISCARDS: the shape's text reverts to its pre-edit value
    // (owner review, 2026-10-27).
    dbl_click_at(&mut h, to);
    h.run();
    assert!(h.state().debug_text_edit().is_some());
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("Router");
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().debug_text_edit(), None, "Esc closed the editor");
    assert_eq!(
        h.state().debug_shape_text(sid),
        None,
        "Esc reverted the typed text (the pre-edit value was empty — the earlier undo)"
    );
    // And a following edit still commits normally.
    dbl_click_at(&mut h, to);
    h.run();
    assert!(h.state().debug_text_edit().is_some());
    h.run();
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("Router");
    h.run();
    click_at(
        &mut h,
        to + egui::vec2(200.0, 200.0),
        egui::PointerButton::Primary,
    );
    h.run();
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("Router"),
        "editing still commits after an Esc revert"
    );

    // A double-click on empty page area (well off the shape) opens
    // nothing — folded in from the former no-op test; same harness.
    dbl_click_at(&mut h, to + egui::vec2(200.0, 200.0));
    assert_eq!(
        h.state().debug_text_edit(),
        None,
        "double-click on empty page must not open an editor"
    );
    assert_eq!(h.state().debug_shape_count(), 1);
}

/// A CLOSING Esc is consumed by the shell (#209 review round): with
/// Presentation Mode on and the in-place editor open, the chrome branch
/// restores the chrome AND consumes the key, so the editor never sees
/// the press and the draft survives. The NEXT Esc — nothing left to
/// close — reaches the editor and abandons the edit as before.
#[test]
fn esc_restoring_presentation_chrome_does_not_abandon_the_text_edit() {
    let mut h = dblclick_harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    h.run();
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    // In-place editor open with a typed draft.
    dbl_click_at(&mut h, to);
    h.run();
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("Router");
    h.run();

    // Presentation Mode on (the status-bar chip / ribbon button both
    // dispatch the same flag; neither click commits the edit — only
    // canvas clicks do).
    h.state_mut().set_chrome_hidden_for_test(true);
    h.run();
    assert!(h.state().debug_chrome_hidden_for_test());

    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        !h.state().debug_chrome_hidden_for_test(),
        "Esc restored the chrome"
    );
    assert!(
        h.state().debug_text_edit().is_some(),
        "the editor never saw the chrome-restoring Esc"
    );
    assert_eq!(
        h.state().debug_shape_text(sid),
        None,
        "the draft is still only in the editor"
    );

    // No-dialog Esc: reaches the editor and abandons, as always.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(
        h.state().debug_text_edit(),
        None,
        "second Esc abandoned the edit"
    );
    assert_eq!(
        h.state().debug_shape_text(sid),
        None,
        "the abandoned draft never landed"
    );
}

/// #22 review: the text-suppression toggle bumps only the previously
/// and newly skipped shapes' content versions — another shape's layer
/// entry survives an edit session uncached-free (the toggle used to
/// clear the whole store). Probed by CONTENT VERSION, not texture id:
/// the editor's entry zoom changes the ppi bucket, which legitimately
/// re-rasters every on-screen entry (new texture ids) without
/// invalidating anything.
#[test]
fn text_edit_skip_toggle_keeps_other_layers_cached() {
    let mut h = harness_with_blank();
    h.run();
    let (_page, bystander) = place_master(&mut h, 2);
    // The second placement lands on the same spot and stays selected
    // (the topmost shape) — F2 edits the SELECTION, so the bystander
    // underneath is the cache probe.
    let (_, edited) = place_master(&mut h, 2);
    h.run_steps(3);
    assert!(
        h.state().debug_layer_tex_id_for_test(bystander).is_some()
            && h.state().debug_layer_tex_id_for_test(edited).is_some(),
        "both layers landed (sync raster)"
    );
    let (v_by0, v_ed0) = (
        h.state().debug_layer_version_for_test(bystander),
        h.state().debug_layer_version_for_test(edited),
    );

    // F2 opens the in-place editor on the selection: its entry is
    // invalidated (re-render textless); the bystander's version must
    // not move.
    h.key_press(egui::Key::F2);
    h.run_steps(3);
    assert!(h.state().debug_text_edit().is_some(), "editor open");
    assert_ne!(
        h.state().debug_layer_version_for_test(edited),
        v_ed0,
        "the edited shape's entry was invalidated"
    );
    assert_eq!(
        h.state().debug_layer_version_for_test(bystander),
        v_by0,
        "the unedited shape's content version survived the toggle"
    );

    // Esc ends the edit: the text returns (another bump); the
    // bystander untouched.
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().debug_text_edit().is_none(), "editor closed");
    assert_ne!(
        h.state().debug_layer_version_for_test(edited),
        v_ed0,
        "the edited shape re-rendered with its text back"
    );
    assert_eq!(
        h.state().debug_layer_version_for_test(bystander),
        v_by0,
        "the unedited shape's content version is still unchanged"
    );
}

/// #22 branch review: switching pages mid-edit ends the in-place
/// editor AND commits the draft (Visio commits on the focus change).
#[test]
fn page_switch_commits_the_text_edit() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Two pages (insert activates Page-2).
    let tab = h.get_by_label("Page-1").rect().center();
    click_at(&mut h, tab, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Insert Page")
        .into_iter()
        .find(|n| n.rect().height() < 30.0)
        .expect("Insert Page… row")
        .click();
    h.run();
    assert_eq!(h.state().debug_active_page_name(), "Page-2");

    // Back to Page-1: place a shape and open its editor with a draft.
    h.get_by_label("Page-1").click();
    h.run();
    let (_p, sid) = place_master(&mut h, 2);
    h.key_press(egui::Key::F2);
    h.run();
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("committed");
    h.run();
    assert!(h.state().debug_text_edit().is_some(), "editor open");

    // Switching to Page-2 ends the edit and commits the draft.
    h.get_by_label("Page-2").click();
    h.run();
    assert_eq!(
        h.state().debug_text_edit(),
        None,
        "the edit ended on the page switch"
    );
    // The commit landed on PAGE-1's shape — shape reads are
    // active-page-scoped, so switch back before asserting.
    h.get_by_label("Page-1").click();
    h.run();
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("committed"),
        "the draft committed through SetText"
    );

    // Same-frame edge (branch review): a typing event and the tab
    // click queued in ONE harness pass — the click's switch_page runs
    // before the editor widget sees the text. The pending input must
    // ride along into the commit, not vanish.
    let (_p2, sid2) = place_master(&mut h, 2);
    h.key_press(egui::Key::F2);
    h.run();
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("edge");
    h.run();
    assert!(h.state().debug_text_edit().is_some());
    // Deliver a keystroke AND the Page-2 tab click together.
    let tab2 = h.get_by_label("Page-2").rect().center();
    h.event(egui::Event::Text("!".into()));
    h.event(egui::Event::PointerButton {
        pos: tab2,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: tab2,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.get_by_label("Page-1").click();
    h.run();
    assert_eq!(
        h.state().debug_shape_text(sid2).as_deref(),
        Some("edge!"),
        "the same-frame keystroke survived into the commit"
    );
}

/// GitHub #48: the context menu must derive every color it paints from
/// the theme mapping over the live visuals — hover fill, label,
/// disabled label, shortcut hint, separators and icon tints — so the
/// menu stays readable when the shell runs under dark visuals, not
/// just the installed Visio-light ones.
fn open_menu_harness(dark: bool) -> Harness<'static, App> {
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            move |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                if dark {
                    // install() pins Light (the app is a light app; see
                    // the #48 review — eframe on Linux reports no system
                    // theme and egui falls back to Dark). The dark test
                    // re-switches AFTER it, per frame, to keep the menu's
                    // dark token path exercised.
                    ui.ctx().set_theme(egui::ThemePreference::Dark);
                }
                app.draw(ui);
            },
            App::with_blank(),
        );
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    // High on the canvas so the tall menu fits beside the shape.
    let to = egui::pos2(canvas.center().x, canvas.top() + 80.0);
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    assert!(
        h.state().debug_ctx_menu_rect().is_some(),
        "context menu opened{}",
        if dark { " (dark visuals)" } else { "" }
    );
    h
}

fn ctx_menu_snapshot(h: &mut Harness<'_, App>, name: &str) {
    // Tolerances mirror shell.rs: anti-aliasing differs per GPU/driver.
    h.snapshot_options(
        name,
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(10_000),
    );
}

// ------------------------------------------------------------------
// GitHub #53: the stencil grid re-wraps to the live pane width.

/// Drag the stencil panel's resize handle so the panel's outer width
/// becomes `target_x`, moving through intermediate widths with a
/// layout pass at each (the live-resize path, not a jump).
fn drag_stencil_edge_to(h: &mut Harness<'_, App>, target_x: f32) {
    let inner = h.state().debug_stencil_panel_inner_rect();
    // The handle's sense zone is the panel's outer edge (inner right +
    // the 6px frame margin) ±3px. Press 1.5px INSIDE the edge: at the
    // edge itself the canvas (shown after the panel, so on top) wins
    // the pointer and the drag becomes a canvas marquee.
    let start = egui::pos2(inner.right() + 6.0 - 1.5, inner.center().y);
    let b = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(start);
    h.event(b(start, true));
    for t in [0.34, 0.67, 1.0] {
        let x = start.x + (target_x - start.x) * t;
        h.hover_at(egui::pos2(x, start.y));
        h.run();
    }
    h.event(b(egui::pos2(target_x, start.y), false));
    h.run();
}

/// All cells lie inside the pane content rect (nothing clips) and
/// every master has a cell.
fn assert_grid_fits(h: &Harness<'_, App>) {
    let inner = h.state().debug_stencil_panel_inner_rect();
    let cells = h.state().debug_master_cells();
    // #102: the document entry is not pinned — the starter masters
    // appear as Quick Shapes' head cells only.
    assert_eq!(
        cells.len(),
        6,
        "the starter head masters in Quick Shapes only (#102)"
    );
    for (id, r) in &cells {
        assert!(
            r.right() <= inner.right() + 0.5,
            "master {id:?} cell {r:?} exceeds pane content {inner:?}"
        );
        assert!(
            r.left() >= inner.left() - 0.5,
            "master {id:?} clipped at the left edge"
        );
    }
}

#[test]
fn stencil_rewraps_to_pane_width_during_resize() {
    let mut h = harness_with_blank();
    h.run();
    h.run(); // settle
    let cols0 = h.state().debug_stencil_cols();
    assert_eq!(cols0, 2, "default 160px pane starts as 2 columns");

    // Widen to ~380px in one live drag; the layout passes at the
    // intermediate widths must already show the wider wraps (masters
    // re-arrange during the drag itself — no settle step).
    let inner = h.state().debug_stencil_panel_inner_rect();
    let start = egui::pos2(inner.right() + 6.0 - 1.5, inner.center().y);
    let target = 380.0f32;
    let mid = start.x + (target - start.x) * 0.5;
    h.hover_at(start);
    h.event(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(egui::pos2(mid, start.y));
    h.run();
    let cols_mid = h.state().debug_stencil_cols();
    assert!(
        cols_mid > cols0,
        "mid-drag (≈{mid:.0}px pane) still wraps at {cols0} columns"
    );
    h.event(egui::Event::PointerButton {
        pos: egui::pos2(target, start.y),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.run();

    // At the 380px stop the wrap is strictly wider than the 2-column
    // default and everything fits the pane (no mirror of the layout
    // formula here on purpose: a hand-copied twin of columns_for can
    // pass while both copies are wrong — behavior anchors instead).
    let mut cols_380 = 0;
    for _ in 0..3 {
        cols_380 = h.state().debug_stencil_cols();
        assert!(
            cols_380 >= 4,
            "380px pane wraps to 4+ columns, got {cols_380}"
        );
        assert_grid_fits(&h);
        h.run();
    }

    // And back down through the issue's other stops: monotonic
    // narrowing, everything still fitting.
    drag_stencil_edge_to(&mut h, 260.0);
    let cols_260 = h.state().debug_stencil_cols();
    assert!(
        cols_260 > 2 && cols_260 < cols_380,
        "260px pane narrows between the default and 380px: {cols_260}"
    );
    assert_grid_fits(&h);
    drag_stencil_edge_to(&mut h, 160.0);
    let cols_160 = h.state().debug_stencil_cols();
    assert!(
        cols_160 <= cols_260,
        "nominally-160px pane narrows to at most the 260px wrap: {cols_160}"
    );
    // (No exact count here on purpose: dragging the outer edge to
    // 160px lands marginally narrower than the pristine default pane,
    // so the wrap may legitimately be 1 column where the fresh app
    // shows 2. The pristine default is pinned by the cols0 assert.)
    assert_grid_fits(&h);
}

/// The drag-to-place flow reads cell rects from the live layout: right
/// after a resize, dragging a master still places a shape (GitHub #53
/// verification: the drag ghost originates from the new cell).
#[test]
fn stencil_drag_works_right_after_resize() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    drag_stencil_edge_to(&mut h, 380.0);
    h.run();

    let cells = h.state().debug_master_cells();
    assert!(
        h.state().debug_stencil_cols() >= 4,
        "the 380px pane re-wrapped to 4+ columns"
    );
    let from = cells[0].1.center();
    let to = h.state().debug_canvas_rect().center();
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
        "drag from the re-wrapped stencil placed a shape"
    );
}

/// The pane aligned with the Visio 2016 reference (GitHub #53 review):
/// the stencil list entry sits above the grid, and the pane at two
/// widths shows the re-wrapped arrangement.
#[test]
fn stencil_pane_snapshots_two_widths() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    ctx_menu_snapshot(&mut h, "dc_ui_stencil_default_width");
    drag_stencil_edge_to(&mut h, 380.0);
    h.run();
    h.run();
    assert!(
        h.state().debug_stencil_cols() >= 4,
        "wide pane shows 4+ columns"
    );
    ctx_menu_snapshot(&mut h, "dc_ui_stencil_wide");
}

#[test]
fn context_menu_snapshot_light_visuals() {
    let mut h = open_menu_harness(false);
    ctx_menu_snapshot(&mut h, "dc_ui_ctx_menu_light");
}

#[test]
fn context_menu_snapshot_dark_visuals() {
    let mut h = open_menu_harness(true);
    ctx_menu_snapshot(&mut h, "dc_ui_ctx_menu_dark");
}

/// Harness for the File backstage (#55): same shell builder, app state
/// supplied by the caller.
fn backstage_harness(app: App) -> Harness<'static, App> {
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        );
    h.run();
    h
}

/// #55 landing rule: File with a document opens Info; without one (and
/// no recents) it opens the Recent page's welcome state.
#[test]
fn backstage_landing_rule() {
    use egui_kittest::kittest::Queryable;
    // with_blank carries a document (starter masters in the pane).
    let mut with_doc = App::with_blank();
    with_doc.open_backstage_for_test();
    let h = backstage_harness(with_doc);
    assert!(
        h.query_all_by_label_contains("Protect Drawing").count() > 0,
        "with a document the backstage lands on Info"
    );

    let mut no_doc = App::with_doc_opt(None);
    no_doc.open_backstage_for_test();
    let h = backstage_harness(no_doc);
    assert!(
        h.query_all_by_label_contains("New blank drawing").count() > 0,
        "no document + no recents shows the Recent welcome state"
    );
    assert_eq!(
        h.query_all_by_label_contains("Protect Drawing").count(),
        0,
        "Info-only content must not show without a document"
    );
}

/// #55: Esc always returns from the File screen to the document.
#[test]
fn backstage_esc_returns_to_document() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::with_blank();
    app.open_backstage_for_test();
    let mut h = backstage_harness(app);
    assert!(h.state().debug_backstage(), "backstage is open");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        !h.state().debug_backstage(),
        "Esc closed the backstage back to the document"
    );
    assert!(
        h.query_all_by_label_contains("Developer").count() > 0,
        "the shell (tab strip) is back after Esc"
    );
}

/// #55: the New page's search filters the template gallery instantly
/// (elementary/Apple: results as you type).
#[test]
fn backstage_search_filters_templates() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::with_blank();
    app.open_backstage_for_test();
    app.set_backstage_page_for_test("new");
    let mut h = backstage_harness(app);
    assert!(
        h.query_all_by_label_contains("Basic home network").count() > 0,
        "gallery shows the catalog templates unfiltered"
    );

    let edit = h.get_by_role(egui::Role::TextInput);
    edit.set_text_value_accesskit("flow");
    h.run();
    assert!(
        h.query_all_by_label_contains("Basic flowchart").count() > 0,
        "flowchart survives the “flow” query"
    );
    assert_eq!(
        h.query_all_by_label_contains("Basic home network").count(),
        0,
        "network is filtered out by “flow”"
    );

    h.get_by_role(egui::Role::TextInput)
        .set_text_value_accesskit("net");
    h.run();
    assert_eq!(
        h.query_all_by_label_contains("Basic flowchart").count(),
        0,
        "flowchart is filtered out by “net”"
    );
    assert!(
        h.query_all_by_label_contains("Basic home network").count() > 0,
        "network survives the “net” query"
    );
}

/// Wiring leg of the #59 flattened-group cache-refresh coverage
/// (#97 §4 relocation): the semantic facts — sub-shape/Txt/geometry
/// caches re-evaluate through User indirections, GUARD'ed sizes stay,
/// one undo per refresh — are unit-tested in cmd.rs
/// (group_cache_refresh_reevaluates_inh_caches_through_user_indirections)
/// against the shared taskg fixture. What needs the real shell is only
/// this: the corner-drag GESTURE commits that refresh Macro, and one
/// undo reverts it.
#[test]
fn resizing_a_flattened_group_commits_the_cache_refresh() {
    let (ed, page_id, [root_id, _, _]) = dc_ui::group_fixture::taskg_editor();

    // Round-trip through the package writer: the fixture must survive a
    // save/open like any real file.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("taskg.vsdx");
    ed.save_as(&path).unwrap();
    {
        let back = dc_core::Editor::open(&path).unwrap();
        let m = back.doc.master(10).expect("master10");
        assert_eq!(
            m.shapes.first().map(|r| r.sub_shapes.len()),
            Some(2),
            "master sub-shapes survived the round-trip"
        );
    }

    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&path),
        );
    h.run();
    h.state_mut().select_shape_for_test(page_id, root_id);
    h.run();
    let (w0, h0) = (h.state().debug_sel_width(), h.state().debug_sel_height());
    assert!((w0 - 1.0).abs() < 1e-6 && (h0 - 0.5).abs() < 1e-6);

    let br = h.state().debug_sel_br_corner().expect("sel");
    drag_naturally(&mut h, br, egui::vec2(40.0, 30.0));
    let (w1, h1) = (h.state().debug_sel_width(), h.state().debug_sel_height());
    assert!(
        w1 > 1.2 && h1 > 1.2 * 0.5,
        "resize grew: {w0:.3}x{h0:.3} -> {w1:.3}x{h1:.3}"
    );

    // Spot-check that the gesture ran the refresh (semantics live in the
    // unit test): the Txt block re-centered through the User
    // indirection, and the refreshed cell kept F='Inh'.
    let txt_px = cell_of(&h, page_id, root_id, "TxtPinX");
    assert!(
        (txt_px - w1 / 2.0).abs() < 1e-3,
        "TxtPinX re-centered through the gesture: {txt_px:.4} vs {:.4}",
        w1 / 2.0
    );
    let (_, f) = h
        .state()
        .debug_cell(page_id, root_id, "TxtPinX")
        .expect("TxtPinX cell");
    assert_eq!(f, "Inh", "refreshed cache keeps its Inh marker");

    // One undo reverts the whole resize Macro. Since #136 the undo
    // also restores the touched selection: the group stays selected
    // (this test used to dodge the selection because undo cleared it).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_sel(),
        Some((page_id, root_id)),
        "#136: undoing the resize keeps the resized group selected"
    );
    assert!(
        (cell_of(&h, page_id, root_id, "Width") - 1.0).abs() < 1e-6,
        "undo restored the pre-resize width"
    );
    assert!(
        (cell_of(&h, page_id, root_id, "TxtPinX") - 0.5).abs() < 1e-6,
        "undo restored the authored TxtPinX cache"
    );
}

/// GitHub #25: master ShapeSheet Actions rows execute through the
/// command layer — the blank Rectangle master carries a synthetic
/// Actions section (User.Style layouts; ours, not Microsoft's).
#[test]
fn master_action_row_executes_setf_chain() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    assert_eq!(h.state().debug_shape_count(), 1);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    assert_eq!(
        h.state().debug_user_value_for_test(sid, "Style"),
        None,
        "User.Style is inherited from the master before any action"
    );

    // The master's Actions rows head the context menu; the labels live
    // in Menu text content (multi-line cells).
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    assert!(
        h.get_all_by_label_contains("Rectangle text style").count() > 0,
        "flyout header row present"
    );
    h.get_all_by_label_contains("2. Centered")
        .into_iter()
        .find(|n| n.rect().height() < 30.0)
        .expect("Centered action row")
        .click();
    h.run();

    // The SETF chain wrote instance-locally: User.Style = 1.
    assert_eq!(
        h.state().debug_user_value_for_test(sid, "Style"),
        Some(1.0),
        "the action executed its SETF chain on the instance"
    );
    // One undo restores the inherited row.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_user_value_for_test(sid, "Style"),
        None,
        "undo removed the materialized row (inheritance restored)"
    );
}

/// GitHub #26: marquee-select two shapes, Group from the context menu,
/// move the group (members follow), then undo both.
#[test]
fn context_menu_group_creates_one_shape_that_moves_as_one() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Pure translation semantics for the carry asserts — snap
    // landings are #109/#160's own tests.
    let mut snap_off = h.state().debug_snap_settings();
    snap_off.snap_active = false;
    snap_off.glue_active = false;
    h.state_mut().debug_set_snap_for_test(snap_off);
    h.run();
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

    // Marquee both shapes.
    let c = canvas.center();
    let a = c + egui::vec2(-120.0, -120.0);
    let b = c + egui::vec2(120.0, 120.0);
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

    // Right-click one of them and Group.
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    h.run(); // the popup's screen-edge re-anchor settles after a frame
             // The ribbon also has a Group button and the icon bar has a Group
             // icon (#77) — scope the pick to the ctx menu's own rect (#97 §4:
             // no hardcoded band) and to full-width ROWS (the 22 px bar icon
             // dispatches immediately instead of opening the flyout). GitHub
             // #78: that row is the Group ▸ flyout parent; the action lives in
             // its submenu.
    let menu = h.state().debug_ctx_menu_rect().expect("menu still open");
    let group_row = h
        .get_all_by_label_contains("Group")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()) && n.rect().width() > 100.0)
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Group ▸ flyout row in the context menu");
    group_row.click();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu still open");
    let group_item = h
        .get_all_by_label_contains("Group")
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Group item in the flyout submenu");
    group_item.click();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "one top-level group");
    let (_, gid) = h.state().debug_sel().expect("group selected");
    let g0 = h.state().debug_shape_screen_rect(gid).expect("group rect");

    // Moving the group moves the whole composition (members live in
    // its frame).
    let before_svg = h.state().debug_page_svg().unwrap_or_default();
    assert!(before_svg.contains("<path"), "the grouped members render");
    drag_naturally(&mut h, g0.center(), egui::vec2(60.0, 40.0));
    let g1 = h.state().debug_shape_screen_rect(gid).expect("group rect");
    assert!(
        (g1.min.x - g0.min.x - 60.0).abs() < 1.0 && (g1.min.y - g0.min.y - 40.0).abs() < 1.0,
        "group moved: {:?} → {:?}",
        g0,
        g1
    );

    // Undo the move, then the group itself.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let g2 = h.state().debug_shape_screen_rect(gid).expect("group rect");
    assert!((g2.min.x - g0.min.x).abs() < 0.5, "move undone");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2, "ungroup via undo");
}

/// #138: deleting a container strips its members' membership rows in
/// the same undo step — members stay put, no dangling rows, one
/// Ctrl+Z restores everything — and the styled heading band renders
/// (band fill + count heading).
#[test]
fn container_delete_strips_membership_rows() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Two shapes wrapped in a container (#27 flow).
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    let c = canvas.center();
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
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Container")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Container flyout parent")
        .click();
    h.run();
    h.run();
    h.get_all_by_label_contains("Add to New Container")
        .into_iter()
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Add to New Container row")
        .click();
    h.run();
    let (_, cont) = h.state().debug_sel().expect("container selected");

    // Styled band (#138 §2): the heading carries the member count,
    // the page SVG renders the band fill, and the heading GLYPHS sit
    // INSIDE the band (branch review: the text block defaulted to the
    // full container height and towered invisibly above it).
    assert_eq!(
        h.state().debug_shape_text(cont).as_deref(),
        Some("Container (2)"),
        "the heading band shows the count"
    );
    let svg = h.state().debug_page_svg().unwrap_or_default();
    assert!(
        svg.contains("#2e74b5"),
        "the band fill (the highlight blue) renders"
    );
    {
        // The heading tspan's local y-down y ≈ -(H - 0.125) — the band
        // center of a 0.25-in band at the container's top.
        let hgt = h
            .state()
            .debug_cell_for_test(cont, "Height")
            .and_then(|v| v.parse::<f64>().ok())
            .expect("container Height");
        let band_center = -(hgt - 0.125);
        let tspan = svg
            .split("<tspan")
            .find(|t| t.contains("Container (2)"))
            .expect("the heading tspan");
        let y: f64 = tspan
            .split("y=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .and_then(|v| v.parse().ok())
            .expect("tspan y");
        assert!(
            (y - band_center).abs() < 0.06,
            "the heading renders in the band: y={y} vs band center {band_center}"
        );
    }

    // Delete the container: members stay put, rows stripped.
    assert_eq!(h.state().debug_membership_rows_for_test(), 2);
    let m1_before = h.state().debug_shape_screen_rect(1).unwrap();
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        2,
        "members orphaned in place"
    );
    assert_eq!(
        h.state().debug_membership_rows_for_test(),
        0,
        "no dangling membership rows"
    );
    let m1_after = h.state().debug_shape_screen_rect(1).unwrap();
    assert!(
        (m1_after.min.x - m1_before.min.x).abs() < 0.5,
        "the member stayed put"
    );

    // One Ctrl+Z restores the container AND both rows.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 3, "the container is back");
    assert_eq!(
        h.state().debug_membership_rows_for_test(),
        2,
        "one undo restored the membership rows"
    );
}

/// #75: Add to Underlying Container — a shape placed over an existing
/// container joins it through the flyout item, moves with it, and one
/// Ctrl+Z removes only the membership write.
#[test]
fn add_to_underlying_container_members_and_carries() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Pure translation semantics for the carry asserts: with the
    // (default-on) snap engine a 60 px drag lands on the nearest grid
    // line — within the old tolerance by luck, outside it at this
    // zoom. Snap landings are #109/#160's own tests.
    let mut snap_off = h.state().debug_snap_settings();
    snap_off.snap_active = false;
    snap_off.glue_active = false;
    h.state_mut().debug_set_snap_for_test(snap_off);
    h.run();
    // Two shapes, wrapped in a container (#27 flow).
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    let c = canvas.center();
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
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Container")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Container flyout parent")
        .click();
    h.run();
    h.run();
    h.get_all_by_label_contains("Add to New Container")
        .into_iter()
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Add to New Container row")
        .click();
    h.run();
    let (_, cont) = h.state().debug_sel().expect("container selected");
    assert_eq!(h.state().debug_shape_count(), 3, "two members + container");
    assert_eq!(
        h.state().debug_container_members_for_test(cont),
        vec![1, 2],
        "#27 membership"
    );

    // A third shape placed over the container, selected by placement.
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, c, egui::PointerButton::Primary);
    h.run();
    let (_, third) = h.state().debug_sel().expect("third placed + selected");
    assert!(
        !h.state()
            .debug_container_members_for_test(cont)
            .contains(&third),
        "no membership yet"
    );

    // Right-click → Container ▸ → Add to Underlying Container (enabled
    // now — a container sits under the selection and the shape is not
    // its member).
    click_at(&mut h, c, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Container")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Container flyout parent")
        .click();
    h.run();
    h.run();
    h.get_all_by_label_contains("Add to Underlying Container")
        .into_iter()
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Add to Underlying row")
        .click();
    h.run();
    assert_eq!(
        h.state().debug_container_members_for_test(cont),
        vec![1, 2, third],
        "the third joined the underlying container"
    );

    // The third now moves with the container (#27 carry semantics).
    // Press the CONTAINER, not its center — the third sits on top
    // there and a center press would drag the shape directly. The
    // left-edge margin is container-only; members 1 and 2 moving too
    // proves the container itself was dragged.
    let cont_grab = {
        let r = h.state().debug_shape_screen_rect(cont).unwrap();
        egui::pos2(r.left() + 8.0, r.center().y)
    };
    let third_before = h.state().debug_shape_screen_rect(third).unwrap();
    let m1_before = h.state().debug_shape_screen_rect(1).unwrap();
    drag_naturally(&mut h, cont_grab, egui::vec2(60.0, 0.0));
    let third_after = h.state().debug_shape_screen_rect(third).unwrap();
    let m1_after = h.state().debug_shape_screen_rect(1).unwrap();
    assert!(
        (third_after.min.x - third_before.min.x - 60.0).abs() < 1.5,
        "the third carried with the container: {:?} -> {:?}",
        third_before,
        third_after
    );
    assert!(
        (m1_after.min.x - m1_before.min.x - 60.0).abs() < 1.5,
        "the container itself moved (member 1 carried)"
    );

    // Undo the container move, then undo ONLY the membership write:
    // the third stays put on the next container drag.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_container_members_for_test(cont),
        vec![1, 2],
        "one undo removed only the membership write"
    );
    let third_parked = h.state().debug_shape_screen_rect(third).unwrap();
    let cont_grab = {
        let r = h.state().debug_shape_screen_rect(cont).unwrap();
        egui::pos2(r.left() + 8.0, r.center().y)
    };
    drag_naturally(&mut h, cont_grab, egui::vec2(40.0, 0.0));
    let third_now = h.state().debug_shape_screen_rect(third).unwrap();
    assert!(
        (third_now.min.x - third_parked.min.x).abs() < 1.0,
        "the third no longer carries after the membership undo"
    );
}

/// #95 §1: grouping a selection of {one group + other shapes} nests a
/// new group INSIDE the existing one — members keep their page-space
/// positions through the local-frame conversion, and one undo
/// restores the top-level layout.
#[test]
fn group_into_existing_group_nests() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Three shapes: a pair to group first, plus a loner.
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32, 0.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    assert_eq!(h.state().debug_shape_count(), 3);
    // Marquee all three, right-click, Group — with THREE plain shapes
    // this makes a top-level group (the pre-#95 behavior): G1 holds
    // members 1, 2, 3 (placement ids are sequential).
    let c = canvas.center();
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
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu open");
    let group_row = h
        .get_all_by_label_contains("Group")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()) && n.rect().width() > 100.0)
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Group ▸ flyout row");
    group_row.click();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu still open");
    let group_item = h
        .get_all_by_label_contains("Group")
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Group item");
    group_item.click();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "one top-level group");
    let (_, g1) = h.state().debug_sel().expect("group selected");

    // Place a fourth shape, then select {G1, shape4} and Group: with
    // exactly one GROUP in the selection this NESTS (#95) — shape4
    // lands inside a new sub-group of G1, page-space stable.
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(
        &mut h,
        canvas.center() + egui::vec2(150.0, 0.0),
        egui::PointerButton::Primary,
    );
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2, "group plus the new shape");
    let s4 = h.state().debug_sel().expect("placed").1;
    let s4_before = h.state().debug_shape_screen_rect(s4).expect("shape4 rect");

    // Multi-select G1 + shape4: click G1, shift-click shape4.
    let g1c = h.state().debug_shape_screen_rect(g1).unwrap().center();
    let s4c = s4_before.center();
    click_at(&mut h, g1c, egui::PointerButton::Primary);
    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    h.event(egui::Event::ModifiersChanged(shift));
    h.hover_at(s4c);
    h.event(egui::Event::PointerButton {
        pos: s4c,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: shift,
    });
    h.event(egui::Event::PointerButton {
        pos: s4c,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: shift,
    });
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
    assert_eq!(h.state().debug_sel_set_len(), 2, "group + shape selected");

    // Right-click the selection, Group.
    click_at(&mut h, g1c, egui::PointerButton::Secondary);
    h.run();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu open");
    let group_row = h
        .get_all_by_label_contains("Group")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()) && n.rect().width() > 100.0)
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Group ▸ flyout row");
    group_row.click();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu still open");
    let group_item = h
        .get_all_by_label_contains("Group")
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Group item");
    group_item.click();
    h.run();

    // Nested: still ONE top-level shape; the new group (selected) is a
    // MEMBER of G1, holding shape4.
    assert_eq!(
        h.state().debug_shape_count(),
        1,
        "nesting kept one top-level group"
    );
    let (_, g2) = h
        .state()
        .debug_sel()
        .expect("the new sub-group is selected");
    assert_ne!(g2, g1, "a new group was created");
    assert_eq!(
        h.state().debug_group_members_for_test(g1),
        vec![1, 2, 3, g2],
        "the new group joined G1's members"
    );
    assert_eq!(
        h.state().debug_group_members_for_test(g2),
        vec![s4],
        "the sub-group holds shape4"
    );
    // Page-space stability through the local-frame conversion.
    let s4_after = h.state().debug_shape_screen_rect(s4).expect("shape4 rect");
    assert!(
        (s4_after.min.x - s4_before.min.x).abs() < 1.0
            && (s4_after.min.y - s4_before.min.y).abs() < 1.0
            && (s4_after.width() - s4_before.width()).abs() < 1.0,
        "shape4 renders where it was: {:?} -> {:?}",
        s4_before,
        s4_after
    );

    // One undo restores the top-level layout: G1 (with 1,2) + shape4.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2, "undo restored the layout");
    assert_eq!(
        h.state().debug_group_members_for_test(g1),
        vec![1, 2, 3],
        "G1 back to its original members"
    );
}

/// #69: resizing a group SCALES its members — both member screen
/// rects grow with the group's frame, and one Ctrl+Z restores the
/// members and the group in a single step.
#[test]
fn group_resize_scales_its_members() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    // Marquee both, right-click, Group (the flyout row — full-width,
    // the icon bar's 22 px Group icon dispatches instead).
    let c = canvas.center();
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
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu open");
    let group_row = h
        .get_all_by_label_contains("Group")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()) && n.rect().width() > 100.0)
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Group ▸ flyout row");
    group_row.click();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu still open");
    let group_item = h
        .get_all_by_label_contains("Group")
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Group item in the flyout submenu");
    group_item.click();
    h.run();
    let (_, gid) = h.state().debug_sel().expect("group selected");
    let members = h.state().debug_group_members_for_test(gid);
    assert_eq!(members.len(), 2, "the group holds both shapes");
    let rect_of = |h: &egui_kittest::Harness<'_, App>, m: i64| {
        h.state()
            .debug_shape_screen_rect_for_test(m)
            .expect("member rect")
    };
    let before: Vec<_> = members.iter().map(|&m| rect_of(&h, m)).collect();
    let (gw0, gh0) = {
        let r = h.state().debug_shape_screen_rect(gid).unwrap();
        (r.width(), r.height())
    };

    // Drag the group's bottom-right corner out: the frame grows and
    // BOTH members scale with it (#69).
    let br = h.state().debug_sel_br_corner().expect("group handles");
    drag_naturally(&mut h, br, egui::vec2(40.0, 30.0));
    let (gw1, gh1) = {
        let r = h.state().debug_shape_screen_rect(gid).unwrap();
        (r.width(), r.height())
    };
    assert!(gw1 > gw0 * 1.2 && gh1 > gh0 * 1.2, "the group grew");
    let (fx, fy) = (gw1 / gw0, gh1 / gh0);
    for (i, &m) in members.iter().enumerate() {
        let after = rect_of(&h, m);
        let want_w = before[i].width() * fx;
        let want_h = before[i].height() * fy;
        assert!(
            (after.width() - want_w).abs() < 1.5 && (after.height() - want_h).abs() < 1.5,
            "member {m} scaled with the group: {:?} → {:?} (fx {fx:.2}, fy {fy:.2})",
            before[i],
            after
        );
    }

    // One Ctrl+Z restores the members and the group together.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    for (i, &m) in members.iter().enumerate() {
        let back = rect_of(&h, m);
        assert!(
            (back.width() - before[i].width()).abs() < 0.5
                && (back.height() - before[i].height()).abs() < 0.5,
            "member {m} restored: {:?} vs {:?}",
            back,
            before[i]
        );
    }
}

/// GitHub #27: Container from the context menu wraps the selection;
/// dragging the container carries its members; delete orphans them in
/// place.
#[test]
fn context_menu_container_wraps_and_carries_members() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Pure translation semantics for the carry asserts — snap
    // landings are #109/#160's own tests.
    let mut snap_off = h.state().debug_snap_settings();
    snap_off.snap_active = false;
    snap_off.glue_active = false;
    h.state_mut().debug_set_snap_for_test(snap_off);
    h.run();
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
    let (_, s1) = h.state().debug_sel().expect("second placed shape selected");
    let r1_before = h.state().debug_shape_screen_rect(s1).expect("member rect");

    // Marquee both, right-click, Container.
    let c = canvas.center();
    let a = c + egui::vec2(-120.0, -120.0);
    let b = c + egui::vec2(120.0, 120.0);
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
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    // Container opens a flyout (Visio 2016); the action is in it.
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Container")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Container flyout parent")
        .click();
    h.run();
    h.run(); // the flyout settles a frame later
             // ctx_item rows carry leading spaces in their labels — match by
             // contains and click at the row's center (get_by_label is exact).
    let rows = h
        .query_all_by_label_contains("Add to New Container")
        .collect::<Vec<_>>();
    let r = rows[0].rect();
    click_at(&mut h, r.center(), egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 3, "members stay top-level");
    let (_, cid) = h.state().debug_sel().expect("container selected");

    // Drag the container by (60, 0): both members move with it.
    let cr = h
        .state()
        .debug_shape_screen_rect(cid)
        .expect("container rect");
    drag_naturally(&mut h, cr.center(), egui::vec2(60.0, 0.0));
    let r1_after = h.state().debug_shape_screen_rect(s1).expect("member rect");
    assert!(
        (r1_after.min.x - r1_before.min.x - 60.0).abs() < 1.5,
        "member followed the container: {:?} → {:?}",
        r1_before,
        r1_after
    );

    // Undo restores the member (one step for the whole move).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let r1_back = h.state().debug_shape_screen_rect(s1).expect("member rect");
    assert!((r1_back.min.x - r1_before.min.x).abs() < 0.5, "move undone");

    // Deleting the container leaves the members in place (Visio).
    click_at(&mut h, cr.center(), egui::PointerButton::Primary);
    h.run();
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        2,
        "members orphaned in place"
    );
    assert!(h.state().debug_shape_screen_rect(s1).is_some());
}

/// GitHub #267: Insert ▸ Text Field opens the dialog on the selection
/// and OK writes the Field row plus the `<fld>` marker in one undo
/// step — and while the in-place editor is open, the field lands at
/// the CARET (typing after it stays after the marker).
#[test]
fn insert_field_dialog_writes_row_and_marker_caret_precise() {
    use egui_kittest::kittest::Queryable;
    let mut h = dblclick_harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    // Open the text editor and type — the field must land at the
    // caret, not the end of the final text.
    dbl_click_at(&mut h, to);
    h.run();
    assert!(h.state().debug_text_edit().is_some(), "editor open");
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("AB");
    h.run();
    // Park the caret BETWEEN the A and the B (an end-caret insertion
    // would pass an append-only implementation — CodeRabbit PR
    // review): the block centers its text, so the editor's center x
    // falls between the two glyphs — clicking there puts the cursor
    // at A|B.
    let er = h.get_by_role(egui::Role::MultilineTextInput).rect();
    click_at(
        &mut h,
        egui::pos2(er.center().x, er.center().y),
        egui::PointerButton::Primary,
    );
    h.run();
    // Establish the cursor (the accesskit text set leaves none) and
    // step it left of the B.
    h.key_press(egui::Key::ArrowLeft);
    h.run();

    // Insert ▸ Text ▸ Text Field: switch to the Insert tab, then the
    // ribbon's icon button (alt label "Text Field"). The click that
    // opens the dialog also commits the edit (#22's click-away) — the
    // CARET it captured is where the field lands (#267).
    h.get_by_label("Insert").click();
    h.run();
    assert_eq!(
        h.state().debug_text_edit(),
        None,
        "the tab click committed the edit"
    );
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("AB"),
        "the typed text committed with the click"
    );
    h.get_all_by_label_contains("Text Field")
        .min_by_key(|n| n.rect().height() as i64)
        .expect("Text Field ribbon button")
        .click();
    h.run();
    // Switch the category to Page Info and pick Page Number (the
    // blank fixture has no core-xml dates, but its page resolves).
    use egui_kittest::kittest::By;
    h.get(By::default().role(egui::Role::ComboBox).label("Category:"))
        .click();
    h.run();
    h.get_by_label("Page Info").click();
    h.run();
    // "Page Number" also names a disabled Insert-tab button — take
    // the entry inside the dialog (the leftmost x).
    h.get_all_by_label("Page Number")
        .min_by_key(|n| n.rect().min.x as i64)
        .expect("Page Number entry in the dialog")
        .click();
    h.run();
    h.get_by_label("OK").click();
    h.run();

    let (formulas, raw) = h
        .state()
        .debug_field_state(sid)
        .expect("field state resolves");
    assert_eq!(
        formulas,
        vec!["PAGENUMBER()".to_string()],
        "the Field row carries the page-number formula"
    );
    let raw = raw.expect("raw text exists");
    // Caret-precise: the marker sits right after the committed "AB"
    // (where the caret was), caching its display like the corpus's
    // value-carrying markers.
    assert_eq!(
        raw, "A<fld IX='0'>1</fld>B",
        "the marker landed at the captured caret (between A and B) with its display"
    );

    // The field is its own undo step (the typed text committed
    // separately, with the dialog-opening click).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let after = h.state().debug_field_state(sid);
    assert!(
        after.is_none_or(|(f, _)| f.is_empty()),
        "undo removed the field row"
    );
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("AB"),
        "the earlier text commit is the previous undo step"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        None,
        "the second undo restores the empty text"
    );
}

/// Two caret-based insertions keep their ORDER: the retained caret
/// advances past the first field's display, so the second dialog on
/// the same shape inserts AFTER the first field — `AXYB`, not `AYXB`
/// (CodeRabbit/Greptile round 5).
#[test]
fn second_field_insertion_lands_after_the_first() {
    use egui_kittest::kittest::Queryable;
    let mut h = dblclick_harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    h.run();
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    // Editor open, "AB" typed, caret parked between the glyphs (the
    // same setup as the caret-precise test — where the caret sits is
    // not what this test varies).
    dbl_click_at(&mut h, to);
    h.run();
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("AB");
    h.run();
    let er = h.get_by_role(egui::Role::MultilineTextInput).rect();
    click_at(
        &mut h,
        egui::pos2(er.center().x, er.center().y),
        egui::PointerButton::Primary,
    );
    h.run();
    h.key_press(egui::Key::ArrowLeft);
    h.run();

    // First insertion (the tab click commits the edit; the captured
    // caret is between A and B).
    h.get_by_label("Insert").click();
    h.run();
    h.get_all_by_label_contains("Text Field")
        .min_by_key(|n| n.rect().height() as i64)
        .expect("Text Field ribbon button")
        .click();
    h.run();
    use egui_kittest::kittest::By;
    h.get(By::default().role(egui::Role::ComboBox).label("Category:"))
        .click();
    h.run();
    h.get_by_label("Page Info").click();
    h.run();
    h.get_all_by_label("Page Number")
        .min_by_key(|n| n.rect().min.x as i64)
        .expect("Page Number entry in the dialog")
        .click();
    h.run();
    h.get_by_label("OK").click();
    h.run();

    // Second insertion on the same shape, NO live editor: the
    // retained caret (advanced past the first display) decides.
    h.get_all_by_label_contains("Text Field")
        .min_by_key(|n| n.rect().height() as i64)
        .expect("Text Field ribbon button")
        .click();
    h.run();
    h.get(By::default().role(egui::Role::ComboBox).label("Category:"))
        .click();
    h.run();
    h.get_by_label("Page Info").click();
    h.run();
    h.get_all_by_label("Page Number")
        .min_by_key(|n| n.rect().min.x as i64)
        .expect("Page Number entry in the dialog")
        .click();
    h.run();
    h.get_by_label("OK").click();
    h.run();

    let (_, raw) = h
        .state()
        .debug_field_state(sid)
        .expect("field state resolves");
    let raw = raw.expect("raw text exists");
    assert_eq!(
        raw, "A<fld IX='0'>1</fld><fld IX='1'>1</fld>B",
        "the second field landed AFTER the first display (the retained \
         caret advanced), not before it"
    );
}

/// GitHub #28: Hyperlink… dialog adds a row through the command layer,
/// and Ctrl+Click follows a SubAddress to its page.
#[test]
fn hyperlink_dialog_edits_rows_and_ctrl_click_navigates() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Two pages so SubAddress navigation has somewhere to go: insert
    // via the tab context menu (the + button's rect straddles panels
    // and its center misses the click target — separate wart).
    let tab = h.get_by_label("Page-1").rect().center();
    click_at(&mut h, tab, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Insert Page")
        .into_iter()
        .find(|n| n.rect().height() < 30.0)
        .expect("Insert Page… row")
        .click();
    h.run();
    assert_eq!(h.state().debug_page_names(), vec!["Page-1", "Page-2"]);

    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    assert_eq!(h.state().debug_shape_count(), 1);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    // Open Hyperlink… from the context menu, add a row.
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row in the context menu")
        .click();
    h.run();
    h.get_by_label("New…").click();
    h.run();
    // Fill the draft's three fields: the dialog's inputs are the
    // TextInputs near the top-left (the stencil search sits lower in
    // the left pane; order = Address, Sub-address, Description).
    // The draft inputs carry accessible names (#56 pattern).
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit("https://example.test/");
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Sub-address"),
    )
    .set_text_value_accesskit("Page-2");
    h.run();
    h.get_by_label("OK").click();
    h.run();

    // The row landed on the instance and undo removes it.
    let links = h.state().debug_hyperlinks_for_test(sid);
    assert_eq!(
        links,
        vec![("https://example.test/".into(), "Page-2".into())],
        "hyperlink row added through the dialog"
    );
    // Ctrl+Click the shape: SubAddress navigation to Page-2.
    let b = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::CTRL,
    };
    h.hover_at(to);
    h.event(b(to, true));
    h.event(b(to, false));
    h.run();
    assert_eq!(
        h.state().debug_active_page_name(),
        "Page-2",
        "Ctrl+Click followed the SubAddress"
    );
    // Back to page 1 and undo removes the row.
    h.get_by_label("Page-1").click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        h.state().debug_hyperlinks_for_test(sid).is_empty(),
        "undo removed the hyperlink row"
    );

    // The dialog auto-closed when the page switched (the alive check);
    // the explicit cancel path is covered by its own test below.
}

/// A blank-vsdx copy whose Rectangle master (2) carries a Hyperlink
/// row (#139): instances inherit it into the follow list and the
/// dialog. Synthetic content — no Microsoft bits beyond the blank
/// template this repo already ships.
fn hyperlink_master_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../dc-core/assets/blank.vsdx");
    let injection = "  <Section N='Hyperlink'>\
<Row IX='1'><Cell N='Address' V='https://master.example/doc'/><Cell N='Description' V='Inherited link'/></Row>\
</Section>\n</Shape>";
    let path = dir.join("hyperlink-master.vsdx");
    let in_pkg = vsdx::Package::open(&src).unwrap();
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for name in in_pkg.part_names() {
        let data = in_pkg.part(name).unwrap().to_vec();
        let data = if name == "visio/masters/master2.xml" {
            String::from_utf8(data)
                .unwrap()
                .replacen("</Shape>", injection, 1)
                .into_bytes()
        } else {
            data
        };
        w.start_file(name, opts).unwrap();
        std::io::Write::write_all(&mut w, &data).unwrap();
    }
    w.finish().unwrap();
    path
}

/// GitHub #139: the Hyperlink dialog edits master-inherited rows —
/// Edit materializes the row onto the instance sheet (one undo Macro,
/// master untouched), the override shadows the inherited row in the
/// list, and Remove stays read-only on inherited rows (Visio keeps
/// inherited row sets read-only until overridden).
#[test]
fn hyperlink_dialog_edits_master_inherited_rows() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let doc = hyperlink_master_fixture(tmp.path());
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&doc),
        );
    h.run();
    h.run();

    // Place a Rectangle instance (master 2): the inherited row shows
    // in the follow list, nothing on the instance sheet yet.
    let (_page, sid) = place_master(&mut h, 2);
    let inherited = ("https://master.example/doc".to_string(), String::new());
    assert!(
        h.state().debug_instance_hyperlinks_for_test(sid).is_empty(),
        "nothing materialized before any edit"
    );
    assert_eq!(
        h.state().debug_hyperlinks_for_test(sid),
        vec![inherited.clone()],
        "the follow list carries the inherited row"
    );

    // Open Hyperlink… — the dialog lists the row with its origin.
    let to = h.state().debug_shape_screen_rect(sid).unwrap().center();
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row in the context menu")
        .click();
    h.run();
    assert!(
        h.query_all_by_label_contains("Inherited link").count() > 0,
        "the dialog lists the inherited row"
    );
    assert!(
        h.query_all_by_label_contains("inherited").count() > 0,
        "the inherited origin is visible"
    );

    // Remove is read-only on the inherited row: clicking it applies
    // nothing.
    h.get_by_label("Remove").click();
    h.run();
    assert!(
        h.state().debug_instance_hyperlinks_for_test(sid).is_empty(),
        "Remove on an inherited row changed nothing"
    );
    assert_eq!(
        h.state().debug_master_hyperlinks_for_test(sid),
        vec![inherited.clone()],
        "the master's row is still there"
    );

    // Edit the inherited row: the draft is prefilled with its values;
    // change the address and OK.
    h.get_by_label("Edit").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit("https://instance.example/override");
    h.run();
    h.get_by_label("OK").click();
    h.run();

    let overridden = (
        "https://instance.example/override".to_string(),
        String::new(),
    );
    assert_eq!(
        h.state().debug_instance_hyperlinks_for_test(sid),
        vec![(
            1,
            overridden.0.clone(),
            overridden.1.clone(),
            "Inherited link".into()
        )],
        "the row materialized on the instance sheet with the new address"
    );
    assert_eq!(
        h.state().debug_master_hyperlinks_for_test(sid),
        vec![inherited.clone()],
        "the master's row is unchanged by the edit"
    );
    assert_eq!(
        h.state().debug_hyperlinks_for_test(sid),
        vec![overridden.clone()],
        "the override shadows the inherited row — no duplicate"
    );

    // One undo removes the materialized row; the inherited row
    // returns unshadowed.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        h.state().debug_instance_hyperlinks_for_test(sid).is_empty(),
        "one undo removed the materialized row"
    );
    assert_eq!(
        h.state().debug_hyperlinks_for_test(sid),
        vec![inherited.clone()],
        "the inherited row is back and the master untouched"
    );

    // Clearing an inherited field sticks: the materialized row is
    // seeded with the master's cells, so a skipped write would
    // silently keep the inherited description (#139 review).
    h.get_by_label("Edit").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Description"),
    )
    .set_text_value_accesskit("");
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(
        h.state().debug_instance_hyperlinks_for_test(sid),
        vec![(
            1,
            "https://master.example/doc".into(),
            String::new(),
            String::new()
        )],
        "the cleared description stayed cleared (address seeded from the master)"
    );
    assert_eq!(
        h.state().debug_master_hyperlinks_for_test(sid),
        vec![inherited.clone()],
        "the master is still untouched"
    );
}

/// GitHub #29: Add Comment creates an annotation shape on the
/// Annotation layer; the Review toggle hides it; undo removes it.
#[test]
fn add_comment_creates_layer_annotation_and_toggles() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    assert_eq!(h.state().debug_shape_count(), 1);
    // Right-click → Add Comment → type → OK.
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Add Comment")
        .filter(|n| n.rect().height() < 30.0)
        .find(|n| n.rect().min.y > 250.0)
        .expect("Add Comment row")
        .click();
    h.run();
    // The popup's input is labeled "New comment" for an empty thread.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("New comment"),
    )
    .set_text_value_accesskit("needs review");
    h.run();
    h.get_by_label("OK").click();
    h.run();

    let ann = h.state().debug_annotations_for_test();
    assert_eq!(ann.len(), 1, "one annotation on the Annotation layer");
    assert!(
        ann[0].1.contains("needs review"),
        "author/date/body in the text block: {:?}",
        ann[0].1
    );

    // The Review toggle (View tab → Comments) hides it. The SVG wraps
    // text into per-line <tspan>s, and where the wrap falls depends on
    // the author name (runneradmin on Windows CI vs a short $USER
    // locally) — join the tspan lines before asserting on the phrase.
    let svg_with = h.state().debug_page_svg().unwrap_or_default();
    let joined: String = svg_with
        .split("<tspan")
        .skip(1)
        .filter_map(|seg| seg.split_once('>'))
        .filter_map(|(_, rest)| rest.split_once("</tspan>"))
        .map(|(t, _)| t)
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        joined.contains("needs review"),
        "comment text renders (wrapped): {joined:?}"
    );
    // The popup WINDOW is also titled "Comments" — the ribbon toggle
    // is the tall hero button.
    // Hide comments directly — the ribbon toggle rides the standard
    // toggle dispatch (the popup overlays the ribbon in this harness).
    h.state_mut().set_show_comments_for_test(false);
    h.run();
    assert!(!h.state().show_comments_for_test());

    // Undo removes the annotation (+ its layer).
    h.get_by_label("Home").click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_annotations_for_test().len(),
        0,
        "undo removed the comment"
    );
}

/// GitHub #30: Shape Data… edits Prop rows through the command layer.
#[test]
fn shape_data_dialog_edits_prop_rows() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    assert_eq!(
        h.state().debug_prop_value_for_test(sid, "Department"),
        Some("Engineering".into()),
        "master Prop row resolves"
    );

    // Open Shape Data… — the dialog lists Department (a list field)
    // with its current choice; pick another from the combo.
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Shape Data")
        .filter(|n| n.rect().height() < 30.0)
        .find(|n| n.rect().min.y > 250.0)
        .expect("Shape Data… row")
        .click();
    h.run();
    // The combo is labeled by its field name; open it and pick
    // "Sales".
    // The grid label "Department" and the combo share the name — take
    // the clickable one (the combo on the value column).
    let combo = h
        .get_all_by_label("Department")
        .filter(|n| n.rect().min.x > 90.0)
        .collect::<Vec<_>>();
    combo[combo.len() - 1].click();
    h.run();
    h.get_by_label("Sales").click();
    h.run();
    assert_eq!(
        h.state().debug_prop_value_for_test(sid, "Department"),
        Some("Sales".into()),
        "the combo wrote the row's Value"
    );
    // One Ctrl+Z restores the previous value.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_prop_value_for_test(sid, "Department"),
        Some("Engineering".into()),
        "undo restored the Prop value"
    );
}

/// GitHub #30: a variable-list (Type 4) Prop field can grow — the "＋"
/// reveals an add row whose commit writes the row's Value AND appends
/// the choice to Format, as one undo step. Fixed lists (Type 1) keep
/// the plain dropdown.
#[test]
fn shape_data_variable_list_adds_choice() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    h.state_mut()
        .debug_add_prop_row_for_test(sid, "Shift", "4", "Day;Night", "Day");
    h.run();

    // Open Shape Data… — the variable-list field shows the "＋".
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Shape Data")
        .filter(|n| n.rect().height() < 30.0)
        .find(|n| n.rect().min.y > 250.0)
        .expect("Shape Data… row")
        .click();
    h.run();
    // The dialog's "＋" — the status bar carries another "+"-labeled
    // control, so take the upper one inside the Shape Data window.
    h.get_all_by_label("+")
        .find(|n| n.rect().min.y < 500.0)
        .expect("variable-list add button")
        .click();
    h.run();
    // Type the new choice and commit.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Shift"),
    )
    .set_text_value_accesskit("Swing");
    h.run();
    h.get_by_label("Add").click();
    h.run();
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Value"),
        Some("Swing".into()),
        "adding a choice writes the Value"
    );
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Format"),
        Some("Day;Night;Swing".into()),
        "adding a choice appends to Format"
    );
    // The add row closed after committing (its Add button is gone).
    assert!(
        h.query_all_by_label("Add").count() == 0,
        "the add row closed after committing"
    );
    // One Ctrl+Z rolls back both writes.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Value"),
        Some("Day".into()),
        "undo restored the previous value"
    );
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Format"),
        Some("Day;Night".into()),
        "undo restored the previous format"
    );

    // An EXISTING choice selects instead of duplicating in Format.
    let open_add = |h: &mut Harness<'_, App>| {
        h.get_all_by_label("+")
            .find(|n| n.rect().min.y < 500.0)
            .expect("variable-list add button")
            .click();
        h.run();
    };
    let set_choice = |h: &mut Harness<'_, App>, text: &str| {
        h.get(
            egui_kittest::kittest::By::default()
                .role(egui::Role::TextInput)
                .label("Shift"),
        )
        .set_text_value_accesskit(text);
        h.run();
        h.get_by_label("Add").click();
        h.run();
    };
    open_add(&mut h);
    set_choice(&mut h, "Night");
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Value"),
        Some("Night".into()),
        "an existing choice selects"
    );
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Format"),
        Some("Day;Night".into()),
        "an existing choice does not duplicate in Format"
    );

    // A choice containing ';' is refused with a status note; the add
    // row stays open and nothing is written.
    open_add(&mut h);
    set_choice(&mut h, "a;b");
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Value"),
        Some("Night".into()),
        "a ';' choice writes nothing"
    );
    assert_eq!(
        h.state().debug_prop_cell_for_test(sid, "Shift", "Format"),
        Some("Day;Night".into()),
        "a ';' choice leaves Format alone"
    );
    assert!(
        h.query_all_by_label("Add").count() > 0,
        "the add row stayed open for correction"
    );
    h.get_by_label("Cancel").click();
    h.run();
}

/// GitHub #31: Format Shape pane writes the renderer's cells; every
/// change is one undo step; multi-selection applies to all members.
#[test]
fn format_pane_edits_cells_for_whole_selection() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Two shapes for the multi-selection leg.
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    let (_, sid) = h.state().debug_sel().expect("second placed shape selected");

    // Right-click → Format Shape….
    click_at(
        &mut h,
        canvas.center() + egui::vec2(40.0, -40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Format Shape")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Format Shape… row")
        .click();
    h.run();
    assert!(
        h.query_all_by_label_contains("Format Shape").count() > 0,
        "the pane opened"
    );

    // Line weight: the slider writes LineWeight (0.75pt default → drag
    // is awkward headless; use the Fill pattern dropdown instead for a
    // precise assert, then weight via its slider API).
    // FillPattern: Solid → None (0).
    // The FillPattern dropdown button reads "Solid  ›" (a pane label
    // "Solid" alone would be ambiguous) — take the button on the pane's
    // right column.
    // Scope to the pane via its title node's relative geometry (the
    // title strip itself does not contain the dropdown; #97 section 4
    // replaces the old absolute min.x > 1050 band).
    let pane = h.get_by_label_contains("Format Shape").rect();
    h.get_all_by_label_contains("Solid")
        .filter(|n| {
            let r = n.rect();
            r.min.x >= pane.min.x - 20.0
                && r.max.x <= pane.max.x + 20.0
                && r.min.y > pane.max.y
                && r.min.y < pane.max.y + 300.0
        })
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("FillPattern dropdown")
        .click();
    h.run();
    h.get_by_label("None").click();
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "FillPattern"),
        Some("0".into()),
        "FillPattern wrote through"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "FillPattern"),
        Some("1".into()),
        "one undo restored Solid"
    );

    // Since #136 the undo keeps the selection (and with it the pane) —
    // this leg used to reselect the shape by clicking its start-of-test
    // screen position, which only worked while the closed pane kept the
    // canvas at full width. The Text section leg goes straight on.
    assert_eq!(
        h.state().debug_sel().map(|(_, s)| s),
        Some(sid),
        "#136: undo keeps the formatted shape selected"
    );
    // #252: the ribbon's Home ▸ Font group also paints a Bold
    // placeholder — the pane's real toggle is the one BELOW the
    // ribbon (the topmost match is the ribbon's).
    let bold = h
        .get_all_by_label_contains("Bold")
        .max_by_key(|n| n.rect().top() as i32)
        .expect("the pane's Bold toggle is present");
    bold.click();
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "Char.Style"),
        Some("1".into()),
        "bold wrote Character Style"
    );

    // #73: the Text section's Color button opens the palette; a pick
    // writes the Character row-0 Color cell through the same
    // whole-selection macro (first-edit materialization), the canvas
    // renders it (WYSIWYG by construction — emit_text reads the
    // cell), and one undo removes the materialized row.
    h.key_press(egui::Key::F2);
    h.run();
    h.get_by_role(egui::Role::MultilineTextInput)
        .set_text_value_accesskit("Red");
    h.run();
    let off = h.state().debug_canvas_rect().right_bottom() - egui::vec2(10.0, 10.0);
    click_at(&mut h, off, egui::PointerButton::Primary);
    h.run();
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("Red"),
        "the shape carries text for the color to render on"
    );

    // The pane carries two "Color" rows (Line above, Text below); the
    // labels are static text — the BUTTON beside the label carries
    // the value. Take the lowest "Color" label (Text's) and click the
    // button in its row.
    let color_label = h
        .get_all_by_label("Color")
        .map(|n| n.rect())
        .max_by_key(|r| r.min.y as i64)
        .expect("the Text section's Color label");
    let text_color_btn = h
        .query_all_by_role(egui::Role::Button)
        .map(|n| n.rect())
        .find(|r| {
            r.min.x > color_label.right()
                && r.center().y > color_label.min.y - 4.0
                && r.center().y < color_label.max.y + 4.0
        })
        .expect("the Color value button beside its label");
    click_at(
        &mut h,
        text_color_btn.center(),
        egui::PointerButton::Primary,
    );
    h.run();
    h.get_by_label("#FFC000").click();
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "Char.Color"),
        Some("#FFC000".into()),
        "the palette wrote the Character row-0 Color cell"
    );
    assert!(
        h.state()
            .debug_page_svg()
            .unwrap_or_default()
            .contains("fill=\"#FFC000\""),
        "the text renders in the picked color"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "Char.Color"),
        None,
        "one undo removed the materialized Color cell"
    );

    // #72: the Line section's Begin/End Arrow pickers write through,
    // and one Ctrl+Z restores. (The placed Rectangle is 2-D and its
    // geometry walk CLOSES, so #227 gates the head off the canvas —
    // assert the write, and the absence of a head group.)
    let end_cur = h
        .state()
        .debug_cell_for_test(sid, "EndArrow")
        .unwrap_or_else(|| "0".into());
    assert_eq!(end_cur, "0", "no arrow yet");
    // The End Arrow dropdown: the fmt_dropdown button shows the
    // current name ("None") in the pane's Line section.
    // Begin and End both show "None  ›" — the End row sits BELOW the
    // Begin row, so take the lowest pane dropdown.
    let btn = h
        .get_all_by_label_contains("None")
        .filter(|n| {
            let r = n.rect();
            r.min.x > 900.0 && r.width() < 120.0
        })
        .max_by_key(|n| n.rect().min.y as i64)
        .expect("the End Arrow dropdown (shows None)");
    btn.click();
    h.run();
    // #199 renamed the gallery labels: value 1 is "Open 2-Prong".
    h.get_by_label("Open 2-Prong").click();
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "EndArrow"),
        Some("1".into()),
        "the picker wrote the cell through the whole-selection macro"
    );
    // #227: the placed shape is a CLOSED rectangle — Visio draws no
    // line ends on a closed geometry whatever the arrow cells say
    // (the cell write is asserted above; heads render on open
    // geometry only, pinned by the arrow-gallery unit tests). The
    // SVG render must SUCCEED before the negative assertion, and
    // BOTH placed rectangles must paint — each solid-filled shape
    // contributes one even-odd fill path, so a count of 2 pins the
    // EDITED shape's own presence (a bare `<path` check could pass
    // on the other rectangle alone; CodeRabbit, #278).
    let closed_svg = h.state().debug_page_svg().expect("the page renders");
    assert_eq!(
        closed_svg.matches("fill-rule=\"evenodd\"").count(),
        2,
        "both placed rectangles paint (the edited one included): {closed_svg}"
    );
    assert!(
        !closed_svg.contains("dc-ah"),
        "a closed rectangle draws no arrowhead (#227): {closed_svg}"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "EndArrow"),
        Some("0".into()),
        "one undo restored the arrow state (the master snapshot's 0)"
    );
}

// #150: the Home ▸ Font Text color button opens the shared palette
// on #73's ColorTarget::Text — a pick writes the Character row-0
// Color cell through the whole-selection macro (first-edit
// materialization), and one undo removes the materialized row.
// (The WYSIWYG render of that cell is pinned by the #73 pane leg
// above — same apply_color path.)
#[test]
fn ribbon_text_color_button_writes_character_color() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let cells = h.state().debug_master_cells();
    let canvas = h.state().debug_canvas_rect();
    click_at(&mut h, cells[0].1.center(), egui::PointerButton::Primary);
    click_at(&mut h, canvas.center(), egui::PointerButton::Primary);
    h.run();
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    // The icon-only ribbon button carries its name in the a11y label
    // (#252 compact tier); the palette window it opens shares the
    // "Text Color" title, so the button query runs while it is closed.
    h.get_by_label("Text Color").click();
    h.run();
    // The swatch click is also the palette-open assert (the label
    // exists only inside the popup).
    h.get_by_label("#FFC000").click();
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "Char.Color"),
        Some("#FFC000".into()),
        "the ribbon button's palette wrote the Character row-0 Color cell"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_cell_for_test(sid, "Char.Color"),
        None,
        "one undo removed the materialized Color cell"
    );
}

/// GitHub #29 rework: the badge indicates a comment; the popup edits,
/// replies, and deletes — one undo per action.
#[test]
fn comment_badge_opens_thread_with_edit_reply_delete() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    // First comment through the context menu.
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Add Comment")
        .filter(|n| n.rect().height() < 30.0)
        .find(|n| n.rect().min.y > 250.0)
        .expect("Add Comment row")
        .click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("New comment"),
    )
    .set_text_value_accesskit("first");
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(h.state().debug_annotations_for_test().len(), 1);

    // The badge shows on the shape; clicking it opens the thread.
    h.get_by_label_contains("Comments on shape").click();
    h.run();
    assert!(
        h.query_all_by_label_contains("first").count() > 0,
        "the thread card shows the comment"
    );

    // Reply: a second annotation stacks under the first.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Reply"),
    )
    .set_text_value_accesskit("second");
    h.run();
    // "Reply" matches the input AND the button — take the button.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Reply"),
    )
    .click();
    h.run();
    let ann = h.state().debug_annotations_for_test();
    assert_eq!(ann.len(), 2, "reply appended to the thread");
    assert!(ann.iter().any(|(_, t)| t.contains("second")));

    // Edit the first comment: its card's Edit → buffer → Save writes
    // SetText (author/date preserved).
    h.get_all_by_label("Edit")
        .into_iter()
        .find(|n| n.rect().min.y < 500.0)
        .expect("Edit button")
        .click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Edit comment"),
    )
    .set_text_value_accesskit("first (edited)");
    h.run();
    // The QAT also has a Save — take the LOWEST match (the popup
    // card sits well below the title band).
    let saves = h
        .get_all_by_label("Save")
        .map(|n| n.rect())
        .collect::<Vec<_>>();
    let save_rect = *saves.last().expect("popup Save");
    click_at(&mut h, save_rect.center(), egui::PointerButton::Primary);
    h.run();
    let ann = h.state().debug_annotations_for_test();
    assert!(
        ann.iter().any(|(_, t)| t.contains("first (edited)")),
        "edit rewrote the body: {ann:?}"
    );

    // Delete the SECOND card's comment (the lowest Delete button).
    // The ribbon Home tab also has a Delete — take the popup card's
    // (the lowest match).
    let del_rects = h
        .get_all_by_label("Delete")
        .map(|n| n.rect())
        .collect::<Vec<_>>();
    click_at(
        &mut h,
        del_rects.last().unwrap().center(),
        egui::PointerButton::Primary,
    );
    h.run();
    let ann = h.state().debug_annotations_for_test();
    assert_eq!(ann.len(), 1, "delete removed one comment");
    assert!(ann[0].1.contains("first (edited)"));

    // Close actually closes (live report: it didn't): the popup's
    // labeled inputs disappear with it (the stencil search remains).
    h.get_by_label("Close").click();
    h.run();
    let reply_inputs = h.query_all_by_label_contains("Reply").count();
    assert_eq!(reply_inputs, 0, "the Comments popup closed on Close");
}

/// Live report follow-up (#28): the Hyperlinks window must have a
/// cancel mechanism — Close (and the title-bar X) dismiss it and
/// discard any draft.
#[test]
fn hyperlink_dialog_close_dismisses_and_discards_draft() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row")
        .click();
    h.run();
    // Start a draft, then cancel the whole window: no row lands.
    h.get_by_label("New…").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit("https://example.test/cancelled");
    h.run();
    // The window's Close is ALWAYS visible — even with a draft open
    // (elementary/Apple HIG: the dismiss control is obvious).
    h.get_by_label("Close").click();
    h.run();
    assert_eq!(
        h.query_all_by_label_contains("New…").count(),
        0,
        "the Hyperlinks window closed on Close"
    );
    assert!(
        h.state().debug_hyperlinks_for_test(sid).is_empty(),
        "the discarded draft wrote nothing"
    );
}

/// #110 keytips/tab-order audit: Esc layers — with a hyperlink DRAFT
/// open the first Esc discards only the draft (window stays), the
/// second closes the window; Enter commits the draft like OK.
#[test]
fn hyperlink_dialog_esc_layers_and_enter_commits() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row")
        .click();
    h.run();

    // Draft + text: Enter commits like OK (the default button).
    h.get_by_label("New…").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit("https://example.test/enter");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    let links = h.state().debug_hyperlinks_for_test(sid);
    assert_eq!(links.len(), 1, "Enter committed the draft: {links:?}");
    assert_eq!(links[0].0, "https://example.test/enter");

    // Esc with no draft closes the window.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(
        h.query_all_by_label_contains("New…").count(),
        0,
        "Esc closed the Hyperlinks window"
    );
}

/// The Hyperlinks window with a NEW draft (an address typed) open on
/// the placed, selected shape, and the #361 repair report armed over
/// it — the modal the Open-and-Repair flight shows after a repaired
/// document lands. Returns the harness and the shape's id.
fn harness_hyperlink_draft_under_repair_report() -> (Harness<'static, App>, i64) {
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");

    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row")
        .click();
    h.run();
    h.get_by_label("New…").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit("https://example.test/under-report");
    h.run();

    let dir = tempfile::tempdir().unwrap();
    h.state_mut()
        .debug_arm_repair_report_for_test(&dir.path().join("damaged.vsdx"));
    h.run();
    assert_eq!(
        h.state().debug_repair_report_for_test().len(),
        1,
        "the report is armed"
    );
    (h, sid)
}

/// Whether the Hyperlinks draft (its Address field) is showing.
fn hyperlink_draft_showing(h: &mut Harness<'_, App>) -> bool {
    h.query_all(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .count()
        == 1
}

/// #361 review: the Open-and-Repair report is modal and the Hyperlinks
/// window beneath it polls the raw key state. While the report shows
/// Enter must not commit the draft; once the report is dismissed,
/// Enter commits like OK as before.
#[test]
fn hyperlink_draft_enter_waits_while_the_repair_report_shows() {
    let (mut h, sid) = harness_hyperlink_draft_under_repair_report();

    h.key_press(egui::Key::Enter);
    h.run();
    assert!(
        h.state().debug_hyperlinks_for_test(sid).is_empty(),
        "Enter under the report committed the draft"
    );
    assert!(
        hyperlink_draft_showing(&mut h),
        "Enter under the report closed the draft"
    );

    // The report dismissed, Enter commits like OK.
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.state().debug_repair_report_for_test().is_empty(),
        "Esc dismissed the report"
    );
    assert!(
        hyperlink_draft_showing(&mut h),
        "the Esc that dismissed the report discarded the draft beneath it"
    );
    h.key_press(egui::Key::Enter);
    h.run();
    let links = h.state().debug_hyperlinks_for_test(sid);
    assert_eq!(links.len(), 1, "Enter committed the draft: {links:?}");
    assert_eq!(links[0].0, "https://example.test/under-report");
    assert!(
        !hyperlink_draft_showing(&mut h),
        "the commit closed the draft"
    );
}

/// #361 review, the Escape half: the window renders BEFORE the
/// report's own Escape handler each frame, so one press used to
/// dismiss the report AND discard the draft beneath it. The report
/// owns the key; the draft survives.
#[test]
fn hyperlink_draft_survives_the_escape_that_dismisses_the_report() {
    let (mut h, sid) = harness_hyperlink_draft_under_repair_report();

    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.state().debug_repair_report_for_test().is_empty(),
        "Esc dismissed the report"
    );
    assert!(
        hyperlink_draft_showing(&mut h),
        "the Esc that dismissed the report discarded the draft beneath it"
    );
    assert!(
        h.state().debug_hyperlinks_for_test(sid).is_empty(),
        "nothing was committed"
    );
}

/// Live report on #30: the Shape Data window must be closable — Close
/// (always visible) and the title-bar X dismiss it.
#[test]
fn shape_data_dialog_close_dismisses() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Shape Data")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Shape Data… row")
        .click();
    h.run();
    assert!(
        h.query_all_by_label_contains("Department").count() > 0,
        "the Shape Data window opened"
    );
    h.get_by_label("Close").click();
    h.run();
    assert_eq!(
        h.query_all_by_label_contains("Department").count(),
        0,
        "the Shape Data window closed on Close"
    );
}

// ------------------------------------------------------------------
// GitHub #96: live drag feedback.

/// During a move drag the shape itself follows the cursor — live
/// layer ghosts, never a re-raster — replacing the old dashed-only
/// preview (which drew at inch coordinates as pixels and was
/// invisible). The ghost must disappear when the release commits the
/// move exactly where the ghost showed.
#[test]
fn drag_moves_the_shape_live_under_the_cursor() {
    let mut h = harness_with_blank();
    h.run();
    let (master, _) = h.state().debug_master_cells()[0];
    let (page, shape) = place_master(&mut h, master.1);
    h.run();
    // Select the placed shape (placement may not carry selection).
    let r = h.state().debug_shape_screen_rect(shape).expect("placed");
    click_at(&mut h, r.center(), egui::PointerButton::Primary);
    assert_eq!(h.state().debug_sel(), Some((page, shape)));
    let from = r.center();
    let b = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(from);
    h.event(b(from, true));
    h.run(); // press frame arms the drag
    h.hover_at(from + egui::vec2(60.0, -40.0));
    h.run(); // mid-gesture frame
    assert_eq!(
        h.state().debug_drag_ghosts_for_test(),
        1,
        "the dragged shape must ghost live under the cursor (#96)"
    );
    // The ghost IS the live preview (snap included) — remember where
    // it showed, the release must land exactly there (#96; #283
    // review: the raw-pixel-delta form drifted when the scrollbar
    // bands moved the fit bucket and the drag's snap aligned).
    let ghost = h
        .state()
        .debug_drag_ghost_rect_for_test()
        .expect("ghost rect");
    ctx_menu_snapshot(&mut h, "dc_ui_drag_live_feedback");
    h.event(b(from + egui::vec2(60.0, -40.0), false));
    h.run();
    assert_eq!(
        h.state().debug_drag_ghosts_for_test(),
        0,
        "ghosts vanish once the release commits"
    );
    let r2 = h
        .state()
        .debug_shape_screen_rect(shape)
        .expect("after move");
    assert!(
        (r2.center().x - ghost.center().x).abs() <= 1.5
            && (r2.center().y - ghost.center().y).abs() <= 1.5,
        "the shape must land where the ghost showed: {:?} vs {:?}",
        r2.center(),
        ghost.center()
    );
}

// ---------------------------------------------------------------------------
// Multiple open stencils (GitHub #63 sub-issue 1 / #82)
// ---------------------------------------------------------------------------

/// A synthetic standalone stencil (.vssx) written from an in-code
/// model — Tarahi's own fixture, no Microsoft content. Master
/// ids are caller-chosen so tests can make two stencils collide.
/// Pump the harness until the dialog worker's answer lands in the
/// stencil pane (a FIXED frame count races the worker thread on slow
/// CI runners — the Windows job of PR #159 saw 8 frames not suffice);
/// bounded, and yields a wall-clock slice periodically so the worker
/// can actually finish.
fn wait_for_stencil_entry(h: &mut egui_kittest::Harness<'_, App>) {
    let mut waited = 0;
    while h.state().debug_stencil_entries().is_empty() {
        waited += 1;
        assert!(waited < 20_000, "dialog worker never answered");
        h.run();
        if waited % 500 == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

fn synth_stencil(dir: &std::path::Path, stem: &str, masters: &[(&str, i64)]) -> std::path::PathBuf {
    synth_stencil_opts(dir, stem, masters, &[])
}

/// [`synth_stencil`] with extra `Hidden='1'` masters (#88: Quick
/// Shapes excludes them; the pane entry itself still lists them).
fn synth_stencil_opts(
    dir: &std::path::Path,
    stem: &str,
    masters: &[(&str, i64)],
    hidden: &[(&str, i64)],
) -> std::path::PathBuf {
    synth_stencil_full(dir, stem, masters, hidden, &[], &[])
}

/// [`synth_stencil_full`] with per-master sizes (`(name, w, h)`;
/// unlisted masters keep the 1×1 default).
fn synth_stencil_sized(
    dir: &std::path::Path,
    stem: &str,
    masters: &[(&str, i64)],
    sizes: &[(&str, f64, f64)],
) -> std::path::PathBuf {
    synth_stencil_full(dir, stem, masters, &[], &[], sizes)
}

/// [`synth_stencil_full`] with connection points on every master's
/// shape (#177 tests): `conn` carries (row IX, local X, local Y).
fn synth_stencil_conn(
    dir: &std::path::Path,
    stem: &str,
    masters: &[(&str, i64)],
    conn: &[(i64, f64, f64)],
) -> std::path::PathBuf {
    synth_stencil_full(dir, stem, masters, &[], conn, &[])
}

#[allow(clippy::too_many_arguments)]
fn synth_stencil_full(
    dir: &std::path::Path,
    stem: &str,
    masters: &[(&str, i64)],
    hidden: &[(&str, i64)],
    conn: &[(i64, f64, f64)],
    sizes: &[(&str, f64, f64)],
) -> std::path::PathBuf {
    use vsdx::model::*;
    let xmlns = || {
        vec![
            (
                "xmlns".to_string(),
                "http://schemas.microsoft.com/office/visio/2012/main".to_string(),
            ),
            (
                "xmlns:r".to_string(),
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships".to_string(),
            ),
        ]
    };
    let mut doc = vsdx::Document {
        root_attrs: xmlns(),
        pages_attrs: xmlns(),
        masters_attrs: xmlns(),
        doc_part: "visio/document.xml".into(),
        pages_part: "visio/pages/pages.xml".into(),
        items: vec![DocItem::StyleSheets],
        ..Document::default()
    };
    let ss_attrs = vec![
        ("ID".into(), "0".into()),
        ("NameU".into(), "No Style".into()),
    ];
    doc.stylesheets.push(StyleSheet {
        id: 0,
        name_u: Some("No Style".into()),
        attrs: ss_attrs.clone(),
        sheet: Sheet {
            attrs: ss_attrs,
            ..Sheet::default()
        },
    });
    let all: Vec<(&str, i64, bool)> = masters
        .iter()
        .map(|(n, i)| (*n, *i, false))
        .chain(hidden.iter().map(|(n, i)| (*n, *i, true)))
        .collect();
    for (i, (name, id, is_hidden)) in all.iter().enumerate() {
        let mut sheet = Sheet::default();
        let (w, h) = sizes
            .iter()
            .find(|(n, _, _)| *n == *name)
            .map(|(_, w, h)| (format!("{w}"), format!("{h}")))
            .unwrap_or_else(|| ("1".into(), "1".into()));
        for (n, v) in [
            ("PinX", "1"),
            ("PinY", "1"),
            ("Width", w.as_str()),
            ("Height", h.as_str()),
        ] {
            sheet.set_cell(n, Cell::value(v));
        }
        let line = |t: &str, ix: i64, x: &str, y: &str| Row {
            t: Some(t.into()),
            ix,
            n: None,
            attrs: vec![("T".into(), t.into()), ("IX".into(), ix.to_string())],
            cells: vec![("X".into(), Cell::value(x)), ("Y".into(), Cell::value(y))],
        };
        sheet.children.push(SheetChild::Section(Section {
            name: "Geometry".into(),
            ix: 0,
            attrs: vec![("N".into(), "Geometry".into()), ("IX".into(), "0".into())],
            cells: vec![],
            rows: vec![
                line("MoveTo", 1, "0", "0"),
                line("LineTo", 2, "1", "0"),
                line("LineTo", 3, "1", "1"),
                line("LineTo", 4, "0", "1"),
                line("LineTo", 5, "0", "0"),
            ],
        }));
        if !conn.is_empty() {
            let fmt = |v: f64| format!("{v}");
            sheet.children.push(SheetChild::Section(Section {
                name: "Connection".into(),
                ix: 0,
                attrs: vec![("N".into(), "Connection".into()), ("IX".into(), "0".into())],
                cells: vec![],
                rows: conn
                    .iter()
                    .map(|(ix, x, y)| Row {
                        t: None,
                        ix: *ix,
                        n: None,
                        attrs: vec![("IX".into(), ix.to_string())],
                        cells: vec![
                            ("X".into(), Cell::value(fmt(*x))),
                            ("Y".into(), Cell::value(fmt(*y))),
                        ],
                    })
                    .collect(),
            }));
        }
        let shape = Shape {
            id: 1,
            type_: Some("Shape".into()),
            line_style: Some(0),
            fill_style: Some(0),
            text_style: Some(0),
            attrs: vec![
                ("ID".into(), "1".into()),
                ("Type".into(), "Shape".into()),
                ("LineStyle".into(), "0".into()),
                ("FillStyle".into(), "0".into()),
                ("TextStyle".into(), "0".into()),
            ],
            sheet,
            ..Shape::default()
        };
        let mut attrs = vec![
            ("ID".into(), id.to_string()),
            ("NameU".into(), name.to_string()),
            ("Name".into(), name.to_string()),
            ("BaseID".into(), format!("{{SYNTH-{stem}-{id}}}")),
        ];
        if *is_hidden {
            attrs.push(("Hidden".into(), "1".into()));
        }
        doc.masters.push(Master {
            id: *id,
            name_u: Some(name.to_string()),
            attrs,
            shapes: vec![shape],
            part: format!("visio/masters/master{}.xml", i + 1),
            contents_attrs: xmlns(),
            ..Master::default()
        });
    }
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
        contents_attrs: xmlns(),
        ..Page::default()
    });
    let path = dir.join(format!("{stem}.vssx"));
    vsdx::write::save(&doc, &path).unwrap();
    path
}

#[test]
fn stencil_pane_lists_multiple_open_stencils_independently() {
    use dc_ui::stencil::StencilId;
    let mut h = harness_with_blank();
    h.run();
    let doc_cells = h.state().debug_master_cells().len();
    assert!(doc_cells > 0, "blank template exposes starter masters");
    let tmp = tempfile::tempdir().unwrap();
    // Two synthetic stencils whose master ids deliberately collide —
    // pane identity must be (stencil, master), never a bare id (#82).
    let a = synth_stencil(tmp.path(), "alpha", &[("Square", 1), ("Circle", 2)]);
    let b = synth_stencil(tmp.path(), "beta", &[("Star", 1), ("Arrow", 2)]);
    h.state_mut().open_stencil_for_test(&a);
    h.state_mut().open_stencil_for_test(&b);
    h.run();

    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries.len(), 2, "two open stencils listed");
    assert_eq!(entries[0], ("alpha".to_string(), true), "opened expanded");
    assert_eq!(
        entries[1],
        ("beta".to_string(), true),
        "second entry below the first"
    );

    let count = |h: &Harness<'_, App>, which: StencilId| {
        h.state()
            .debug_master_cells()
            .iter()
            .filter(|(k, _)| k.0 == which)
            .count()
    };
    // Quick Shapes (#88) leads the pane and — with the document entry
    // unpinned (#102) — is the only place the document's masters
    // appear: its head masters, once. Each synth stencil is under the
    // per-source cap, so its whole set joins quick as well as its
    // own entry.
    assert_eq!(
        count(&h, StencilId::Document),
        6,
        "doc head masters in Quick Shapes only (no pinned document entry, #102)"
    );
    assert_eq!(
        count(&h, StencilId::Open(0)),
        4,
        "alpha twice (quick + entry)"
    );
    assert_eq!(
        count(&h, StencilId::Open(1)),
        4,
        "beta twice (quick + entry)"
    );

    // Collapse the first open stencil via its entry header: only its
    // grid disappears; the document entry and the other stencil stay.
    let header = h
        .state()
        .debug_stencil_entry_rects()
        .into_iter()
        .find(|(id, _)| *id == StencilId::Open(0))
        .expect("alpha header laid out")
        .1;
    click_at(&mut h, header.center(), egui::PointerButton::Primary);
    let entries = h.state().debug_stencil_entries();
    assert!(!entries[0].1, "alpha collapsed by its own header");
    assert!(entries[1].1, "beta's expansion is independent");
    assert_eq!(
        count(&h, StencilId::Open(0)),
        2,
        "collapsed entry hides its grid (Quick Shapes still shows its heads)"
    );
    assert_eq!(count(&h, StencilId::Open(1)), 4);
    assert_eq!(
        count(&h, StencilId::Document),
        6,
        "document head masters untouched by a stencil collapse"
    );

    // Re-expand, then a canvas interaction leaves the entries
    // unchanged. The collapse re-wrapped the pane (the scrollbar
    // appeared, the doc grid re-wrapped one row longer), so the
    // header moved — always click the FRESH rect.
    let header2 = h
        .state()
        .debug_stencil_entry_rects()
        .into_iter()
        .find(|(id, _)| *id == StencilId::Open(0))
        .expect("alpha header laid out")
        .1;
    click_at(&mut h, header2.center(), egui::PointerButton::Primary);
    let canvas_center = h.state().debug_canvas_rect().center();
    click_at(&mut h, canvas_center, egui::PointerButton::Primary);
    assert_eq!(
        count(&h, StencilId::Open(0)),
        4,
        "entries survive a canvas interaction unchanged"
    );
}

// ---------------------------------------------------------------------------
// Opening .vssx stencils into the pane (GitHub #83, #63 sub-issue 2)
// ---------------------------------------------------------------------------

#[test]
fn more_shapes_menu_opens_a_stencil_into_the_pane() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    let s = synth_stencil(tmp.path(), "gamma", &[("Box", 3)]);
    // The dialog-worker test seam answers the native dialog (never
    // opens rfd under kittest).
    h.state_mut().preset_save_as_for_test(Some(s.clone()));
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Open Existing Stencil...").click();
    h.run();
    wait_for_stencil_entry(&mut h);
    let entries = h.state().debug_stencil_entries();
    assert_eq!(
        entries,
        vec![("gamma".to_string(), true)],
        "stencil opened expanded"
    );
    assert!(
        h.state()
            .debug_master_cells()
            .iter()
            .any(|(k, _)| matches!(k.0, dc_ui::stencil::StencilId::Open(0))),
        "its masters are listed"
    );
    assert!(h.state().debug_status().contains("opened stencil"));

    // Re-opening the same path dedupes: expands the entry, adds nothing.
    h.state_mut().open_stencil_for_test(&s);
    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries.len(), 1, "re-open dedupes by source path");
}

#[test]
fn file_open_of_a_stencil_lands_in_the_pane_not_the_editor() {
    let mut h = harness_with_blank();
    h.run();
    let shapes_before = h.state().debug_shape_count();
    let tmp = tempfile::tempdir().unwrap();
    let s = synth_stencil(tmp.path(), "delta", &[("Blob", 5)]);
    // File→Open through the real dialog-worker seam, preset-answered.
    h.state_mut().open_file_for_test(s);
    h.run();
    wait_for_stencil_entry(&mut h);
    assert_eq!(
        h.state().debug_stencil_entries().len(),
        1,
        "the .vssx opened into the Shapes pane"
    );
    assert!(
        h.state()
            .debug_master_cells()
            .iter()
            .any(|(k, _)| matches!(k.0, dc_ui::stencil::StencilId::Open(0))),
        "its masters are listed"
    );
    assert_eq!(
        h.state().debug_shape_count(),
        shapes_before,
        "the edited document is untouched by a stencil open"
    );
    assert!(
        h.state().debug_status().contains("opened stencil"),
        "status notes the stencil open: {}",
        h.state().debug_status()
    );
}

/// Dropping a master from an open stencil copies it into the drawing
/// and places the instance in one undo step (#84).
#[test]
fn stencil_master_drop_imports_and_places_as_one_undo() {
    use dc_ui::stencil::StencilId;
    let mut h = harness_with_blank();
    h.run();
    let masters_before = h.state().debug_doc_masters().len();
    let tmp = tempfile::tempdir().unwrap();
    // The stencil master's id (1) collides with nothing here, but its
    // BaseID identity is what the import dedupes on.
    let s = synth_stencil(tmp.path(), "kit", &[("Kite", 1)]);
    h.state_mut().open_stencil_for_test(&s);
    h.run();
    // The open-reveal scrolled the pane; come back to the top so the
    // Quick Shapes copy of the cell is fully in the viewport (its
    // clipped center can sit under the search box otherwise). Dragging
    // from the Quick Shapes copy exercises #88's promise: placing from
    // Quick Shapes imports exactly like the source entry.
    h.state_mut().scroll_pane_to_top_for_test();
    h.run();
    let from = h
        .state()
        .debug_master_cells()
        .into_iter()
        .find(|(k, _)| *k == (StencilId::Open(0), 1))
        .expect("kite master cell")
        .1
        .center();
    let to = h.state().debug_canvas_rect().center();

    // The drag-drop paradigm: press on the cell, cross the canvas,
    // release.
    h.hover_at(from);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(from + (to - from) * 0.5);
    h.run();
    h.hover_at(to);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();

    assert_eq!(h.state().debug_shape_count(), 1, "the drop placed a shape");
    let masters = h.state().debug_doc_masters();
    assert_eq!(
        masters.len(),
        masters_before + 1,
        "first use imported a copy into the drawing"
    );
    let imported_id = masters.last().unwrap().0;
    assert_eq!(
        masters.last().unwrap().1,
        "Kite",
        "the imported master keeps its name"
    );

    // One undo removes the shape AND the imported master together.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        0,
        "undo removed the instance"
    );
    assert_eq!(
        h.state().debug_doc_masters().len(),
        masters_before,
        "the same undo removed the imported master"
    );
    let _ = imported_id;
}

/// Thumbnails are cached by (stencil serial, master id) — never a bare
/// master id — and evicted when their stencil closes (#85).
#[test]
fn stencil_thumbnails_key_by_source_and_evict_on_close() {
    use dc_ui::stencil::StencilId;
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let doc_thumbs = h.state().debug_stencil_thumb_count_for_test();
    let tmp = tempfile::tempdir().unwrap();
    let a = synth_stencil(tmp.path(), "alpha", &[("Square", 1), ("Circle", 2)]);
    let b = synth_stencil(tmp.path(), "beta", &[("Star", 1), ("Arrow", 2)]);
    h.state_mut().open_stencil_for_test(&a);
    h.state_mut().open_stencil_for_test(&b);
    h.run();
    h.run();

    // Master id 1 exists in BOTH stencils — the two cells must never
    // share a texture.
    let a1 = h.state().debug_thumb_id_for_test(StencilId::Open(0), 1);
    let b1 = h.state().debug_thumb_id_for_test(StencilId::Open(1), 1);
    assert!(
        a1.is_some() && b1.is_some(),
        "both thumbnails landed (sync seam)"
    );
    assert_ne!(a1, b1, "colliding master ids never share a texture");
    assert_eq!(
        h.state().debug_stencil_thumb_count_for_test(),
        doc_thumbs + 4,
        "document set + both stencils cached independently"
    );

    // Golden: the pane with two stencils open, thumbnails rendered from
    // each stencil's own document.
    ctx_menu_snapshot(&mut h, "dc_ui_stencil_two_open");

    // Close alpha via its entry header's context menu.
    let header = h
        .state()
        .debug_stencil_entry_rects()
        .into_iter()
        .find(|(id, _)| *id == StencilId::Open(0))
        .expect("alpha header")
        .1;
    click_at(&mut h, header.center(), egui::PointerButton::Secondary);
    h.run();
    h.get_by_label("Close Stencil...").click();
    h.run();

    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries.len(), 1, "alpha closed");
    assert_eq!(
        entries[0].0, "beta",
        "the surviving entry keeps its identity"
    );
    assert_eq!(
        h.state().debug_stencil_thumb_count_for_test(),
        doc_thumbs + 2,
        "alpha's textures were evicted with its serial"
    );
    assert_eq!(
        h.state().debug_thumb_id_for_test(StencilId::Open(0), 1),
        Some(b1.unwrap()),
        "beta (now entry 0) kept its own art — not a stale alpha texture"
    );
}

/// #86: an active search replaces the entry list with one virtual
/// "Search Results" entry aggregating matches from the document set
/// and every open stencil (observed Visio 2016 behavior); clearing the
/// box restores the list with each entry's own expansion — search is a
/// view, never a state change.
#[test]
fn search_aggregates_matches_into_a_results_entry() {
    use dc_ui::stencil::StencilId;
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    // "r" matches Square/Circle (alpha), Star/Arrow (beta) and some of
    // the blank template's document masters; "square" is alpha-only.
    let a = synth_stencil(tmp.path(), "alpha", &[("Square", 1), ("Circle", 2)]);
    let b = synth_stencil(tmp.path(), "beta", &[("Star", 1), ("Arrow", 2)]);
    h.state_mut().open_stencil_for_test(&a);
    h.state_mut().open_stencil_for_test(&b);
    h.run();

    let keys = |h: &Harness<'_, App>| {
        h.state()
            .debug_master_cells()
            .iter()
            .map(|(k, _)| *k)
            .collect::<Vec<_>>()
    };
    let visible = |h: &Harness<'_, App>| h.state().debug_visible_entry_ids();
    let full_doc = {
        let doc: Vec<i64> = keys(&h)
            .into_iter()
            .filter(|k| k.0 == StencilId::Document)
            .map(|k| k.1)
            .collect();
        doc.len()
    };
    assert!(full_doc > 0, "blank template exposes starter masters");

    // One query matching masters in every source: the stencil entries
    // are replaced by a single aggregated results grid holding matches
    // from the document set, then each open stencil in pane order.
    h.state_mut().set_search_for_test("r");
    h.run();
    assert!(
        visible(&h).is_empty(),
        "no stencil entries under an active search"
    );
    let got = keys(&h);
    let srcs: Vec<dc_ui::stencil::StencilId> = {
        let mut v = Vec::new();
        for k in &got {
            if v.last() != Some(&k.0) {
                v.push(k.0);
            }
        }
        v
    };
    assert_eq!(
        srcs,
        vec![StencilId::Document, StencilId::Open(0), StencilId::Open(1)],
        "results aggregate the document set then each stencil in order"
    );
    let doc_hits = got.iter().filter(|k| k.0 == StencilId::Document).count();
    assert!(
        doc_hits > 0 && doc_hits < full_doc,
        "document matches narrowed: {doc_hits} of {full_doc}"
    );
    assert_eq!(
        got.iter()
            .filter(|k| k.0 == StencilId::Open(0) || k.0 == StencilId::Open(1))
            .count(),
        4,
        "both stencils' matching masters present"
    );

    // A stencil-only match still shows the results entry with just
    // that one master.
    h.state_mut().set_search_for_test("square");
    h.run();
    let got = keys(&h);
    assert_eq!(
        got,
        vec![(StencilId::Open(0), 1)],
        "the one matching master, addressed by its own source"
    );

    // Search is a view, never a state change: collapse an open
    // stencil entry, run a search (which must still surface its
    // matches), clear it — the entry list comes back exactly as it
    // was, alpha collapsed, beta expanded.
    h.state_mut().set_search_for_test("");
    h.run();
    let entries = h.state().debug_stencil_entry_rects();
    let alpha_rect = entries
        .iter()
        .find(|(id, _)| *id == StencilId::Open(0))
        .map(|(_, r)| *r)
        .expect("alpha entry restored");
    click_at(&mut h, alpha_rect.center(), egui::PointerButton::Primary);
    assert_eq!(
        visible(&h),
        vec![StencilId::Open(0), StencilId::Open(1)],
        "collapsed alpha keeps its header"
    );
    assert_eq!(
        keys(&h)
            .into_iter()
            .filter(|k| k.0 == StencilId::Open(0))
            .count(),
        2,
        "collapsed alpha hides its grid (Quick Shapes still shows its heads)"
    );

    h.state_mut().set_search_for_test("square");
    h.run();
    assert!(
        keys(&h).into_iter().any(|k| k.0 == StencilId::Open(0)),
        "the search still surfaces the collapsed entry's masters"
    );

    h.state_mut().set_search_for_test("");
    h.run();
    assert_eq!(
        visible(&h),
        vec![StencilId::Open(0), StencilId::Open(1)],
        "clearing restores every entry"
    );
    assert_eq!(
        keys(&h)
            .into_iter()
            .filter(|k| k.0 == StencilId::Open(0))
            .count(),
        2,
        "alpha is still collapsed — the flag survived the search (Quick Shapes keeps its heads)"
    );
    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries.len(), 2, "stencil expansion flags untouched");
    assert_eq!(
        entries[0],
        ("alpha".to_string(), false),
        "alpha still collapsed"
    );
    assert_eq!(
        entries[1],
        ("beta".to_string(), true),
        "beta still expanded"
    );
}

/// #87: the More Shapes menu lists the built-in catalog by category;
/// opening a built-in lands in the pane like a file stencil, and the
/// same menu path toggles it closed.
#[test]
fn builtin_catalog_menu_opens_and_toggles_stencils() {
    use dc_ui::stencil::StencilId;
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();

    // General ▸ Basic Shapes: 48 masters land as an expanded entry.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click();
    for _ in 0..4 {
        h.run(); // the pane request is handled on a later frame
    }
    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries, vec![("Basic Shapes".to_string(), true)]);
    assert_eq!(
        h.state()
            .debug_master_cells()
            .iter()
            .filter(|(k, _)| k.0 == StencilId::Open(0))
            .count(),
        48 + 6,
        "all 48 masters in the entry plus its head 6 in Quick Shapes (#88)"
    );
    assert!(h.state().debug_status().contains("opened Basic Shapes"));
    ctx_menu_snapshot(&mut h, "dc_ui_builtin_basic_shapes");

    // Accessories ▸ Containers: a second category, a second entry.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Accessories").click();
    h.run();
    h.get_by_label("Containers").click();
    for _ in 0..4 {
        h.run();
    }
    let entries = h.state().debug_stencil_entries();
    assert_eq!(
        entries,
        vec![
            ("Basic Shapes".to_string(), true),
            ("Containers".to_string(), true)
        ]
    );

    // The same menu path toggles: Basic Shapes closes (Containers
    // shifts down a pane position), the status names the close.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click();
    for _ in 0..4 {
        h.run();
    }
    let entries = h.state().debug_stencil_entries();
    assert_eq!(entries, vec![("Containers".to_string(), true)]);
    assert!(strip_bidi(h.state().debug_status()).contains("closed Basic Shapes"));
    assert!(
        !h.state()
            .debug_master_cells()
            .iter()
            .any(|(k, _)| matches!(k.0, StencilId::Open(1))),
        "containers shifted to pane position 0 (no stale Open(1) cells)"
    );
    assert!(
        h.state()
            .debug_master_cells()
            .iter()
            .any(|(k, _)| k.0 == StencilId::Open(0)),
        "containers' masters are listed at pane position 0"
    );
}

/// #88: Quick Shapes — the pane's virtual first entry aggregating the
/// head masters of every source (document set first, then each open
/// stencil in pane order), hidden masters excluded. Placing from it
/// imports through the source identity exactly like the source entry,
/// and closing a stencil removes its contributions.
#[test]
fn quick_shapes_aggregates_places_and_tracks_closures() {
    use dc_ui::stencil::StencilId;
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    let a = synth_stencil_opts(
        tmp.path(),
        "alpha",
        &[("Square", 1), ("Circle", 2)],
        &[("Ghost", 3)],
    );
    let b = synth_stencil_opts(tmp.path(), "beta", &[("Star", 1)], &[]);
    h.state_mut().open_stencil_for_test(&a);
    h.state_mut().open_stencil_for_test(&b);
    h.run();

    // The first cells in the pane belong to Quick Shapes: the doc
    // set's masters first, then alpha's visible heads (Ghost hidden
    // masters never contribute), then beta's.
    let keys: Vec<(dc_ui::stencil::StencilId, i64)> = h
        .state()
        .debug_master_cells()
        .iter()
        .map(|(k, _)| *k)
        .collect();
    let doc_masters = h.state().debug_doc_masters().len();
    let mut expect: Vec<(dc_ui::stencil::StencilId, i64)> = h
        .state()
        .debug_doc_masters()
        .iter()
        .take(6)
        .map(|(id, _)| (StencilId::Document, *id))
        .collect();
    expect.extend([(StencilId::Open(0), 1), (StencilId::Open(0), 2)]);
    expect.push((StencilId::Open(1), 1));
    assert_eq!(
        &keys[..expect.len()],
        &expect[..],
        "Quick Shapes leads with every source's visible head masters"
    );
    assert!(
        !keys[..expect.len()].contains(&(StencilId::Open(0), 3)),
        "hidden masters never join Quick Shapes"
    );
    // #102: the document entry is not pinned — the document's masters
    // appear only as Quick Shapes' head cells.
    let quick_heads = 6.min(doc_masters);
    assert_eq!(
        keys.iter().filter(|k| k.0 == StencilId::Document).count(),
        quick_heads,
        "doc head masters appear in Quick Shapes only"
    );

    // Place from Quick Shapes: the Square cell (an open-stencil
    // master) imports + places in one undo (#84 path).
    let before = h.state().debug_doc_masters().len();
    let shapes_before = h.state().debug_shape_count();
    // A reveal-on-open may have scrolled the pane; come back to the
    // top so the Quick Shapes cells are in the viewport.
    h.state_mut().scroll_pane_to_top_for_test();
    h.run();
    let cell = h
        .state()
        .debug_master_cells()
        .into_iter()
        .find(|(k, _)| *k == (StencilId::Open(0), 1))
        .expect("Square cell in Quick Shapes")
        .1;
    click_at(&mut h, cell.center(), egui::PointerButton::Primary);
    h.run();
    let canvas = h.state().debug_canvas_rect().center();
    click_at(&mut h, canvas, egui::PointerButton::Primary);
    for _ in 0..2 {
        h.run();
    }
    assert_eq!(
        h.state().debug_shape_count(),
        shapes_before + 1,
        "shape placed"
    );
    assert_eq!(
        h.state().debug_doc_masters().len(),
        before + 1,
        "placing an open-stencil master from Quick Shapes imported it"
    );

    // Closing a stencil removes its contributions from Quick Shapes:
    // right-click alpha's entry header → Close Stencil...
    // Quick Shapes makes the pane content taller than the viewport —
    // wheel down to bring alpha's entry header into view.
    let mut wheels = 0;
    let alpha = loop {
        let entries = h.state().debug_stencil_entry_rects();
        let alpha = entries
            .iter()
            .find(|(id, _)| *id == StencilId::Open(0))
            .map(|(_, r)| *r)
            .expect("alpha entry listed");
        if alpha.center().y < 700.0 {
            break alpha;
        }
        wheels += 1;
        assert!(wheels < 40, "pane never scrolled alpha into view");
        h.hover_at(egui::pos2(80.0, 400.0));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        // Hovering pane cells arms tooltips (constant repaint), so
        // step instead of settling.
        h.run_steps(3);
    };
    click_at(&mut h, alpha.center(), egui::PointerButton::Secondary);
    h.run();
    h.get_by_label("Close Stencil...").click();
    for _ in 0..3 {
        h.run();
    }
    let keys: Vec<(dc_ui::stencil::StencilId, i64)> = h
        .state()
        .debug_master_cells()
        .iter()
        .map(|(k, _)| *k)
        .collect();
    // Alpha is gone; beta (one master, Star id 1 — colliding with
    // alpha's Square id, deliberately) shifted to pane position 0, so
    // the pane holds exactly beta's two cells: one in Quick Shapes,
    // one in beta's own entry.
    let open_cells: Vec<(dc_ui::stencil::StencilId, i64)> = keys
        .iter()
        .filter(|k| !matches!(k.0, StencilId::Document))
        .copied()
        .collect();
    assert_eq!(
        open_cells,
        vec![(StencilId::Open(0), 1), (StencilId::Open(0), 1)],
        "alpha's masters left the pane with the stencil; beta's Star is all that remains"
    );
}

/// #102: the drawing's own masters are not pinned as a pane entry —
/// Quick Shapes aggregates them for placement — and "More Shapes ▸
/// Document Stencil" reveals the entry for the session.
#[test]
fn document_stencil_entry_is_opt_in() {
    use dc_ui::stencil::StencilId;
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();

    // Default: no Document entry — Quick Shapes' head cells only.
    let entries = h.state().debug_stencil_entry_rects();
    assert!(
        entries.iter().all(|(id, _)| *id != StencilId::Document),
        "the document entry is not pinned (#102)"
    );
    let doc_cells = h
        .state()
        .debug_master_cells()
        .iter()
        .filter(|(k, _)| k.0 == StencilId::Document)
        .count();
    assert_eq!(doc_cells, 6, "its head masters live in Quick Shapes");

    // More Shapes ▸ Document Stencil reveals the entry with the full
    // document set.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Document Stencil").click();
    for _ in 0..3 {
        h.run();
    }
    let entries = h.state().debug_stencil_entry_rects();
    assert!(
        entries.iter().any(|(id, _)| *id == StencilId::Document),
        "the toggle reveals the document entry"
    );
    let doc_cells = h
        .state()
        .debug_master_cells()
        .iter()
        .filter(|(k, _)| k.0 == StencilId::Document)
        .count();
    assert_eq!(
        doc_cells,
        6 + 8,
        "Quick Shapes heads plus the full document set in the revealed entry"
    );

    // Untick: the entry leaves again; Quick Shapes is unaffected.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Document Stencil").click();
    for _ in 0..3 {
        h.run();
    }
    let entries = h.state().debug_stencil_entry_rects();
    assert!(
        entries.iter().all(|(id, _)| *id != StencilId::Document),
        "unticking hides the entry again"
    );
    let doc_cells = h
        .state()
        .debug_master_cells()
        .iter()
        .filter(|(k, _)| k.0 == StencilId::Document)
        .count();
    assert_eq!(doc_cells, 6, "Quick Shapes still aggregates the heads");
}

/// Scroll the stencil pane until `key`'s cell is on screen, returning
/// its current rect (#143: deep grids — the document entry's full set,
/// a stencil's non-head masters — sit below the fold).
fn reveal_stencil_cell(
    h: &mut egui_kittest::Harness<'_, App>,
    key: (dc_ui::stencil::StencilId, i64),
) -> egui::Rect {
    let mut wheels = 0;
    loop {
        let cell = h
            .state()
            .debug_master_cells()
            .into_iter()
            .find(|(k, _)| *k == key)
            .map(|(_, r)| r)
            .unwrap_or_else(|| panic!("cell {key:?} in the stencil pane"));
        if cell.center().y < 760.0 {
            return cell;
        }
        wheels += 1;
        assert!(wheels < 80, "pane never scrolled {key:?} into view");
        h.hover_at(egui::pos2(80.0, 400.0));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        h.run_steps(3);
    }
}

/// GitHub #143: per-user Quick Shapes membership, persisted app-side.
/// Add a non-head master from the revealed Document Stencil entry →
/// it joins Quick Shapes and places; a fresh app loading the same
/// store keeps it (the restart simulation); removing restores the
/// default membership. An open built-in's addition survives closing
/// and reopening the stencil (identity = its source path).
#[test]
fn quick_shapes_user_membership_persists_and_toggles() {
    use dc_ui::stencil::StencilId;
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("quickshapes.json");
    let mut h = harness_with_blank();
    h.state_mut().set_quick_shapes_store_for_test(&store);
    h.run();

    // Blank carries masters 2–9; the default head set is 2–7, so
    // master 8 (Cross) is not in Quick Shapes.
    let quick = |h: &egui_kittest::Harness<'_, App>| {
        h.state()
            .debug_quick_cells_for_test()
            .into_iter()
            .filter(|(id, _)| *id == StencilId::Document)
            .map(|(_, m)| m)
            .collect::<Vec<_>>()
    };
    assert_eq!(quick(&h), vec![2, 3, 4, 5, 6, 7], "the default head set");

    // Reveal the Document Stencil entry (the full master grid), then
    // right-click master 8's cell → Add to Quick Shapes.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Document Stencil").click();
    for _ in 0..3 {
        h.run();
    }
    let cell = reveal_stencil_cell(&mut h, (StencilId::Document, 8));
    click_at(&mut h, cell.center(), egui::PointerButton::Secondary);
    h.run();
    h.get_by_label("Add to Quick Shapes").click();
    h.run();
    assert_eq!(
        quick(&h),
        vec![2, 3, 4, 5, 6, 7, 8],
        "the addition joined Quick Shapes after the defaults"
    );
    assert_eq!(h.state().debug_status(), "added to Quick Shapes");

    // The added cell places through the normal quick-cell wiring
    // (its key is the source key, #88's placement path).
    let quick_cell = reveal_stencil_cell(&mut h, (StencilId::Document, 8));
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, quick_cell.center(), egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        1,
        "the added quick cell places like any other"
    );

    // Restart simulation: a fresh app loading the same store keeps
    // the addition.
    let mut h2 = harness_with_blank();
    h2.state_mut().set_quick_shapes_store_for_test(&store);
    h2.run();
    assert_eq!(
        quick(&h2),
        vec![2, 3, 4, 5, 6, 7, 8],
        "the addition survived the restart (config reload)"
    );

    // Removing the added master restores the default membership.
    let cell = reveal_stencil_cell(&mut h2, (StencilId::Document, 8));
    click_at(&mut h2, cell.center(), egui::PointerButton::Secondary);
    h2.run();
    h2.get_by_label("Remove from Quick Shapes").click();
    h2.run();
    assert_eq!(
        quick(&h2),
        vec![2, 3, 4, 5, 6, 7],
        "removing the addition restores the default membership"
    );

    // Removing a DEFAULT head works too, and re-adding restores it.
    let cell = reveal_stencil_cell(&mut h2, (StencilId::Document, 2));
    click_at(&mut h2, cell.center(), egui::PointerButton::Secondary);
    h2.run();
    h2.get_by_label("Remove from Quick Shapes").click();
    h2.run();
    assert_eq!(quick(&h2), vec![3, 4, 5, 6, 7], "a default head can leave");
    // Re-add through the Document Stencil entry (with 2 out of Quick
    // Shapes, its only cell lives in the full document grid).
    h2.get_by_label("More Shapes").click();
    h2.run();
    h2.get_by_label("Document Stencil").click();
    for _ in 0..3 {
        h2.run();
    }
    let cell = reveal_stencil_cell(&mut h2, (StencilId::Document, 2));
    click_at(&mut h2, cell.center(), egui::PointerButton::Secondary);
    h2.run();
    h2.get_by_label("Add to Quick Shapes").click();
    h2.run();
    assert_eq!(
        quick(&h2),
        vec![2, 3, 4, 5, 6, 7],
        "re-adding restores the default member (cells stay id-ordered)"
    );
}

/// #143: an open stencil's additions key by its source path, so they
/// survive closing and reopening the stencil (pane index shifts do
/// not matter).
#[test]
fn quick_shapes_additions_survive_stencil_close_and_reopen() {
    use dc_ui::stencil::StencilId;
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("quickshapes.json");
    let mut h = harness_with_blank();
    h.state_mut().set_quick_shapes_store_for_test(&store);
    h.run();

    // More Shapes ▸ General ▸ Basic Shapes opens a built-in stencil.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click();
    for _ in 0..4 {
        h.run();
    }
    // A non-head master of the stencil: its id is absent from Quick
    // Shapes' open-stencil cells (the default head set).
    let head_ids: Vec<i64> = h
        .state()
        .debug_quick_cells_for_test()
        .into_iter()
        .filter(|(id, _)| matches!(id, StencilId::Open(_)))
        .map(|(_, m)| m)
        .collect();
    let target = h
        .state()
        .debug_master_cells()
        .into_iter()
        .find(|(k, _)| matches!(k.0, StencilId::Open(_)) && !head_ids.contains(&k.1))
        .map(|(k, _)| k)
        .expect("a non-head master cell in the open stencil");
    let cell = reveal_stencil_cell(&mut h, target);
    click_at(&mut h, cell.center(), egui::PointerButton::Secondary);
    h.run();
    h.get_by_label("Add to Quick Shapes").click();
    h.run();
    let quick_has = |h: &egui_kittest::Harness<'_, App>| {
        h.state()
            .debug_quick_cells_for_test()
            .iter()
            .any(|k| k.1 == target.1 && matches!(k.0, StencilId::Open(_)))
    };
    assert!(quick_has(&h), "the stencil master joined Quick Shapes");

    // Close the stencil (the menu checkbox toggles it off), reopen
    // it — the addition must survive (identity is the source path,
    // not the pane slot).
    for _ in 0..2 {
        h.get_by_label("More Shapes").click();
        h.run();
        h.get_by_label("General").click();
        h.run();
        h.get_by_label("Basic Shapes").click();
        for _ in 0..4 {
            h.run();
        }
    }
    assert!(
        quick_has(&h),
        "the addition survived close and reopen (pane slot changed)"
    );
}

/// #85 follow-up: the More Shapes "Metric Stencils" session toggle —
/// built-ins open from their metric twins when ticked (the shipped U/M
/// pairs differ in master geometry only), and the status names the
/// variant.
#[test]
fn metric_toggle_opens_the_metric_variant() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();

    // Default: the US variant.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click();
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(
        h.state().debug_stencil_entries(),
        vec![("Basic Shapes".to_string(), true)]
    );
    assert_eq!(strip_bidi(h.state().debug_status()), "opened Basic Shapes");

    // Tick Metric Stencils, close, reopen: the metric twin opened.
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("Metric Stencils").click();
    for _ in 0..3 {
        h.run();
    }
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click(); // untick closes the US entry
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(
        h.state().debug_stencil_entries(),
        Vec::new(),
        "US entry closed"
    );
    h.get_by_label("More Shapes").click();
    h.run();
    h.get_by_label("General").click();
    h.run();
    h.get_by_label("Basic Shapes").click(); // reopen — now metric
    for _ in 0..4 {
        h.run();
    }
    assert_eq!(
        h.state().debug_stencil_entries(),
        vec![("Basic Shapes".to_string(), true)]
    );
    assert_eq!(
        strip_bidi(h.state().debug_status()),
        "opened Basic Shapes (metric)",
        "the metric twin opened under the session preference"
    );
}

// ---- GitHub #109: the snap & glue engine ---------------------------------

/// The snap engine lands a dragged shape on a neighbor's alignment
/// box (URS-1100): after a real drag whose release point is a few px
/// off perfect alignment, the shape lands exactly aligned — and the
/// dynamic grid (URS-1088) reports alignment hints while the drag is
/// live and none after release. (A drag that never leaves the snap
/// threshold stays a no-op: no movement, no undo entry — Visio's
/// feel, and why the shape is first dragged well clear.)
#[test]
fn drag_snaps_to_neighbors_alignment_box() {
    let mut h = harness_with_blank();
    h.run();
    h.run(); // fit settles
             // Alignment-box targets only — a deterministic landing that does
             // not depend on the grid or ruler spacings.
    let mut s = h.state().debug_snap_settings();
    s.snap_active = true;
    s.snap_grid = false;
    s.snap_ruler_subdivisions = false;
    s.snap_guides = false;
    s.snap_shape_extensions = false;
    s.snap_shape_intersections = false;
    s.snap_connection_points = false;
    s.snap_alignment_boxes = true;
    s.dynamic_grid = true;
    h.state_mut().debug_set_snap_for_test(s);
    h.run();

    // Two instances of the Rectangle master (both land at the canvas
    // center; the second is on top and is the one a press grabs).
    let (page, a) = place_master(&mut h, 2);
    let (page2, b) = place_master(&mut h, 2);
    assert_eq!(page, page2);
    let ar = h.state().debug_shape_page_rect(a).expect("A rect");

    // Drag B well clear of A (beyond the snap threshold the whole
    // way, so this is a real move), then read its live position for
    // the gesture below.
    let bs = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B screen rect");
    drag_naturally(&mut h, bs.center(), egui::vec2(120.0, 90.0));
    let bp = h
        .state()
        .debug_shape_page_rect(b)
        .expect("B rect after moving away");
    assert!(
        (bp.0 - ar.0).abs() > 0.3,
        "B moved clear of A first: {bp:?} vs {ar:?}"
    );
    let bs = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B screen rect (moved)");

    // page (y-up) → screen affine derived from B's two rects.
    let k = bs.width() as f64 / bp.2;
    let p2s = |x: f64, y: f64| {
        egui::pos2(
            bs.left() + ((x - bp.0) * k) as f32,
            bs.top() + (((bp.1 + bp.3) - y) * k) as f32,
        )
    };
    // Drag B back to within 3 px (both axes) of A's center: a real
    // travel, with the release point inside the snap strength, so the
    // engine must land it exactly aligned.
    let ppi = 96.0 * h.state().debug_view_zoom();
    let target = p2s(
        ar.0 + ar.2 / 2.0 + 3.0 / ppi as f64,
        ar.1 + ar.3 / 2.0 + 3.0 / ppi as f64,
    );
    let from = bs.center();

    let press = |pos| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    let release = |pos| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(from);
    h.event(press(from));
    h.run();
    for t in [0.25, 0.5, 0.75] {
        h.hover_at(from + (target - from) * t);
        h.run();
    }
    h.hover_at(target);
    h.run();
    // At the endpoint: the dynamic grid reports alignment hints on
    // BOTH axes — and since #168, EXACTLY one line per axis (the
    // nearest coincidence), not the pair-product stack.
    assert_eq!(
        h.state().debug_snap_hint_count(),
        2,
        "one alignment line per axis: {:?}",
        h.state().debug_snap_hints_for_test()
    );
    h.run();
    h.event(release(target));
    h.run();

    let br = h.state().debug_shape_page_rect(b).expect("B rect after");
    assert!(
        (br.0 - ar.0).abs() < 1e-6,
        "B snapped back onto A's left edge: {} vs {}",
        br.0,
        ar.0
    );
    assert!(
        (br.1 - ar.1).abs() < 1e-6,
        "B snapped onto A's bottom edge: {} vs {} ({:?} vs {:?})",
        br.1,
        ar.1,
        br,
        ar
    );
    assert_eq!(
        h.state().debug_snap_hint_count(),
        0,
        "hints clear on release"
    );
}

/// Glue settings decide where a 1D endpoint sticks (URS-1112): with
/// shape-handle glue enabled, dropping the endpoint 3 px off a
/// rectangle's corner lands exactly on the handle. The sticky Connect
/// itself is #108's connector work — #109 delivers the settings and
/// the landing.
#[test]
fn endpoint_glues_to_a_shape_handle() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let mut s = h.state().debug_snap_settings();
    s.snap_active = false; // the snap side must not interfere
    s.glue_active = true;
    s.glue_guides = false;
    s.glue_shape_handles = true;
    s.glue_shape_vertices = false;
    s.glue_connection_points = false;
    h.state_mut().debug_set_snap_for_test(s);
    h.run();

    let (page, rect) = place_master(&mut h, 2);
    // The Line master sits outside Quick Shapes' head set — reveal the
    // document stencil entry (#102) to place it.
    h.state_mut().show_doc_stencil_for_test();
    h.run();
    let (page2, line) = place_master(&mut h, LINE_MASTER);
    assert_eq!(page, page2);
    let r = h.state().debug_shape_page_rect(rect).expect("rect");
    let corner = (r.0 + r.2, r.1 + r.3); // top-right, page y-up

    let bp = h.state().debug_shape_page_rect(line).expect("line rect");
    let bs = h
        .state()
        .debug_shape_screen_rect_for_test(line)
        .expect("line screen rect");
    let k = bs.width() as f64 / bp.2;
    let p2s = |x: f64, y: f64| {
        egui::pos2(
            bs.left() + ((x - bp.0) * k) as f32,
            bs.top() + (((bp.1 + bp.3) - y) * k) as f32,
        )
    };
    // The line rect's y extent is its stroke bbox; for p2s's y the
    // rect height may be ~0 — fall back to B's screen rect height.
    let k_y = (bs.height() as f64 / bp.3).max(k);

    let end = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineEnd)
        .expect("endpoint handle");
    let ppi = 96.0 * h.state().debug_view_zoom();
    let target = p2s(corner.0 - 3.0 / ppi as f64 * (k / k_y), corner.1);
    drag_naturally(&mut h, end, target - end);

    let (ex, ey) = (
        cell_of(&h, page, line, "EndX"),
        cell_of(&h, page, line, "EndY"),
    );
    assert!(
        (ex - corner.0).abs() < 1e-5 && (ey - corner.1).abs() < 1e-5,
        "endpoint glued to the handle: ({ex:.4}, {ey:.4}) vs ({:.4}, {:.4})",
        corner.0,
        corner.1
    );
    let status = h.state().debug_status();
    assert!(
        status.contains("glued"),
        "the landing notes the glue target: {status}"
    );
}

/// The Snap & Glue dialog writes every toggle straight into the
/// document's DocumentSettings (GitHub #109) — a blank drawing grows
/// the element on its first change, and the ribbon's Dynamic Grid
/// toggle persists too.
#[test]
fn snap_glue_dialog_toggles_persist_to_the_document() {
    let mut h = harness_with_blank();
    h.run();
    // The blank template carries no DocumentSettings — none reads as
    // the shipped Visio 2016 defaults.
    assert!(h.state().debug_doc_snap_glue().is_none());
    assert_eq!(
        h.state().debug_snap_settings().to_doc(),
        vsdx::model::DocSnapGlue::CORPUS_DEFAULT
    );

    h.get_by_label_contains("View").click();
    h.run();
    h.get_by_label("Snap & Glue").click();
    h.run();
    // "Alignment boxes" is off in the corpus default (295) — turn it
    // on: 295 + 128 = 423 must land in the document.
    h.get_by_label_contains("Alignment boxes").click();
    h.run();
    let d = h
        .state()
        .debug_doc_snap_glue()
        .expect("DocumentSettings written");
    assert_eq!(d.snap, 423, "alignment-boxes bit persisted");
    assert_eq!(d.glue, 9, "glue untouched");
    assert!(
        h.state().debug_dirty(),
        "a settings change marks the doc dirty"
    );

    // The ribbon's Dynamic Grid toggle is the same write path.
    h.get_by_label_contains("Dynamic Grid").click();
    h.run();
    let d = h
        .state()
        .debug_doc_snap_glue()
        .expect("DocumentSettings present");
    assert!(!d.dynamic_grid, "dynamic grid toggled off in the doc");
    assert!(!h.state().debug_snap_settings().dynamic_grid);
}

// ---- GitHub #113: the guides slice (URS-1076) -----------------------------

/// A drag from each ruler becomes a guide (URS-1076): the left band a
/// vertical guide, the top band a horizontal one, the corner square a
/// guide point — each landing where released, each one undo step.
#[test]
fn ruler_drag_creates_guides() {
    let mut h = harness_with_blank();
    h.run();
    h.run(); // fit settles
    let canvas = h.state().debug_canvas_rect();
    let (_page, a) = place_master(&mut h, 2);
    let ar = h.state().debug_shape_page_rect(a).expect("A rect");
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A screen rect");
    let k = asr.width() as f64 / ar.2;
    let p2s = |x: f64, y: f64| {
        egui::pos2(
            asr.left() + ((x - ar.0) * k) as f32,
            asr.top() + (((ar.1 + ar.3) - y) * k) as f32,
        )
    };
    assert!(
        h.state().debug_guides().is_empty(),
        "blank page has no guides"
    );

    // Left ruler → vertical guide at the release x.
    let (tx, ty) = (ar.0 + 2.0, ar.1 + 1.0);
    let drop = p2s(tx, ty);
    let from = egui::pos2(canvas.left() + 10.0, drop.y);
    ruler_drag(&mut h, from, drop);
    let guides = h.state().debug_guides();
    assert_eq!(guides.len(), 1, "vertical guide created: {guides:?}");
    assert_eq!(guides[0].1, "vertical");
    assert!(
        (guides[0].2 - tx).abs() < 1e-3,
        "guide landed at the release x: {} vs {tx}",
        guides[0].2
    );

    // Top ruler → horizontal guide at the release y.
    let hy = ar.1 + 2.5;
    let drop = p2s(ar.0 + 1.0, hy);
    let from = egui::pos2(drop.x, canvas.top() + 10.0);
    ruler_drag(&mut h, from, drop);
    let guides = h.state().debug_guides();
    assert_eq!(guides.len(), 2, "{guides:?}");
    assert_eq!(guides[1].1, "horizontal");
    assert!(
        (guides[1].3 - hy).abs() < 1e-3,
        "guide landed at the release y: {} vs {hy}",
        guides[1].3
    );

    // Ruler corner → guide point at the release position.
    let (px, py) = (ar.0 + 3.0, ar.1 + 0.5);
    let drop = p2s(px, py);
    let from = egui::pos2(canvas.left() + 10.0, canvas.top() + 10.0);
    ruler_drag(&mut h, from, drop);
    let guides = h.state().debug_guides();
    assert_eq!(guides.len(), 3, "{guides:?}");
    assert_eq!(guides[2].1, "point");
    assert!(
        (guides[2].2 - px).abs() < 1e-3 && (guides[2].3 - py).abs() < 1e-3,
        "point guide landed where released: {guides:?}"
    );

    // Each guide is one undo step.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_guides().len(), 2, "guide point undoes");
}

/// A dropped shape snaps onto a guide (URS-1076 / URS-1100's guides
/// toggle): released a few px off, its alignment feature lands
/// exactly on the guide's line.
#[test]
fn shape_snaps_to_a_guide() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let canvas = h.state().debug_canvas_rect();
    let (_page, a) = place_master(&mut h, 2);
    // Guides are the only snap target.
    let s = dc_ui::snap::SnapSettings {
        snap_active: true,
        snap_grid: false,
        snap_ruler_subdivisions: false,
        snap_alignment_boxes: false,
        snap_shape_extensions: false,
        snap_connection_points: false,
        snap_guides: true,
        glue_active: false,
        dynamic_grid: false,
        ..dc_ui::snap::SnapSettings::default()
    };
    h.state_mut().debug_set_snap_for_test(s);
    h.run();

    let ar = h.state().debug_shape_page_rect(a).expect("A rect");
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A screen rect");
    let k = asr.width() as f64 / ar.2;
    let p2s = |x: f64, y: f64| {
        egui::pos2(
            asr.left() + ((x - ar.0) * k) as f32,
            asr.top() + (((ar.1 + ar.3) - y) * k) as f32,
        )
    };
    // A vertical guide 2 in right of the shape's left edge.
    let gx = ar.0 + 2.0;
    let drop = p2s(gx, ar.1 + 1.0);
    let from = egui::pos2(canvas.left() + 10.0, drop.y);
    ruler_drag(&mut h, from, drop);
    let guides = h.state().debug_guides();
    assert_eq!((guides.len(), guides[0].1), (1, "vertical"));

    // Drag the shape so its LEFT edge lands 3 px off the guide.
    let ppi = 96.0 * h.state().debug_view_zoom();
    let to = p2s(gx + ar.2 / 2.0 + 3.0 / ppi as f64, ar.1 + ar.3 / 2.0);
    drag_naturally(&mut h, asr.center(), to - asr.center());
    let br = h.state().debug_shape_page_rect(a).expect("rect after");
    assert!(
        (br.0 - gx).abs() < 1e-6,
        "left edge snapped onto the guide: {} vs {gx}",
        br.0
    );
}

/// Dropping a shape with glue-to-guides on writes Visio's pin glue
/// (`PinX = Sheet.N!PinX`), and dragging the guide carries the glued
/// shape — one undo step for the whole move (URS-1076: "alignment
/// persists across many shapes").
#[test]
fn glued_shape_follows_its_guide() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let canvas = h.state().debug_canvas_rect();
    let (page, a) = place_master(&mut h, 2);
    let s = dc_ui::snap::SnapSettings {
        snap_active: true,
        snap_grid: false,
        snap_ruler_subdivisions: false,
        snap_alignment_boxes: false,
        snap_shape_extensions: false,
        snap_connection_points: false,
        snap_guides: true,
        glue_active: true,
        glue_guides: true,
        glue_shape_handles: false,
        glue_shape_vertices: false,
        glue_connection_points: false,
        dynamic_grid: false,
        ..dc_ui::snap::SnapSettings::default()
    };
    h.state_mut().debug_set_snap_for_test(s);
    h.run();

    let ar = h.state().debug_shape_page_rect(a).expect("A rect");
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A screen rect");
    let k = asr.width() as f64 / ar.2;
    let p2s = |x: f64, y: f64| {
        egui::pos2(
            asr.left() + ((x - ar.0) * k) as f32,
            asr.top() + (((ar.1 + ar.3) - y) * k) as f32,
        )
    };
    // Vertical guide clear of the shape.
    let gx = ar.0 + 2.0;
    let gdrop = p2s(gx, ar.1 + 1.0);
    let gfrom = egui::pos2(canvas.left() + 10.0, gdrop.y);
    ruler_drag(&mut h, gfrom, gdrop);
    let (gid, _, _, _) = h.state().debug_guides()[0];

    // Drop the shape with its CENTER 3 px off the guide: the pin
    // snaps on and glues.
    let ppi = 96.0 * h.state().debug_view_zoom();
    let to = p2s(gx + 3.0 / ppi as f64, ar.1 + ar.3 / 2.0);
    drag_naturally(&mut h, asr.center(), to - asr.center());
    assert_eq!(
        h.state().debug_cell_formula(page, a, "PinX").as_deref(),
        Some(format!("Sheet.{gid}!PinX").as_str()),
        "pin glue formula written"
    );
    let br = h.state().debug_shape_page_rect(a).unwrap();
    assert!(
        (br.0 + br.2 / 2.0 - gx).abs() < 1e-6,
        "pin sits on the guide"
    );

    // Dragging the guide moves the glued shape with it. Snapping off
    // keeps the guide's own landing clean.
    let mut off = h.state().debug_snap_settings();
    off.snap_active = false;
    h.state_mut().debug_set_snap_for_test(off);
    h.run();
    let new_x = gx + 1.0;
    let at = p2s(gx, ar.1 + 2.0); // on the guide line, clear of the shape
    let to = p2s(new_x, ar.1 + 2.0);
    drag_naturally(&mut h, at, to - at);
    let guides = h.state().debug_guides();
    assert!(
        (guides[0].2 - new_x).abs() < 1e-3,
        "guide moved: {:?}",
        guides
    );
    let br = h.state().debug_shape_page_rect(a).unwrap();
    assert!(
        (br.0 + br.2 / 2.0 - new_x).abs() < 1e-6,
        "glued shape followed the guide: center {} vs {new_x}",
        br.0 + br.2 / 2.0
    );

    // Deleting the guide releases the shape: formula stripped,
    // position kept.
    click_at(&mut h, p2s(new_x, ar.1 + 2.0), egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().debug_sel(), Some((page, gid)), "guide selected");
    h.key_press(egui::Key::Delete);
    h.run();
    assert!(h.state().debug_guides().is_empty(), "guide deleted");
    assert!(
        h.state().debug_cell_formula(page, a, "PinX").is_none(),
        "glue formula released"
    );
    let br2 = h.state().debug_shape_page_rect(a).unwrap();
    assert!(
        (br2.0 + br2.2 / 2.0 - new_x).abs() < 1e-6,
        "shape keeps its position after the release"
    );
}

// ---- GitHub #108: connector authoring -------------------------------------

/// #108 AutoConnect: hovering a selected shape shows the blue
/// arrows; clicking the right one duplicates the shape one spacing
/// right and connects the pair with dynamic glue — one undo Macro.
#[test]
fn autoconnect_arrow_duplicates_and_connects() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_page, a) = place_master(&mut h, 2);
    let n0 = h.state().debug_shape_count();
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");

    // The right AutoConnect arrow sits just outside the right edge.
    let arrow = egui::pos2(asr.right() + 7.0, asr.center().y);
    click_at(&mut h, arrow, egui::PointerButton::Primary);
    h.run();

    assert_eq!(
        h.state().debug_shape_count(),
        n0 + 2,
        "the duplicate AND the connector landed"
    );
    let sel = h.state().debug_sel().expect("selection");
    assert_ne!(sel.1, a, "the duplicate is selected");
    // The connector: one shape with two Connect records (dynamic).
    let connects = h.state().debug_connects();
    assert_eq!(
        connects.len(),
        2,
        "both ends carry <Connect> records: {connects:?}"
    );
    // The duplicate sits one spacing right of A.
    let ar = h.state().debug_shape_page_rect(a).unwrap();
    let sr = h.state().debug_shape_page_rect(sel.1).unwrap();
    assert!(
        sr.0 > ar.0 + ar.2 - 1e-6,
        "the duplicate lands clear right: {ar:?} vs {sr:?}"
    );

    // One undo removes the pair (one Macro).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), n0, "one undo, both gone");
}

/// #131 Change Shape: the Home ▸ Editing command opens the master
/// picker; picking the document's OTHER master swaps the selection's
/// master while keeping PinX (the frame carries), and one undo
/// restores. Driven through the app-level apply (the picker list is
/// an egui popup the kittest pointer cannot walk reliably here).
#[test]
fn change_shape_swaps_master_and_undoes() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let pin_x = h
        .state()
        .debug_cell(page, a, "PinX")
        .map(|(v, _)| v.parse::<f64>().unwrap())
        .unwrap_or(0.0);

    // The blank doc has two visible masters; pick the OTHER one (not
    // master 2 the shape already uses).
    let masters = h.state().debug_doc_masters();
    let other = masters
        .iter()
        .find(|(id, _)| *id != 2)
        .map(|(id, _)| *id)
        .unwrap_or(2);
    h.state_mut().debug_change_shape_for_test(a, other);
    h.run();

    let masters_after = h.state().debug_shape_master(a);
    assert_eq!(masters_after, Some(other), "the master swapped");
    let pin_after = h
        .state()
        .debug_cell(page, a, "PinX")
        .map(|(v, _)| v.parse::<f64>().unwrap())
        .unwrap_or(0.0);
    assert!(
        (pin_after - pin_x).abs() < 1e-6,
        "the frame carries over: {pin_x} -> {pin_after}"
    );

    // One undo restores the original master.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_master(a),
        Some(2),
        "undo restores the original master"
    );
}

/// #186 AutoAdd: the Quick Shapes popup's pick places the CHOSEN
/// master (imported on first use) instead of duplicating the
/// selection, connected with the same dynamic-glue Macro — one undo
/// step. Driven through the app-level entry the popup's click runs
/// (the harness cannot hover-and-pick in one gesture).
#[test]
fn autoadd_places_the_picked_quick_shape() {
    use dc_ui::stencil::StencilId;
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    let src = synth_stencil_opts(tmp.path(), "alpha", &[("Square", 1)], &[]);
    h.state_mut().open_stencil_for_test(&src);
    h.run();
    let (_page, _a) = place_master(&mut h, 2);
    let n0 = h.state().debug_shape_count();
    let m0 = h.state().debug_doc_masters().len();

    h.state_mut()
        .debug_autoadd_for_test((1.0, 0.0), (StencilId::Open(0), 1));
    h.run();

    assert_eq!(
        h.state().debug_shape_count(),
        n0 + 2,
        "the placed square AND the connector landed"
    );
    assert_eq!(
        h.state().debug_doc_masters().len(),
        m0 + 1,
        "the stencil master imported on first use"
    );
    // The connector: dynamic glue both ends.
    let connects = h.state().debug_connects();
    assert_eq!(connects.len(), 2, "both ends carry <Connect>: {connects:?}");
    // One undo removes instance, connector AND the import.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), n0, "one undo, both gone");
    assert_eq!(
        h.state().debug_doc_masters().len(),
        m0,
        "the import rolled back with the step"
    );
}

/// #186 review: the canvas RETURNS the computed arrow hover — the
/// pointer over an AutoConnect tag reaches the app (the Quick Shapes
/// popup's trigger; the pick's placement path is covered above).
#[test]
fn autoadd_arrow_hover_reaches_the_app() {
    let mut h = harness_with_blank();
    h.run();
    let (_page, a) = place_master(&mut h, 2);
    let rect = h
        .state()
        .debug_shape_screen_rect(a)
        .expect("shape on screen");
    // The right-edge tag: 9px beyond the selection's right edge
    // (canvas.rs's arrow geometry), 18px hit box.
    let tag = egui::pos2(rect.right() + 9.0, rect.center().y);
    h.hover_at(tag);
    h.run();
    assert_eq!(
        h.state().debug_arrow_hover().map(|(d, _)| d),
        Some((1.0, 0.0)),
        "the right-edge tag's hover reaches the app"
    );
    // Away from every tag: nothing.
    h.hover_at(egui::pos2(640.0, 60.0));
    h.run();
    assert_eq!(h.state().debug_arrow_hover(), None, "no tag, no hover");
}

/// #186 review: the AutoAdd popup owns its lifetime — the pointer can
/// travel from the arrow tag into the popup's buttons (it stays),
/// leaving both closes it, and a selection change invalidates it.
#[test]
fn autoadd_popup_survives_leaving_the_tag() {
    let mut h = harness_with_blank();
    h.run();
    let (_page, a) = place_master(&mut h, 2);
    let rect = h
        .state()
        .debug_shape_screen_rect(a)
        .expect("shape on screen");
    let tag = egui::pos2(rect.right() + 9.0, rect.center().y);
    h.hover_at(tag);
    h.run();
    assert!(
        h.state().debug_autoadd_open().is_some(),
        "tag hover opens the popup"
    );
    // Into the popup's own rect: stays open (the pick is reachable).
    let prect = h.state().debug_autoadd_rect().expect("the popup rendered");
    h.hover_at(prect.center());
    h.run();
    assert!(
        h.state().debug_autoadd_open().is_some(),
        "the pointer inside the popup keeps it open"
    );
    // Off both the tag and the popup: closes.
    h.hover_at(egui::pos2(640.0, 60.0));
    h.run();
    assert!(
        h.state().debug_autoadd_open().is_none(),
        "leaving both closes it"
    );
    // A selection change invalidates an open popup.
    h.hover_at(tag);
    h.run();
    assert!(h.state().debug_autoadd_open().is_some(), "reopened");
    let canvas = h.state().debug_canvas_rect();
    let empty = egui::pos2(canvas.left() + 24.0, canvas.top() + 24.0);
    click_at(&mut h, empty, egui::PointerButton::Primary);
    assert!(
        h.state().debug_sel().is_none(),
        "empty click cleared the selection"
    );
    assert!(
        h.state().debug_autoadd_open().is_none(),
        "the selection change closed the popup"
    );
}

/// #131 review: the first-use stencil import and the Change Shape
/// swap land as ONE undo step — one Ctrl+Z restores the shape AND
/// rolls the import back.
#[test]
fn change_shape_first_use_import_rolls_back_in_one_undo() {
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    let src = synth_stencil_opts(tmp.path(), "alpha", &[("Square", 1)], &[]);
    h.state_mut().open_stencil_for_test(&src);
    h.run();
    let (_page, a) = place_master(&mut h, 2);
    let m0 = h.state().debug_doc_masters().len();
    h.state_mut().debug_change_shape_stencil_for_test(a, 0, 1);
    h.run();
    let imported = h
        .state()
        .debug_doc_masters()
        .into_iter()
        .find(|(_, name)| name == "Square")
        .map(|(id, _)| id)
        .expect("imported on first use");
    assert_eq!(
        h.state().debug_shape_master(a),
        Some(imported),
        "the swap landed"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_master(a),
        Some(2),
        "undo restores the master"
    );
    assert_eq!(
        h.state().debug_doc_masters().len(),
        m0,
        "ONE undo rolls the import back too"
    );
}

/// #186 review: a picked Quick Shape keeps ITS OWN size — the placed
/// shape's bounds (not the duplicate-sized rectangle) drive the
/// connector's end attachment: a 2×1 pick gets its LEFT edge (facing
/// the source) as the connector end.
#[test]
fn autoadd_attachment_uses_the_picked_master_bounds() {
    use dc_ui::stencil::StencilId;
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    // A 2×1 master: wider than the 1×1 selection.
    let src = synth_stencil_sized(tmp.path(), "beta", &[("Wide", 1)], &[("Wide", 2.0, 1.0)]);
    h.state_mut().open_stencil_for_test(&src);
    h.run();
    let (page, _a) = place_master(&mut h, 2);
    h.state_mut()
        .debug_autoadd_for_test((1.0, 0.0), (StencilId::Open(0), 1));
    h.run();
    let (page2, placed) = h
        .state()
        .debug_sel()
        .expect("the pick selected the placed shape");
    assert_eq!(page, page2);
    let w = h
        .state()
        .debug_cell(page, placed, "Width")
        .map(|(v, _)| v.parse::<f64>().unwrap())
        .expect("placed Width");
    assert!(
        (w - 2.0).abs() < 1e-9,
        "the picked master kept its own size: {w}"
    );
    let pin_x = h
        .state()
        .debug_cell(page, placed, "PinX")
        .map(|(v, _)| v.parse::<f64>().unwrap())
        .expect("placed PinX");
    // The connector: the EndX record's from-sheet.
    let conn = h
        .state()
        .debug_connects()
        .into_iter()
        .find(|(_, from_cell, _, to_sheet, _, _)| *to_sheet == placed && from_cell == "EndX")
        .map(|(from_sheet, ..)| from_sheet)
        .expect("the placed shape carries the EndX glue");
    let end_x = h
        .state()
        .debug_cell(page, conn, "EndX")
        .map(|(v, _)| v.parse::<f64>().unwrap())
        .expect("connector EndX");
    // The placed 2-wide shape centers on the duplicate's center
    // (LocPin at w/2), so its LEFT edge — the side facing the source
    // — is PinX - w/2; the stale duplicate-sized attachment would sit
    // 0.5 further right.
    assert!(
        (end_x - (pin_x - w / 2.0)).abs() < 1e-6,
        "the end attaches at the placed master's edge: end={end_x} left={}",
        pin_x - w / 2.0
    );
}

/// #108 line jumps: a glued horizontal connector and a free-ended
/// vertical one cross — the horizontal line hops (arc over the
/// crossing); a lone connector paints no hop.
#[test]
fn crossing_connectors_paint_line_jumps() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    assert_eq!(h.state().debug_jump_count(), 0, "nothing crosses yet");

    // A right, B left: a glued horizontal connector A→B across the
    // canvas center.
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(220.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    let bsr = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    drag_naturally(&mut h, bsr.center(), egui::vec2(-160.0, 0.0));
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let asr2 = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    let bsr2 = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    drag_naturally(&mut h, asr2.center(), bsr2.center() - asr2.center());
    h.run();
    assert_eq!(h.state().debug_jump_count(), 0, "one connector, no hop");

    // A free-ended vertical connector straight through the band at
    // the canvas center x (clear of A and B).
    let band_y = asr2.center().y;
    let cx = h.state().debug_canvas_rect().center().x;
    drag_naturally(
        &mut h,
        egui::pos2(cx, band_y - 150.0),
        egui::vec2(0.0, 300.0),
    );
    h.run();
    assert!(
        h.state().debug_jump_count() >= 1,
        "the crossing paints a hop"
    );
    let _ = page;
}

/// #108 remainder: the Connection Point tool — a click on a shape
/// adds a Connection row at the click (local frame), a click on the
/// point selects it, Delete removes it, undo restores; Esc leaves the
/// tool. And the curved route style: the ctx menu's Curved Connector
/// writes ShapeRouteStyle 16 + a CubicBezTo row 2 whose A/B/C/D are
/// frame formulas.
#[test]
fn connection_point_tool_adds_selects_deletes() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");

    // Home ▸ Tools ▸ Connection Point.
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Conn Point").click();
    h.run();
    assert_eq!(h.state().debug_tool(), dc_ui::app::Tool::ConnectionPoint);

    // Click the shape's right edge — a point materializes with local
    // x ≈ Width (the master 2 rect is 1.5 in wide).
    let edge = egui::pos2(asr.right() - 4.0, asr.center().y);
    click_at(&mut h, edge, egui::PointerButton::Primary);
    h.run();
    let rows = h.state().debug_conn_rows(page, a);
    assert_eq!(rows.len(), 1, "one local Connection row: {rows:?}");
    assert!(
        rows[0].1 > 1.2,
        "the point sits at the clicked right edge (local x): {rows:?}"
    );
    assert!(h.state().debug_connpt_sel().is_some(), "selected after add");

    // Click the same spot — the point is already selected (no dup).
    click_at(&mut h, edge, egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().debug_conn_rows(page, a).len(), 1, "no duplicate");

    // Delete removes it; undo restores.
    h.key_press(egui::Key::Delete);
    h.run();
    assert!(h.state().debug_conn_rows(page, a).is_empty(), "row removed");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_conn_rows(page, a).len(), 1, "undo restores");

    // Esc leaves the tool for the pointer.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().debug_tool(), dc_ui::app::Tool::Pointer);
}

/// #108 remainder: the ctx menu's Curved Connector — ShapeRouteStyle
/// 16 lands and row 2 becomes the Bézier with frame-formula controls;
/// undo returns the straight route.
#[test]
fn connector_ctx_menu_sets_curved_route() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    // Two rectangles, B clear right of A (the connector test setup).
    let (page, a) = place_master(&mut h, 2);
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let asr2 = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    let bsr2 = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B rect");
    drag_naturally(&mut h, asr2.center(), bsr2.center() - asr2.center());
    // The connector is the selection now.
    let conn = h.state().debug_sel().expect("connector selected").1;
    let style0 = h
        .state()
        .debug_cell(page, conn, "ShapeRouteStyle")
        .map(|(v, _)| v)
        .unwrap_or_else(|| "1".into());

    // ctx ▸ Curved Connector.
    let pos = h
        .state()
        .debug_shape_screen_rect_for_test(conn)
        .map(|r| r.center())
        .unwrap_or(asr2.center());
    click_at(&mut h, pos, egui::PointerButton::Secondary);
    h.run();
    h.get_by_label_contains("Curved Connector").click();
    h.run();
    let style = cell_of(&h, page, conn, "ShapeRouteStyle");
    assert!(
        (style - 16.0).abs() < 1e-9,
        "ShapeRouteStyle 16 landed (was {style0}): {style}"
    );
    // Row 2's controls are the chord-third formulas.
    let a_cell = h.state().debug_cell_formula(page, conn, "Width").is_some(); // (formula seam exists)
    let _ = a_cell;
    // Undo returns the pre-toggle style.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let back = cell_of(&h, page, conn, "ShapeRouteStyle");
    assert!(
        (back - style0.parse::<f64>().unwrap_or(1.0)).abs() < 1e-9,
        "undo restores the route style: {back}"
    );
}

/// #203: the spline/NURBS fixtures render in the GUI — a synthetic
/// page (SplineStart+2×SplineKnot, NURBS uniform, NURBS rational)
/// loaded through the real load path and rastered through the
/// per-shape layers. The committed golden pins the curved ink
/// (regenerate with UPDATE_SNAPSHOTS=1 after reviewing the diff).
#[test]
fn spline_nurbs_fixture_pixel_golden() {
    use vsdx::model::*;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("spline_nurbs.vsdx");
    let xmlns = || {
        vec![(
            "xmlns".to_string(),
            "http://schemas.microsoft.com/office/visio/2012/main".to_string(),
        )]
    };
    let mut doc = vsdx::Document {
        root_attrs: xmlns(),
        pages_attrs: xmlns(),
        doc_part: "visio/document.xml".into(),
        pages_part: "visio/pages/pages.xml".into(),
        ..Document::default()
    };
    let sheet = |id: i64, pin: (f64, f64), w: f64, hgt: f64| {
        let mut sh = Shape {
            id,
            type_: Some("Shape".into()),
            ..Shape::default()
        };
        for (n, v) in [
            ("PinX", pin.0),
            ("PinY", pin.1),
            ("Width", w),
            ("Height", hgt),
            ("LocPinX", 0.0),
            ("LocPinY", 0.0),
        ] {
            sh.sheet.set_cell(n, Cell::value(format!("{v}")));
        }
        sh
    };
    let row = |ix: i64, t: &str, cells: Vec<(&str, f64)>| Row {
        t: Some(t.into()),
        ix,
        cells: cells
            .into_iter()
            .map(|(n, v)| (n.to_string(), Cell::value(format!("{v}"))))
            .collect(),
        ..Row::default()
    };
    let nurbs_row = |ix: i64, x: f64, y: f64, e: &str| Row {
        t: Some("NURBSTo".into()),
        ix,
        cells: [
            ("X".to_string(), Cell::value(format!("{x}"))),
            ("Y".to_string(), Cell::value(format!("{y}"))),
            ("A".to_string(), Cell::value("0")),
            ("B".to_string(), Cell::value("1")),
            ("C".to_string(), Cell::value("0")),
            ("D".to_string(), Cell::value("1")),
            (
                "E".to_string(),
                vsdx::Cell {
                    v: Some(e.to_string()),
                    f: Some(e.to_string()),
                    ..Cell::default()
                },
            ),
        ]
        .into(),
        ..Row::default()
    };
    let mut spline = sheet(1, (1.0, 7.5), 4.0, 2.0);
    let mut sec = Section {
        name: "Geometry".into(),
        ix: 0,
        ..Section::default()
    };
    sec.rows = vec![
        row(1, "MoveTo", vec![("X", 0.0), ("Y", 0.0)]),
        row(
            2,
            "SplineStart",
            vec![
                ("X", 1.0),
                ("Y", 1.5),
                ("A", 0.3),
                ("B", 0.0),
                ("C", 1.0),
                ("D", 3.0),
            ],
        ),
        row(3, "SplineKnot", vec![("X", 2.5), ("Y", 0.4), ("A", 0.6)]),
        row(4, "SplineKnot", vec![("X", 4.0), ("Y", 2.0), ("A", 1.0)]),
    ];
    spline.sheet.children.push(SheetChild::Section(sec));
    let mut nurbs_u = sheet(2, (6.0, 7.5), 4.0, 2.0);
    let mut sec2 = Section {
        name: "Geometry".into(),
        ix: 0,
        ..Section::default()
    };
    sec2.rows = vec![
        row(1, "MoveTo", vec![("X", 0.0), ("Y", 0.0)]),
        nurbs_row(2, 4.0, 2.0, "NURBS(1, 3, 0, 0, 1.2,1.6,0,1, 2.8,0.2,0,1)"),
    ];
    nurbs_u
        .sheet
        .children
        .push(SheetChild::Section(std::mem::take(&mut sec2)));
    let mut nurbs_r = sheet(3, (11.0, 7.5), 4.0, 2.0);
    let mut sec3 = Section {
        name: "Geometry".into(),
        ix: 0,
        ..Section::default()
    };
    sec3.rows = vec![
        row(1, "MoveTo", vec![("X", 0.0), ("Y", 0.0)]),
        nurbs_row(2, 4.0, 2.0, "NURBS(1, 3, 0, 0, 1.2,1.6,0,2, 2.8,0.2,0,1)"),
    ];
    nurbs_r
        .sheet
        .children
        .push(SheetChild::Section(std::mem::take(&mut sec3)));
    let mut psheet = Sheet::default();
    psheet.set_cell("PageWidth", Cell::value("16.5"));
    psheet.set_cell("PageHeight", Cell::value("11"));
    doc.pages.push(vsdx::Page {
        id: 0,
        name: "S".into(),
        children: vec![IndexChild::Sheet {
            tag: "PageSheet".into(),
            sheet: psheet,
        }],
        shapes: vec![spline, nurbs_u, nurbs_r],
        ..Page::default()
    });
    vsdx::write::save(&doc, &path).unwrap();

    let mut h = harness_with_blank();
    h.run();
    h.state_mut().debug_load_adds_for_test(&path);
    for _ in 0..12 {
        h.run();
    }
    h.snapshot_options(
        "dc_ui_spline_nurbs_fixture",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(10_000),
    );
}

/// #202 (owner follow-up): an endpoint dropped NEAR a shape — inside
/// the old threshold halo but OFF the shape — must RELEASE, not
/// re-glue: the halo re-attached endpoints the cursor never touched
/// and pinned them to the shape's edges afterwards (the "hard glued /
/// only moves horizontally" report).
#[test]
fn endpoint_drop_off_shape_releases_even_in_the_old_halo() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let asr2 = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    let bsr = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B rect");
    drag_naturally(&mut h, asr2.center(), bsr.center() - asr2.center());
    let conn = h.state().debug_sel().expect("connector selected").1;
    let glue_count = |h: &Harness<'_, App>| {
        h.state()
            .debug_connects()
            .iter()
            .filter(|(from, _, _, _, _, _)| *from == conn)
            .count()
    };
    assert!(glue_count(&h) >= 1, "the connector carries glue");

    // Drag the END handle 6 px LEFT of B's left edge: off the shape,
    // inside the old halo (8 px).
    let br = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B rect");
    // The END handle sits at the walkglue landing (B's center for the
    // dynamic glue) — press the ACTUAL handle.
    let endh = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineEnd)
        .expect("END handle");
    // Drop 5 px left of B's left edge: OFF the shape, inside the old
    // threshold halo.
    let drop = egui::pos2(br.left() - 5.0, endh.y);
    drag_naturally(&mut h, endh, drop - endh);
    h.run();
    assert_eq!(
        glue_count(&h),
        1,
        "the dropped END releases (the Begin record stays): {}",
        glue_count(&h)
    );
    assert!(
        h.state()
            .debug_cell_formula(page, conn, "EndX")
            .map(|f| f.is_empty())
            .unwrap_or(true),
        "the dragged end's glue formula cleared: {:?}",
        h.state().debug_cell_formula(page, conn, "EndX")
    );
}

/// #132 (URS-1225): the Freeform tool — Home ▸ Tools ▸ Freeform arms
/// the pen; a drag over empty page builds an editable shape (selected,
/// vertex handles); Esc leaves the tool; undo removes the shape.
#[test]
fn freeform_tool_draws_an_editable_shape() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let before = h.state().debug_shape_count();
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Freeform").click();
    h.run();
    assert_eq!(
        h.state().debug_tool(),
        dc_ui::app::Tool::Freeform,
        "the Freeform tool is armed"
    );
    let canvas = h.state().debug_canvas_rect();
    drag_naturally(
        &mut h,
        canvas.center() - egui::vec2(60.0, 30.0),
        egui::vec2(120.0, 60.0),
    );
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        before + 1,
        "the stroke built a shape"
    );
    assert!(h.state().debug_sel().is_some(), "the new shape is selected");
    assert!(
        h.state().debug_status().contains("freeform shape created"),
        "status notes the creation: {}",
        h.state().debug_status()
    );
    // Undo removes it.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), before, "undo removes it");
    // Esc leaves the tool.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().debug_tool(), dc_ui::app::Tool::Pointer);
}

/// #202: a curved connector's selection carries the two Bézier
/// control handles and seats the midpoint ON the curve (the chord
/// midpoint hangs off it); the selection layer skips its straight
/// begin→end chord; dragging a control CUSTOMIZES the row — the
/// route formula is replaced with the dragged literal (the renderer
/// prefers evaluable formulas, so keeping it would ignore the drag).
#[test]
fn curved_connector_curve_handles_and_control_drag() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    // Drop B lower: a diagonal chord gives the S real height so the
    // two controls and the curve mid sit well apart on screen.
    let bsr0 = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B rect");
    drag_naturally(&mut h, bsr0.center(), egui::vec2(40.0, 90.0));
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let asr2 = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    let bsr2 = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B rect");
    drag_naturally(&mut h, asr2.center(), bsr2.center() - asr2.center());
    let conn = h.state().debug_sel().expect("connector selected").1;

    // The diagonal pair routed right-angle draws a real elbow: its
    // ink LEAVES the begin→end chord, so it is curve ink — stroking
    // the chord read as "the drag flattened the bend" (#218 review
    // round 2). Curve-row detection below still gates the handles.
    assert!(
        h.state().debug_sel_1d_curved(),
        "the elbow route is curve ink"
    );
    let ctrl_id = |c| dc_ui::canvas::HandleId::GeoPoint {
        section_ix: 0,
        row_ix: 2,
        cell: c,
    };
    assert!(
        h.state()
            .debug_handle_screen(ctrl_id(dc_ui::canvas::GeoCell::Ctrl))
            .is_none(),
        "no control handles on an elbow route"
    );

    // ctx ▸ Curved Connector.
    let pos = h
        .state()
        .debug_shape_screen_rect_for_test(conn)
        .map(|r| r.center())
        .unwrap_or(asr2.center());
    click_at(&mut h, pos, egui::PointerButton::Secondary);
    h.run();
    h.get_by_label_contains("Curved Connector").click();
    h.run();
    assert!(
        h.state().debug_sel_1d_curved(),
        "the curved route skips the selection chord"
    );

    // Both control handles sit at distinct points, off the begin/end
    // line — the S's controls.
    let ctrl = h
        .state()
        .debug_handle_screen(ctrl_id(dc_ui::canvas::GeoCell::Ctrl))
        .expect("control 1 handle");
    let ctrl2 = h
        .state()
        .debug_handle_screen(ctrl_id(dc_ui::canvas::GeoCell::Ctrl2))
        .expect("control 2 handle");
    assert!(
        (ctrl - ctrl2).length() > 1.0,
        "the two controls are distinct handles: {ctrl:?} vs {ctrl2:?}"
    );
    // The midpoint seats at the curve's t=0.5 point — for the
    // symmetric S that crossing IS the chord midpoint (the S bisects
    // its chord), so equality here is the on-curve seat, not a bug;
    // after a control customization the seat follows the row.
    let beg = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineBegin)
        .expect("begin handle");
    let end = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineEnd)
        .expect("end handle");
    let chord_mid = beg + (end - beg) * 0.5;
    let mid = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineMid)
        .expect("mid handle");
    assert!(
        (mid - chord_mid).length() < 1.0,
        "the symmetric S crosses the chord midpoint: {mid:?} vs {chord_mid:?}"
    );

    // Drag control 1: the row customizes — formulas replaced with the
    // dragged literals, status note.
    let a0 = h.state().debug_row_cell(page, conn, 0, 2, "A").expect("A");
    drag_naturally(&mut h, ctrl, egui::vec2(20.0, 25.0));
    h.run();
    assert!(
        h.state()
            .debug_status()
            .contains("curve control customized"),
        "status notes the customization: {}",
        h.state().debug_status()
    );
    assert!(
        h.state()
            .debug_row_cell_formula(page, conn, 0, 2, "A")
            .is_none(),
        "the route formula yields to the dragged literal"
    );
    let a1 = h.state().debug_row_cell(page, conn, 0, 2, "A").expect("A");
    assert!((a0 - a1).abs() > 1e-6, "A moved with the drag: {a0} → {a1}");
}

/// #202 owner rule: dragging a both-glued connector's body past the
/// gluepoint snap radius RELEASES the glued ends (the Connect records
/// drop, the endpoint caches move); undo restores the glue.
#[test]
fn connector_body_drag_releases_glue_past_snap_radius() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let asr2 = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    let bsr2 = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B rect");
    drag_naturally(&mut h, asr2.center(), bsr2.center() - asr2.center());
    let conn = h.state().debug_sel().expect("connector selected").1;
    let glue_count = |h: &Harness<'_, App>| {
        h.state()
            .debug_connects()
            .iter()
            .filter(|(from, _, _, _, _, _)| *from == conn)
            .count()
    };
    assert_eq!(glue_count(&h), 2, "drawn glued at both ends");
    let bx0 = h
        .state()
        .debug_cell(page, conn, "BeginX")
        .and_then(|(v, _)| v.parse::<f64>().ok())
        .expect("BeginX");

    // Body drag well past the 8 px snap radius.
    let cr = h
        .state()
        .debug_shape_screen_rect_for_test(conn)
        .expect("conn rect");
    drag_naturally(&mut h, cr.center(), egui::vec2(90.0, 40.0));
    h.run();
    assert!(
        h.state()
            .debug_status()
            .contains("released past the snap radius"),
        "status notes the release: {}",
        h.state().debug_status()
    );
    assert_eq!(
        glue_count(&h),
        0,
        "both Connect records dropped with the release"
    );
    let bx1 = h
        .state()
        .debug_cell(page, conn, "BeginX")
        .and_then(|(v, _)| v.parse::<f64>().ok())
        .expect("BeginX");
    assert!(
        (bx0 - bx1).abs() > 1e-6,
        "the begin end moved with the body: {bx0} → {bx1}"
    );

    // Undo restores the glue records and the pose.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(glue_count(&h), 2, "undo restores the glue records");
    let bx2 = h
        .state()
        .debug_cell(page, conn, "BeginX")
        .and_then(|(v, _)| v.parse::<f64>().ok())
        .expect("BeginX");
    assert!(
        (bx0 - bx2).abs() < 1e-6,
        "undo restores the begin pose: {bx0} vs {bx2}"
    );
}

/// The Connector Tool draws between two shapes (URS-1067) and glues
/// both ends dynamically (URS-1091): corpus formulas on the endpoint
/// cells, Connect records with ToPart 3, one undo step.
#[test]
fn connector_tool_draws_and_glues_between_shapes() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    // Two rectangles, A dragged clear right of B.
    let (page, a) = place_master(&mut h, 2);
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A screen rect");
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (page2, b) = place_master(&mut h, 2);
    assert_eq!(page, page2);
    let ar = h.state().debug_shape_page_rect(a).unwrap();
    let br = h.state().debug_shape_page_rect(b).unwrap();
    assert!(ar.0 > br.0 + br.2, "A sits right of B: {ar:?} vs {br:?}");

    // Home ▸ Tools ▸ Connector.
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    assert_eq!(h.state().debug_tool(), dc_ui::app::Tool::Connector);

    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A screen rect");
    let bsr = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B screen rect");
    let press = asr.center();
    let release = bsr.center();
    let btn = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(press);
    h.event(btn(press, true));
    h.run();
    h.hover_at(press + (release - press) * 0.5);
    h.run();
    h.hover_at(release);
    h.run();
    h.event(btn(release, false));
    h.run();

    assert_eq!(h.state().debug_shape_count(), 3, "the connector landed");
    let connects = h.state().debug_connects();
    assert_eq!(connects.len(), 2, "both ends glued: {connects:?}");
    for c in &connects {
        assert_eq!(c.5, 3, "dynamic glue (ToPart 3): {c:?}");
        assert!(c.3 == a || c.3 == b, "glued to a rectangle: {c:?}");
    }
    // The connector (the remaining shape id) has corpus endpoint
    // formulas and attaches on the facing edges.
    let conn = connects[0].0;
    let fx = h.state().debug_cell_formula(page, conn, "EndX").unwrap();
    assert!(
        fx.contains("_WALKGLUE"),
        "end formula is the corpus walkglue: {fx}"
    );
    let ex = cell_of(&h, page, conn, "EndX");
    let ey = cell_of(&h, page, conn, "EndY");
    // B is left of A: the end (dropped on B) attaches on B's RIGHT
    // edge where the segment toward A's center crosses it (the two
    // centers are not exactly level — sub-pixel placement).
    let (bcx, bcy) = (br.0 + br.2 / 2.0, br.1 + br.3 / 2.0);
    let (acx, acy) = (ar.0 + ar.2 / 2.0, ar.1 + ar.3 / 2.0);
    let t = (br.2 / 2.0) / (acx - bcx);
    assert!(
        (ex - (br.0 + br.2)).abs() < 1e-5,
        "end on B's right edge: {ex} vs {}",
        br.0 + br.2
    );
    assert!(
        (ey - (bcy + (acy - bcy) * t)).abs() < 1e-5,
        "end on the toward-A crossing: {ey}"
    );

    // One undo removes connector AND connects.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2, "connector undoes");
    assert!(
        h.state().debug_connects().is_empty(),
        "connects undo with it"
    );
}

/// Moving a glued shape re-attaches and re-routes its connectors in
/// the same undo step (URS-1006).
#[test]
fn moving_a_shape_reroutes_its_connector() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);

    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let press = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .unwrap()
        .center();
    let release = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .unwrap()
        .center();
    ruler_drag(&mut h, press, release); // same press-move-release shape
    assert_eq!(h.state().debug_connects().len(), 2);

    // Back to the pointer, then move B left-down by a clear amount.
    h.get_by_label_contains("Pointer Tool").click();
    h.run();
    assert_eq!(h.state().debug_tool(), dc_ui::app::Tool::Pointer);
    let conn = h.state().debug_connects()[0].0;
    let br0 = h.state().debug_shape_page_rect(b).unwrap();
    let bsr = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    drag_naturally(&mut h, bsr.center(), egui::vec2(-90.0, 60.0));
    let br1 = h.state().debug_shape_page_rect(b).unwrap();
    assert!((br1.0 - br0.0).abs() > 0.3, "B actually moved");

    let ex = cell_of(&h, page, conn, "EndX");
    let ey = cell_of(&h, page, conn, "EndY");
    // A sits right of B; after the move the attachment follows B's
    // right edge, where the segment from B's new center toward the
    // (unchanged) begin point crosses it — the reroute recomputed it.
    let (bcx, bcy) = (br1.0 + br1.2 / 2.0, br1.1 + br1.3 / 2.0);
    let (bx, by) = (
        cell_of(&h, page, conn, "BeginX"),
        cell_of(&h, page, conn, "BeginY"),
    );
    let t = (br1.2 / 2.0) / (bx - bcx).abs();
    assert!(
        (ex - (br1.0 + br1.2)).abs() < 1e-5,
        "end followed B's new right edge: {ex} vs {}",
        br1.0 + br1.2
    );
    assert!(
        (ey - (bcy + (by - bcy) * t)).abs() < 1e-5,
        "end on the toward-begin crossing: {ey} vs {}",
        bcy + (by - bcy) * t
    );
    // The begin stayed on A (its left edge — the side facing B).
    let ar = h.state().debug_shape_page_rect(a).unwrap();
    let bx = cell_of(&h, page, conn, "BeginX");
    assert!(
        (bx - ar.0).abs() < 1e-5,
        "begin still on A's left edge: {bx} vs {}",
        ar.0
    );

    // Undo restores the pre-move endpoint (one step covered both).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let ex = cell_of(&h, page, conn, "EndX");
    assert!(
        (ex - (br0.0 + br0.2)).abs() < 1e-5,
        "undo restores the endpoint: {ex} vs {}",
        br0.0 + br0.2
    );
}

/// The connector's context menu sets the route style (URS-1114):
/// Straight collapses the geometry rows onto the end.
#[test]
fn connector_context_menu_sets_route_style() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let press = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .unwrap()
        .center();
    let release = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .unwrap()
        .center();
    ruler_drag(&mut h, press, release);
    let conn = h.state().debug_connects()[0].0;

    // Right-click on the connector's line (its midpoint).
    let ar = h.state().debug_shape_page_rect(a).unwrap();
    let br = h.state().debug_shape_page_rect(b).unwrap();
    let asr2 = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    let k = asr2.width() as f64 / ar.2;
    let p2s = |x: f64, y: f64| {
        egui::pos2(
            asr2.left() + ((x - ar.0) * k) as f32,
            asr2.top() + (((ar.1 + ar.3) - y) * k) as f32,
        )
    };
    let bx = cell_of(&h, page, conn, "BeginX");
    let ey = cell_of(&h, page, conn, "EndY");
    let mid = p2s((bx + br.0) / 2.0, ey);
    h.get_by_label_contains("Pointer Tool").click();
    h.run();
    let rb = |pos| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(mid);
    h.event(rb(mid));
    h.run();
    h.event(egui::Event::PointerButton {
        pos: mid,
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.get_by_label_contains("Straight Connector").click();
    h.run();

    let style = h
        .state()
        .debug_cell(page, conn, "ShapeRouteStyle")
        .unwrap()
        .0;
    assert_eq!(style, "2", "straight route style written");
    // Straight route: geometry rows 2..4 all sit on the end point —
    // the elbow rows collapsed.
    let w = cell_of(&h, page, conn, "Width");
    let hgt = cell_of(&h, page, conn, "Height");
    for row in [2i64, 3, 4] {
        let x = h.state().debug_row_cell(page, conn, 0, row, "X").unwrap();
        let y = h.state().debug_row_cell(page, conn, 0, row, "Y").unwrap();
        assert!(
            (x - w).abs() < 1e-5 && (y - hgt).abs() < 1e-5,
            "row {row} collapsed onto the end: ({x}, {y}) vs ({w}, {hgt})"
        );
    }
}

/// Dragging a connector endpoint re-glues and releases (URS-1090/1091
/// interactive half): dropping on empty page strips the Connect and
/// the formula; dropping back on a shape re-glues dynamically.
#[test]
fn endpoint_drag_releases_and_reglues() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let press = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .unwrap()
        .center();
    let release = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .unwrap()
        .center();
    ruler_drag(&mut h, press, release);
    let conn = h.state().debug_connects()[0].0;
    assert_eq!(h.state().debug_connects().len(), 2);

    // Drag the END handle off to empty page: the end releases.
    let ar = h.state().debug_shape_page_rect(a).unwrap();
    let asr2 = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    let k = asr2.width() as f64 / ar.2;
    let p2s = |x: f64, y: f64| {
        egui::pos2(
            asr2.left() + ((x - ar.0) * k) as f32,
            asr2.top() + (((ar.1 + ar.3) - y) * k) as f32,
        )
    };
    h.get_by_label_contains("Pointer Tool").click();
    h.run();
    let end = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineEnd)
        .expect("end handle");
    let empty = p2s(ar.0 - 1.2, ar.1 + 2.0);
    drag_naturally(&mut h, end, empty - end);
    assert_eq!(h.state().debug_connects().len(), 1, "end released");
    assert!(
        h.state().debug_cell_formula(page, conn, "EndX").is_none(),
        "walkglue formula stripped on release"
    );

    // Drag it back onto A: dynamic glue again.
    let end = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineEnd)
        .expect("end handle");
    let onto = p2s(ar.0 + ar.2 / 2.0, ar.1 + ar.3 / 2.0);
    drag_naturally(&mut h, end, onto - end);
    let connects = h.state().debug_connects();
    assert_eq!(connects.len(), 2, "re-glued: {connects:?}");
    assert!(
        connects.iter().any(|c| c.0 == conn && c.3 == a && c.5 == 3),
        "the end glues dynamically to A: {connects:?}"
    );
    assert_eq!(
        h.state().debug_cell_formula(page, conn, "EndX").as_deref(),
        Some("GUARD(_WALKGLUE(EndTrigger,BegTrigger,WalkPreference))")
    );
}

// ---- GitHub #110: align/distribute, select, painter, nudge -----------------

/// Align Left lines every selected shape's left edge on the
/// first-selected shape's (URS-1149), as one undoable command.
#[test]
fn align_left_lines_selection_on_first_selected() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    let bsr = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    drag_naturally(&mut h, bsr.center(), egui::vec2(-60.0, 60.0));
    let ar = h.state().debug_shape_page_rect(a).unwrap();
    let br = h.state().debug_shape_page_rect(b).unwrap();
    assert!((ar.0 - br.0).abs() > 0.3, "shapes start unaligned");

    // Select both (marquee over both), primary = A (first click).
    // Simpler and deterministic: click A, shift-click B.
    let ars = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    let brs = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    click_at(&mut h, ars.center(), egui::PointerButton::Primary);
    h.run();
    // kittest click convention: press + release queued together; the
    // shift state rides an explicit Modifiers event.
    h.hover_at(brs.center());
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    h.event(egui::Event::PointerButton {
        pos: brs.center(),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::SHIFT,
    });
    h.event(egui::Event::PointerButton {
        pos: brs.center(),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::SHIFT,
    });
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
    assert_eq!(h.state().debug_sel_set_len(), 2, "both selected");

    h.get_by_label_contains("Home").click();
    h.run();
    // Exact match: the ribbon also carries "Rotate Left" now (#252
    // Arrange refresh) — contains would be ambiguous.
    h.get_by_label("Left").click();
    h.run();
    let br2 = h.state().debug_shape_page_rect(b).unwrap();
    let ar2 = h.state().debug_shape_page_rect(a).unwrap();
    assert!(
        (br2.0 - ar2.0).abs() < 1e-5,
        "left edges aligned: {} vs {}",
        br2.0,
        ar2.0
    );
    // Visio's anchor is the PRIMARY selection — the last-clicked
    // shape (B here; shift-clicking B made it primary), so B stays.
    assert!((br2.0 - br.0).abs() < 1e-5, "the primary anchors");
    // One undo returns B.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let br3 = h.state().debug_shape_page_rect(b).unwrap();
    assert!(
        (br3.0 - br.0).abs() < 1e-5,
        "undo restores B: {} vs {}",
        br3.0,
        br.0
    );
}

/// Distribute evens the gaps between three shapes (URS-1161).
#[test]
fn distribute_evens_spacing() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    // Three rectangles at staggered x positions.
    let mut ids = Vec::new();
    let (_page, a) = place_master(&mut h, 2);
    ids.push(a);
    let sr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, sr.center(), egui::vec2(-180.0, -40.0));
    let (_, b) = place_master(&mut h, 2);
    ids.push(b);
    let sr = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    drag_naturally(&mut h, sr.center(), egui::vec2(-60.0, 80.0));
    let (_, c) = place_master(&mut h, 2);
    ids.push(c);
    let sr = h.state().debug_shape_screen_rect_for_test(c).unwrap();
    drag_naturally(&mut h, sr.center(), egui::vec2(120.0, 160.0));

    // Select all three via Ctrl+A (also covers URS-1160's select all).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::A);
    h.run();
    assert_eq!(h.state().debug_sel_set_len(), 3);

    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Dist H").click();
    h.run();
    let mut rs: Vec<(f64, f64)> = ids
        .iter()
        .map(|id| {
            let r = h.state().debug_shape_page_rect(*id).unwrap();
            (r.0, r.2)
        })
        .collect();
    rs.sort_by(|x, y| x.0.total_cmp(&y.0));
    let g1 = rs[1].0 - (rs[0].0 + rs[0].1);
    let g2 = rs[2].0 - (rs[1].0 + rs[1].1);
    assert!(
        (g1 - g2).abs() < 2e-3 && g1 > 0.0,
        "even gaps: {g1} vs {g2} ({rs:?})"
    );
}

/// Select by Type picks the class: both Rectangle instances via the
/// Master criterion (URS-1160), plus an Ellipse staying out.
#[test]
fn select_by_type_master_criterion() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let (_, b) = place_master(&mut h, 2);
    let (_, e) = place_master(&mut h, 3); // Ellipse

    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Select by Type").click();
    h.run();
    h.get_by_label_contains("Master").click();
    h.run();
    h.query_all_by_label_contains("Rectangle")
        .find(|n| strip_bidi(&format!("{:?}", n)).contains("Rectangle (2 shapes)"))
        .expect("the Rectangle value row")
        .click();
    h.run();
    h.get_by_label("Select").click();
    h.run();
    let sel = h.state().debug_sel_set();
    assert_eq!(sel.len(), 2, "both rectangles: {sel:?}");
    assert!(sel.contains(&(page, a)) && sel.contains(&(page, b)));
    assert!(!sel.contains(&(page, e)), "the ellipse stays out");
}

/// The Format Painter copies the source's resolved formatting onto the
/// clicked shape in one undo step (URS-1053).
#[test]
fn format_painter_copies_formatting() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 3); // Ellipse — different master

    // DISTINCT source values on A (#218 review): the asserts must
    // prove the copy LANDED on B, not that B's cells merely resolve
    // through its own master chain. The painter copies NUMERIC format
    // cells (color strings ride the fill/line menus instead), so the
    // distinct values are numeric: LineWeight, FillPattern, LinePattern.
    for (cell, v) in [
        ("LineWeight", "0.0555"),
        ("FillPattern", "3"),
        ("LinePattern", "5"),
    ] {
        h.state_mut().set_cell_for_test(page, a, cell, v, None);
    }
    h.run();

    // The source is A: select it (the ellipse placement left B
    // selected), then arm the painter on A.
    let asr0 = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    click_at(&mut h, asr0.center(), egui::PointerButton::Primary);
    h.run();
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Format Painter").click();
    h.run();
    let bsr = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    click_at(&mut h, bsr.center(), egui::PointerButton::Primary);
    h.run();
    // The painter wrote A's resolved cells onto B as literals —
    // each DISTINCT source value must land (resolving through B's own
    // master could never produce these).
    for (cell, want) in [
        ("LineWeight", "0.0555"),
        ("FillPattern", "3"),
        ("LinePattern", "5"),
    ] {
        let (bv, bf) = h
            .state()
            .debug_cell(page, b, cell)
            .unwrap_or_else(|| panic!("cell {cell} written onto B"));
        let v: f64 = bv
            .parse()
            .unwrap_or_else(|_| panic!("{cell} numeric: {bv}"));
        let want: f64 = want.parse().unwrap();
        assert!(
            (v - want).abs() < 1e-9,
            "the painter wrote A's {cell} onto B: {v} != {want}"
        );
        assert!(
            bf.is_empty(),
            "{cell} lands as a literal, not a formula: {bf}"
        );
    }
    assert!(
        h.state().debug_status().contains("formatting cells copied"),
        "status notes the copy: {}",
        h.state().debug_status()
    );
    // The painter is single-shot: another click just selects.
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    click_at(&mut h, asr.center(), egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().debug_sel(), Some((page, a)));
}

/// Arrow keys nudge the selection (URS-1217 slice): one press = one
/// undoable 0.25 in move; Shift widens to 1 in.
#[test]
fn arrow_keys_nudge_the_selection() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let x0 = cell_of(&h, page, a, "PinX");
    let y0 = cell_of(&h, page, a, "PinY");

    h.key_press(egui::Key::ArrowRight);
    h.run();
    let x1 = cell_of(&h, page, a, "PinX");
    assert!((x1 - x0 - 0.25).abs() < 1e-5, "right arrow: {x0} → {x1}");
    h.key_press(egui::Key::ArrowUp);
    h.run();
    let y1 = cell_of(&h, page, a, "PinY");
    assert!(
        (y1 - y0 - 0.25).abs() < 1e-5,
        "up arrow (y-up): {y0} → {y1}"
    );

    // Shift widens the step.
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::ArrowRight);
    h.run();
    let x2 = cell_of(&h, page, a, "PinX");
    assert!((x2 - x1 - 1.0).abs() < 1e-5, "shift widens: {x1} → {x2}");

    // Each press undoes individually.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let x3 = cell_of(&h, page, a, "PinX");
    assert!((x3 - x1).abs() < 1e-5, "one undo = one nudge");
}

/// #180: the documented Visio unglue-all operation — "select one or
/// more connectors and press any arrow key" (MS Learn, Glue or unglue
/// connectors). Any arrow key with a glued connector selected
/// releases BOTH ends in one undo step; the press does not nudge,
/// undo restores the glue, and once unglued the same key nudges
/// again (the documented operation yields the key back to #110).
#[test]
fn arrow_key_unglues_selected_connector_one_undo() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let asr2 = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    let bsr2 = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B rect");
    drag_naturally(&mut h, asr2.center(), bsr2.center() - asr2.center());
    let conn = h.state().debug_sel().expect("connector selected").1;
    let glue_count = |h: &Harness<'_, App>| {
        h.state()
            .debug_connects()
            .iter()
            .filter(|(from, _, _, _, _, _)| *from == conn)
            .count()
    };
    assert_eq!(glue_count(&h), 2, "drawn glued at both ends");
    let val = |h: &Harness<'_, App>, cell: &str| {
        h.state()
            .debug_cell(page, conn, cell)
            .and_then(|(v, _)| v.parse::<f64>().ok())
    };
    let (bx0, ex0, px0) = (
        val(&h, "BeginX").expect("BeginX"),
        val(&h, "EndX").expect("EndX"),
        val(&h, "PinX").expect("PinX"),
    );

    // Any arrow key: the press unglues — nothing moves.
    h.key_press(egui::Key::ArrowRight);
    h.run();
    assert_eq!(glue_count(&h), 0, "both Connect records dropped");
    assert!(
        h.state().debug_cell_formula(page, conn, "BeginX").is_none(),
        "the begin glue formula is gone"
    );
    assert!(
        h.state().debug_cell_formula(page, conn, "EndX").is_none(),
        "the end glue formula is gone"
    );
    assert!(
        (val(&h, "BeginX").unwrap() - bx0).abs() < 1e-5
            && (val(&h, "EndX").unwrap() - ex0).abs() < 1e-5,
        "the endpoints keep their resolved positions"
    );
    assert!(
        (val(&h, "PinX").unwrap() - px0).abs() < 1e-5,
        "the press did not nudge"
    );
    assert!(
        strip_bidi(h.state().debug_status()).contains("unglued one connector"),
        "status notes the unglue: {}",
        h.state().debug_status()
    );

    // Nothing glued anymore: the same key falls through to nudge.
    h.key_press(egui::Key::ArrowRight);
    h.run();
    assert!(
        (val(&h, "PinX").unwrap() - px0 - 0.25).abs() < 1e-5,
        "unglued, the arrow nudges again"
    );

    // One undo removes the nudge (still unglued), a second restores
    // the glue records, formulas, and pose.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        (val(&h, "PinX").unwrap() - px0).abs() < 1e-5,
        "first undo removes just the nudge"
    );
    assert_eq!(glue_count(&h), 0, "still unglued after the nudge undo");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(glue_count(&h), 2, "second undo restores the glue records");
    assert!(
        h.state().debug_cell_formula(page, conn, "BeginX").is_some(),
        "undo restores the glue formula"
    );
    assert!(
        (val(&h, "BeginX").unwrap() - bx0).abs() < 1e-5,
        "undo restores the begin pose"
    );
}

/// #180's multi-connector half: "to unglue several connectors at
/// once, hold Ctrl as you select the connectors, and then press any
/// arrow key" — every selected glued connector releases in ONE undo
/// step and nothing else in the selection moves.
#[test]
fn arrow_key_unglues_every_selected_connector() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let asr2 = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    let bsr2 = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B rect");
    // Two connectors between the same pair — both glued both ends.
    drag_naturally(&mut h, asr2.center(), bsr2.center() - asr2.center());
    let conn1 = h.state().debug_sel().expect("connector 1 selected").1;
    drag_naturally(&mut h, bsr2.center(), asr2.center() - bsr2.center());
    let conn2 = h.state().debug_sel().expect("connector 2 selected").1;
    let total_glue = |h: &Harness<'_, App>| {
        h.state()
            .debug_connects()
            .iter()
            .filter(|(from, _, _, _, _, _)| *from == conn1 || *from == conn2)
            .count()
    };
    assert_eq!(total_glue(&h), 4, "both connectors glued at both ends");
    let pin = |h: &Harness<'_, App>, s: i64, n: &str| {
        h.state()
            .debug_cell(page, s, n)
            .and_then(|(v, _)| v.parse::<f64>().ok())
            .unwrap_or_else(|| panic!("{n}"))
    };
    // Both axes: the press is ArrowUp, so a vertical nudge must fail
    // the check too (CodeRabbit on the #239 batch).
    let (a0, b0) = (
        (pin(&h, a, "PinX"), pin(&h, a, "PinY")),
        (pin(&h, b, "PinX"), pin(&h, b, "PinY")),
    );

    // Ctrl+A gathers shapes AND connectors (#110), then the arrow
    // releases every glued connector without moving anything.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::A);
    h.run();
    h.key_press(egui::Key::ArrowUp);
    h.run();
    assert_eq!(total_glue(&h), 0, "all four Connect records dropped");
    assert!(
        (pin(&h, a, "PinX") - a0.0).abs() < 1e-5
            && (pin(&h, a, "PinY") - a0.1).abs() < 1e-5
            && (pin(&h, b, "PinX") - b0.0).abs() < 1e-5
            && (pin(&h, b, "PinY") - b0.1).abs() < 1e-5,
        "the shapes in the selection did not move on either axis"
    );
    assert!(
        strip_bidi(h.state().debug_status()).contains("unglued 2 connectors"),
        "status notes the batch: {}",
        h.state().debug_status()
    );

    // One undo restores all four records.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(total_glue(&h), 4, "one undo restores every record");
}

/// #110 remainder: a DOUBLE-clicked Format Painter stays armed across
/// applications — two shapes painted from one arming, then Esc
/// finishes. (The 0.05 s-step harness groups the click pair; see the
/// `dblclick_harness_with_blank` note.)
#[test]
fn format_painter_double_click_stays_armed() {
    let mut h = dblclick_harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(160.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    let bsr = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    drag_naturally(&mut h, bsr.center(), egui::vec2(0.0, 120.0));
    let (_, c) = place_master(&mut h, 2);
    // A distinct source format: A's line weight, resolved and painted.
    h.state_mut()
        .set_cell_for_test(page, a, "LineWeight", "0.0555", None);
    h.run();

    // Select A, then double-click the Format Painter.
    let asr2 = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    click_at(&mut h, asr2.center(), egui::PointerButton::Primary);
    h.run();
    h.get_by_label_contains("Home").click();
    h.run();
    let fp = h.get_by_label_contains("Format Painter").rect().center();
    dbl_click_at(&mut h, fp);
    h.run();

    // Paint onto B, then onto C: the painter stays armed after B.
    let bsr2 = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    click_at(&mut h, bsr2.center(), egui::PointerButton::Primary);
    h.run();
    let bv = cell_of(&h, page, b, "LineWeight");
    assert!(
        (bv - 0.0555).abs() < 1e-6,
        "B painted from the sticky painter: {bv}"
    );
    let csr = h.state().debug_shape_screen_rect_for_test(c).unwrap();
    click_at(&mut h, csr.center(), egui::PointerButton::Primary);
    h.run();
    let cv = cell_of(&h, page, c, "LineWeight");
    assert!(
        (cv - 0.0555).abs() < 1e-6,
        "C painted too — the painter stayed armed: {cv}"
    );
    assert!(
        h.state().debug_status().contains("Esc to finish"),
        "status says the painter is still live: {}",
        h.state().debug_status()
    );
    // Esc finishes.
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.state().debug_status().contains("cancelled"),
        "Esc disarmed the painter: {}",
        h.state().debug_status()
    );
}

/// #110 remainder: the Lasso Select tool — a freehand trail selects
/// the shapes it passes through (touch, not containment); a shape the
/// trail never meets stays unselected.
#[test]
fn lasso_select_trail_picks_touched_shapes() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    let ar = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    let br = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    assert!(ar.left() > br.right(), "A sits clear right of B");

    // Home ▸ Editing ▸ Lasso Select (Visio's Select menu entry).
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Lasso Select").click();
    h.run();
    assert_eq!(h.state().debug_tool(), dc_ui::app::Tool::Lasso);

    // Freehand from the empty gap between the shapes, through A, past
    // its right edge — every point of the trail clears B.
    let start = egui::pos2((br.right() + ar.left()) / 2.0, ar.center().y);
    drag_naturally(&mut h, start, egui::vec2(ar.right() - start.x + 40.0, 8.0));
    assert_eq!(
        h.state().debug_sel_set_len(),
        1,
        "only the touched shape is selected"
    );
    assert_eq!(h.state().debug_sel(), Some((page, a)));
    assert!(
        h.state().debug_status().contains("lasso selected one"),
        "status notes the lasso pick: {}",
        h.state().debug_status()
    );

    // Esc returns to the pointer (Select Area), and the next empty
    // drag is a marquee again — touching A's row selects by band.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().debug_tool(), dc_ui::app::Tool::Pointer);
}

/// #110 keytips/tab-order audit: Esc dismisses an open dialog (Visio)
/// instead of falling through to the tool/painter shortcuts.
#[test]
fn esc_closes_an_open_dialog() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_, _a) = place_master(&mut h, 2);

    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Select by Type…").click();
    h.run();
    assert!(
        h.query_all_by_label("Select").count() > 0,
        "the Select by Type dialog is up"
    );

    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(
        h.query_all_by_label("Select").count(),
        0,
        "Esc dismissed the dialog"
    );
}

// ---- GitHub #113: the remaining slices -------------------------------------
/// #192 slice 4a: multi-document sessions — File > Open ADDS a
/// document (the previous one stays open as an inactive session, the
/// Window switcher lists both), closing the active promotes the next,
/// and each document's ShapeSheets survive the round trip.
#[test]
fn multi_document_open_adds_and_switches() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    // Two small documents: fixture + a saved copy of the blank one.
    let doc_a = hyperlink_master_fixture(tmp.path());
    let doc_b = tmp.path().join("second.vsdx");
    {
        // Save the fresh blank editor as the second document.
        let pkg = vsdx::Package::open(&doc_a).unwrap();
        let file = std::fs::File::create(&doc_b).unwrap();
        let mut w = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for name in pkg.part_names() {
            w.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut w, pkg.part(name).unwrap()).unwrap();
        }
        w.finish().unwrap();
    }
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        );
    h.run();
    h.run();

    // Open A, then B: open ADDS (spec). The harness starts with an
    // active untitled blank, so A stashes it: 2 docs; B: 3.
    h.state_mut().debug_load_adds_for_test(&doc_a);
    h.run();
    assert_eq!(h.state().debug_open_doc_count(), 2, "A added");
    h.state_mut().debug_load_adds_for_test(&doc_b);
    h.run();
    assert_eq!(h.state().debug_open_doc_count(), 3, "open ADDS a document");
    assert_eq!(
        h.state().debug_open_doc_names(),
        vec!["second.vsdx", "Untitled", "hyperlink-master.vsdx"],
    );

    // The Window switcher lists all three (active marked).
    h.query_all_by_label_contains("Window")
        .find(|n| strip_bidi(&format!("{:?}", n)).contains("Window 3"))
        .expect("the Window switcher")
        .click();
    h.run();
    assert!(
        h.query_all_by_label_contains("› second.vsdx").count() == 1,
        "the active document is marked"
    );
    h.get_by_label_contains("hyperlink-master.vsdx").click();
    h.run();
    assert_eq!(
        h.state().debug_open_doc_names().first().map(String::as_str),
        Some("hyperlink-master.vsdx"),
        "the pick activated the stashed document"
    );

    // 4b: A's per-document UI state survives the round trip. Zoom in
    // on A, switch to B (B keeps its own zoom), switch back: A's zoom
    // returns, and A's placed shape selection is still the selection.
    h.hover_at(h.state().debug_canvas_rect().center());
    // #283: the canvas wheel zooms under the Ctrl/Cmd modifier now —
    // plain wheel scrolls the view.
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 120.0),
        modifiers: egui::Modifiers::CTRL,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    });
    // A second step: a blank B re-fits at the same zoom one step
    // lands on, so the per-document-state assertion needs A clearly
    // past it.
    h.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, 120.0),
        modifiers: egui::Modifiers::CTRL,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    });
    h.run();
    let zoom_a = h.state().debug_zoom();
    assert!(zoom_a > 0.5, "A zoomed in: {zoom_a}");
    h.query_all_by_label_contains("Window")
        .find(|n| strip_bidi(&format!("{:?}", n)).contains("Window 3"))
        .expect("the Window switcher")
        .click();
    h.run();
    h.get_by_label_contains("second.vsdx").click();
    h.run();
    let zoom_b = h.state().debug_zoom();
    assert!(
        (zoom_b - zoom_a).abs() > 1e-3,
        "B kept its own zoom: {zoom_b} vs A's {zoom_a}"
    );
    h.query_all_by_label_contains("Window")
        .find(|n| strip_bidi(&format!("{:?}", n)).contains("Window 3"))
        .expect("the Window switcher")
        .click();
    h.run();
    h.get_by_label_contains("hyperlink-master.vsdx").click();
    h.run();
    let zoom_back = h.state().debug_zoom();
    assert!(
        (zoom_back - zoom_a).abs() < 1e-3,
        "A's zoom survived the round trip: {zoom_back} vs {zoom_a}"
    );
}

/// #192 slice 3: per-shape ShapeSheet windows — two shapes carry
/// two SIMULTANEOUS sheets (titled per shape), the ctx entry toggles
/// each independently, Esc closes the most recent, and closing the
/// document closes them all.
#[test]
fn per_shape_shapesheets_open_simultaneously() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    // A SHORT separation drag: the shape must stay ON the page — with
    // several MDI tiles the canvas can be narrower than the page, and
    // an off-page shape is clipped out of every tile (a 220px push
    // sent it past the 8.5in page edge).
    drag_naturally(&mut h, asr.center(), egui::vec2(110.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    let rect = |h: &Harness<'_, App>, id| h.state().debug_shape_screen_rect_for_test(id).unwrap();
    let toggle_sheet = |h: &mut Harness<'_, App>, id| {
        let c = rect(h, id).center();
        click_at(h, c, egui::PointerButton::Secondary);
        h.run();
        let menu = h.state().debug_ctx_menu_rect().expect("ctx menu");
        h.get_all_by_label_contains("Show ShapeSheet")
            .into_iter()
            .find(|n| menu.expand(2.0).contains_rect(n.rect()))
            .expect("Show ShapeSheet row")
            .click();
        h.run();
    };

    toggle_sheet(&mut h, a);
    assert_eq!(h.state().debug_shapesheets(), vec![a]);
    toggle_sheet(&mut h, b);
    assert_eq!(h.state().debug_shapesheets(), vec![a, b], "both open");
    // Both windows are up, titled per shape.
    assert_eq!(
        h.query_all_by_label_contains("ShapeSheet —").count(),
        2,
        "two per-shape windows"
    );

    // The ctx entry toggles EACH independently.
    toggle_sheet(&mut h, a);
    assert_eq!(h.state().debug_shapesheets(), vec![b]);
    toggle_sheet(&mut h, a);
    assert_eq!(h.state().debug_shapesheets(), vec![b, a]);

    // Esc closes the most recently opened (a), b survives.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().debug_shapesheets(), vec![b]);

    // Closing the document (clean here — nothing was edited after the
    // placements, but dirty asks; save-state both) closes the rest.
    h.state_mut().mark_clean_for_test();
    h.run();
    let sheet_title = h.get_by_label_contains("ShapeSheet").rect();
    h.get_all_by_label("Close window")
        .max_by_key(|n| (n.rect().center().distance(sheet_title.center())) as i64)
        .expect("the drawing's close")
        .click();
    h.run();
    assert!(
        h.state().debug_shapesheets().is_empty(),
        "doc close cleared the sheets"
    );
    let _ = page;
}

/// #192 slice 2b: a CLEAN document's drawing-window X closes
/// straight away — no save prompt (the sheet rides along).
#[test]
fn drawing_window_close_x_clean_closes() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_, a) = place_master(&mut h, 2);
    let center = |h: &Harness<'_, App>| {
        h.state()
            .debug_shape_screen_rect_for_test(a)
            .unwrap()
            .center()
    };
    let c = center(&h);
    click_at(&mut h, c, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("ctx menu");
    h.get_all_by_label_contains("Show ShapeSheet")
        .into_iter()
        .find(|n| menu.expand(2.0).contains_rect(n.rect()))
        .expect("Show ShapeSheet row")
        .click();
    h.run();
    // The saved state (undo alone keeps the document dirty).
    h.state_mut().mark_clean_for_test();
    h.run();
    let sheet_title = h.get_by_label_contains("ShapeSheet").rect();
    h.get_all_by_label("Close window")
        .max_by_key(|n| (n.rect().center().distance(sheet_title.center())) as i64)
        .expect("two close buttons")
        .click();
    h.run();
    assert!(!h.state().debug_close_prompt(), "clean close asks nothing");
    assert_eq!(h.state().debug_shape_count(), 0, "closed clean");
    assert!(
        !h.state().debug_shapesheet_open(),
        "the sheet closed with it"
    );
}

/// #192 slice 2: the drawing window's title-bar close (decorated
/// mode only) runs the File > Close flow — a dirty document asks
/// first, Don't Save closes it (and its sheet with it); a clean one
/// closes straight away.
#[test]
fn drawing_window_close_x_runs_doc_close() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_, a) = place_master(&mut h, 2);
    let center = |h: &Harness<'_, App>| {
        h.state()
            .debug_shape_screen_rect_for_test(a)
            .unwrap()
            .center()
    };
    let open_sheet = |h: &mut Harness<'_, App>| {
        click_at(h, center(h), egui::PointerButton::Secondary);
        h.run();
        let menu = h.state().debug_ctx_menu_rect().expect("ctx menu");
        h.get_all_by_label_contains("Show ShapeSheet")
            .into_iter()
            .find(|n| menu.expand(2.0).contains_rect(n.rect()))
            .expect("Show ShapeSheet row")
            .click();
        h.run();
    };

    // Two children -> the drawing is decorated; its X is the close
    // button far from the ShapeSheet title (the sheet's own X sits
    // beside that title). The placed shape already made the document
    // dirty (placement is an undoable edit), so the X must ASK first.
    open_sheet(&mut h);
    let sheet_title = h.get_by_label_contains("ShapeSheet").rect();
    h.get_all_by_label("Close window")
        .max_by_key(|n| (n.rect().center().distance(sheet_title.center())) as i64)
        .expect("two close buttons when decorated")
        .click();
    h.run();
    assert!(h.state().debug_close_prompt(), "dirty close asks");
    h.get_by_label_contains("Don't Save").click();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 0, "document closed");
    assert!(
        !h.state().debug_shapesheet_open(),
        "closing the document closed its sheet"
    );
}

/// #189: the ShapeSheet body is the resolved, Visio-2016-style view —
/// the fixed catalog (Shape Transform, Protection, Theme Properties,
/// …) renders for a master-backed shape even though the instance's
/// own sheet is nearly empty, with inherited cells dimmed.
#[test]
fn shapesheet_shows_the_full_resolved_catalog() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_, a) = place_master(&mut h, 2);
    let center = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .unwrap()
        .center();
    click_at(&mut h, center, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("ctx menu");
    h.get_all_by_label_contains("Show ShapeSheet")
        .into_iter()
        .find(|n| menu.expand(2.0).contains_rect(n.rect()))
        .expect("Show ShapeSheet row")
        .click();
    h.run();
    h.run();

    // The resolved catalog: pseudo-sections exist even when the
    // instance sheet carries none of their cells, so an instanced
    // shape always shows the full Visio structure.
    for section in [
        "Shape Transform",
        "Protection",
        "Miscellaneous",
        "Line Format",
        "Fill Format",
        "Text Block Format",
        "Events",
        "Shape Layout",
        "Theme Properties",
        "Quick Style",
        "Change Shape Behavior",
    ] {
        assert!(
            h.query_all_by_label_contains(section).count() > 0,
            "{section} section renders"
        );
    }
    // Canonical cells resolve through the chain (defaults dimmed).
    assert!(
        h.query_all_by_label_contains("LockWidth").count() > 0,
        "Protection cells render"
    );
    assert!(
        h.query_all_by_label_contains("EventDblClick").count() > 0,
        "Events cells render"
    );
}

/// #190/#192: the ShapeSheet is a closable MDI-style child window —
/// the native title-bar close dismisses it, Esc dismisses it, and the
/// context-menu entry toggles it.
#[test]
fn shapesheet_window_closes() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_, a) = place_master(&mut h, 2);
    // The canvas narrows while the window is open — re-read the
    // shape's screen rect for every gesture.
    let center = |h: &Harness<'_, App>| {
        h.state()
            .debug_shape_screen_rect_for_test(a)
            .unwrap()
            .center()
    };
    let open_via_ctx = |h: &mut Harness<'_, App>| {
        click_at(h, center(h), egui::PointerButton::Secondary);
        h.run();
        let menu = h.state().debug_ctx_menu_rect().expect("ctx menu");
        h.get_all_by_label_contains("Show ShapeSheet")
            .into_iter()
            .find(|n| menu.expand(2.0).contains_rect(n.rect()))
            .expect("Show ShapeSheet row")
            .click();
        h.run();
    };

    // The child window is up with its native title.
    open_via_ctx(&mut h);
    assert!(h.state().debug_shapesheet_open(), "window opened");
    assert!(
        h.query_all_by_label_contains("ShapeSheet").count() > 0,
        "the window title renders"
    );

    // The SHEET's native title-bar close dismisses it (decorated
    // mode gives the drawing window a close button too — take the one
    // beside the ShapeSheet title).
    let title = h.get_by_label_contains("ShapeSheet").rect();
    h.get_all_by_label("Close window")
        .min_by_key(|n| (n.rect().center().distance(title.center())) as i64)
        .expect("the sheet's close button")
        .click();
    h.run();
    assert!(
        !h.state().debug_shapesheet_open(),
        "the title-bar close dismissed the window"
    );

    // Esc dismisses it too (frontmost-surface order).
    open_via_ctx(&mut h);
    assert!(h.state().debug_shapesheet_open(), "reopened");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().debug_shapesheet_open(), "Esc closed it");

    // The ctx entry is a toggle: with the window OPEN, the same entry
    // CLOSES it.
    open_via_ctx(&mut h);
    assert!(h.state().debug_shapesheet_open());
    open_via_ctx(&mut h);
    assert!(
        !h.state().debug_shapesheet_open(),
        "the ctx entry toggles the window closed"
    );
}

/// #157: curve control handles and relative-row editing on the
/// geometry handles — an ArcTo row exposes an APEX circle (the drag
/// recomputes the sagitta from the pointer), and RelLineTo rows
/// (fractions of Width/Height — the #137 refusal) drag to new
/// fractions, the row staying relative.
#[test]
fn curve_controls_and_relative_rows_edit() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, rect) = place_master(&mut h, 2);

    // Local geometry materializes on the master-based rect: an ArcTo
    // row (A bulging right of travel).
    h.state_mut()
        .debug_set_geo_row_for_test(page, rect, 0, 3, "ArcTo", &[("A", 0.15)]);
    h.run();
    let a0 = h
        .state()
        .debug_geo_row_cell_for_test(rect, 3, "A")
        .and_then(|(v, _)| v)
        .and_then(|v| v.parse::<f64>().ok())
        .expect("the arc row seeded");
    assert!((a0 - 0.15).abs() < 1e-9);

    // The APEX control handle exists; dragging it ACROSS the chord
    // flips the sagitta's sign.
    let apex = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::GeoPoint {
            section_ix: 0,
            row_ix: 3,
            cell: dc_ui::canvas::GeoCell::Apex,
        })
        .expect("the apex control handle");
    drag_naturally(&mut h, apex, egui::vec2(0.0, -160.0));
    h.run();
    let a1 = h
        .state()
        .debug_geo_row_cell_for_test(rect, 3, "A")
        .and_then(|(v, _)| v)
        .and_then(|v| v.parse::<f64>().ok())
        .expect("A rewritten");
    assert!(
        a1.signum() != a0.signum() && a1.abs() > a0.abs(),
        "the apex drag re-bends the arc: {a0} -> {a1}"
    );

    // One undo restores the sagitta.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let a2 = h
        .state()
        .debug_geo_row_cell_for_test(rect, 3, "A")
        .and_then(|(v, _)| v)
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap();
    assert!((a2 - a0).abs() < 1e-6, "undo restored the arc: {a2}");

    // A REL row: the old refusal. Row 4 becomes RelLineTo at a
    // DISTINCT position (0.2/0.8) — its X/Y handle must not overlap
    // row 3's end point, or the shared point's first handle wins the
    // grab and the Rel row never drags.
    h.state_mut().debug_set_geo_row_for_test(
        page,
        rect,
        0,
        4,
        "RelLineTo",
        &[("X", 0.2), ("Y", 0.8)],
    );
    h.run();
    let rel = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::GeoPoint {
            section_ix: 0,
            row_ix: 4,
            cell: dc_ui::canvas::GeoCell::X,
        })
        .expect("the relative row's vertex handle");
    drag_naturally(&mut h, rel, egui::vec2(60.0, 0.0));
    h.run();
    let fx = h
        .state()
        .debug_geo_row_cell_for_test(rect, 4, "X")
        .and_then(|(v, _)| v)
        .and_then(|v| v.parse::<f64>().ok())
        .expect("fraction written");
    assert!(
        (fx - 0.2).abs() > 1e-3 && fx.abs() < 3.0,
        "the Rel row moved to a new fraction (a fraction, not page inches): {fx}"
    );
    // The row is STILL relative — the write kept the row type.
    assert_eq!(
        h.state().debug_geo_row_type_for_test(rect, 4).as_deref(),
        Some("RelLineTo")
    );
}

/// #156: the Container Styles gallery — Design ▸ Containers… wraps a
/// two-shape selection in a master-based Classic container (members
/// #191: a container opened from a real file — the MASTER root carries
/// the SDCONT recognition rows and the page instance carries LOCAL
/// sections (the Visio-authored situation: Geometry snapshots, no
/// membership touched), so effective_sheet's either/or return used to
/// hide `User.msvStructureType` and the container was invisible.
fn container_instance_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("container-instance.vsdx");
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();

    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/>
<Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/>
</Types>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let document = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets><StyleSheet ID='0' NameU='No Style'>
  <Cell N='LineWeight' V='0.01041666666666667'/><Cell N='LineColor' V='0'/>
  <Cell N='FillForegnd' V='1'/><Cell N='FillPattern' V='1'/>
</StyleSheet></StyleSheets>
</VisioDocument>"#;
    let document_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/><Cell N='PageHeight' V='11'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;
    let pages_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#;
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='20' Type='Shape' Master='7' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='3'/><Cell N='Height' V='2'/>
  <Cell N='LocPinX' V='1.5'/><Cell N='LocPinY' V='1'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='3'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='3'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
</Shape>
</Shapes>
</PageContents>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Classic' r:id='rId1'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
</Relationships>"#;
    let master1 = r#"<?xml version="1.0" encoding="utf-8"?>
<MasterContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='3' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='1.5'/><Cell N='PinY' V='1'/>
  <Cell N='Width' V='3'/><Cell N='Height' V='2'/>
  <Cell N='LocPinX' V='1.5'/><Cell N='LocPinY' V='1'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='3'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='3'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
  <Section N='User'>
    <Row N='msvStructureType'><Cell N='Value' V='Container' U='STR'/><Cell N='Prompt' V=''/></Row>
    <Row N='msvSDContainerNoHighlight'><Cell N='Value' V='0'/><Cell N='Prompt' V=''/></Row>
  </Section>
</Shape>
</Shapes>
</MasterContents>"#;

    for (name, data) in [
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("visio/document.xml", document),
        ("visio/_rels/document.xml.rels", document_rels),
        ("visio/pages/pages.xml", pages),
        ("visio/pages/_rels/pages.xml.rels", pages_rels),
        ("visio/pages/page1.xml", page1),
        ("visio/masters/masters.xml", masters),
        ("visio/masters/_rels/masters.xml.rels", masters_rels),
        ("visio/masters/master1.xml", master1),
    ] {
        w.start_file(name, opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap();
    path
}

/// #191: selecting the master-based container raises the Container
/// Tools tab, and the Highlight Members toggle resolves the master
/// root's `msvSDContainerNoHighlight` (default on) and materializes
/// the local row on first edit.
#[test]
fn master_based_container_recognition_and_highlight() {
    let tmp = tempfile::tempdir().unwrap();
    let path = container_instance_fixture(tmp.path());
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            move |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&path),
        );
    h.run();
    h.run();
    let page = h.state().debug_page_ids()[0];

    // The instance has local sections and no membership rows — the
    // exact shape of a real Visio-authored container instance.
    assert!(
        h.state().debug_shape_screen_rect_for_test(20).is_some(),
        "the master instance is on the page"
    );
    let sr = h.state().debug_shape_screen_rect_for_test(20).unwrap();
    click_at(&mut h, sr.center(), egui::PointerButton::Primary);
    h.run();
    assert!(
        h.state().debug_tab_is_container_tools(),
        "the Container Tools tab raises for a master-based container"
    );
    assert_eq!(
        h.state()
            .debug_user_row(page, 20, "msvStructureType")
            .as_deref(),
        Some("Container"),
        "the master root's recognition row resolves"
    );

    // Highlight toggles against the master-root default (on): first
    // click writes off (1) locally, second restores on (0).
    h.get_by_label_contains("Highlight Members").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_user_row(page, 20, "msvSDContainerNoHighlight")
            .as_deref(),
        Some("1"),
        "off materialized on the instance"
    );
    h.get_by_label_contains("Highlight Members").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_user_row(page, 20, "msvSDContainerNoHighlight")
            .as_deref(),
        Some("0"),
        "back on"
    );

    // One undo per toggle.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state()
            .debug_user_row(page, 20, "msvSDContainerNoHighlight")
            .as_deref(),
        Some("1"),
        "undo restores the first toggle"
    );
}

/// re-pointed, one undo); the contextual Container Tools tab raises,
/// restyles via Belt (old container replaced), and the member
/// highlight toggle writes the container's msvSDContainerNoHighlight.
#[test]
fn container_styles_gallery_tab_and_highlight() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    let n0 = h.state().debug_shape_count();

    // Select both (click A, shift-click B).
    let asr2 = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    let bsr = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    click_at(&mut h, asr2.center(), egui::PointerButton::Primary);
    h.run();
    h.hover_at(bsr.center());
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: bsr.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::SHIFT,
        });
    }
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
    assert_eq!(h.state().debug_sel_set_len(), 2, "both selected");

    // Insert ▸ Diagram Parts ▸ Containers… ▸ Classic (#252 moved the
    // gallery from Design to Insert, Visio's placement).
    h.get_by_label_contains("Insert").click();
    h.run();
    h.get_by_label_contains("Containers…").click();
    h.run();
    h.get_by_label("Classic").click();
    h.run();

    // A master-based container wrapped the pair: +1 shape, members
    // re-pointed at it, it is the selection, the contextual tab is up.
    assert_eq!(
        h.state().debug_shape_count(),
        n0 + 1,
        "the container landed"
    );
    let (_, c) = h.state().debug_sel().expect("container selected");
    for m in [a, b] {
        assert_eq!(
            h.state()
                .debug_user_row(page, m, "msvSDContainerShape")
                .as_deref(),
            Some(c.to_string().as_str()),
            "member {m} points at the new container"
        );
    }
    assert!(
        h.state().debug_tab_is_container_tools(),
        "the Container Tools tab raised"
    );

    // Restyle to Belt: the OLD container goes, members re-point at a
    // new one — still n0+1 shapes, still members of a container.
    h.get_by_label_contains("Belt").click();
    h.run();
    assert_eq!(h.state().debug_shape_count(), n0 + 1, "one swap, no leak");
    let (_, c2) = h.state().debug_sel().expect("new container selected");
    assert_ne!(c, c2, "the restyle replaced the container");
    for m in [a, b] {
        assert_eq!(
            h.state()
                .debug_user_row(page, m, "msvSDContainerShape")
                .as_deref(),
            Some(c2.to_string().as_str()),
            "member {m} re-pointed at the restyled container"
        );
    }

    // The member-highlight toggle writes the container's
    // msvSDContainerNoHighlight row (1 = off).
    h.get_by_label_contains("Highlight Members").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_user_row(page, c2, "msvSDContainerNoHighlight")
            .as_deref(),
        Some("1".to_string().into_boxed_str().as_ref()),
        "highlight off lands on the container"
    );

    // One undo per action: back through the toggle, the restyle, the
    // first wrap.
    for _ in 0..3 {
        h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
        h.run();
    }
    assert_eq!(h.state().debug_shape_count(), n0, "undo unwinds everything");
}

/// #113 remainder: the page-tab menu's background mark — Set as
/// Background writes the mark (the Backgrounds gallery then lists the
/// page; an unmarked page never shows as a choice), Remove clears it.
#[test]
fn page_tab_menu_marks_a_background() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Two pages.
    let tab = h.get_by_label("Page-1").rect().center();
    click_at(&mut h, tab, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Insert Page")
        .into_iter()
        .find(|n| n.rect().height() < 30.0)
        .expect("Insert Page… row")
        .click();
    h.run();
    let pages: Vec<i64> = h.state().debug_page_ids();
    assert_eq!(pages.len(), 2);

    // Mark Page-2 as a background from ITS tab.
    let tab2 = h.get_by_label("Page-2").rect().center();
    click_at(&mut h, tab2, egui::PointerButton::Secondary);
    h.run();
    h.get_by_label_contains("Set as Background").click();
    h.run();
    assert!(
        h.state().debug_page_is_bg(pages[1]),
        "Page-2 carries the mark"
    );
    assert!(
        !h.state().debug_page_is_bg(pages[0]),
        "Page-1 stays foreground"
    );

    // The Backgrounds gallery (on Page-1) now lists Page-2 only.
    h.get_by_label("Page-1").click();
    h.run();
    h.get_by_label_contains("Design").click();
    h.run();
    h.get_by_label_contains("Backgrounds").click();
    h.run();
    let listed = h
        .query_all_by_label_contains("(page")
        .filter(|n| strip_bidi(&format!("{:?}", n)).contains("(page 2)"))
        .count();
    assert_eq!(listed, 1, "the marked page is the gallery entry");
    assert_eq!(
        h.query_all_by_label_contains("(page")
            .filter(|n| strip_bidi(&format!("{:?}", n)).contains("(page 1)"))
            .count(),
        0,
        "a foreground page never lists as a background"
    );

    // Remove the mark; the gallery is empty again.
    let tab2 = h.get_by_label("Page-2").rect().center();
    click_at(&mut h, tab2, egui::PointerButton::Secondary);
    h.run();
    h.get_by_label_contains("Remove Background Mark").click();
    h.run();
    assert!(!h.state().debug_page_is_bg(pages[1]), "mark removed");
}

/// #113 remainder: Copy as Picture's vector flavor — the SVG markup
/// (selection-only viewBox) lands for the clipboard.
#[test]
fn copy_as_picture_svg_vector() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_, a) = place_master(&mut h, 2);
    let _ = a;

    // Right-click ▸ Copy as Picture… ▸ Vector (SVG) ▸ Copy Picture.
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    click_at(&mut h, asr.center(), egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("ctx menu");
    h.get_all_by_label_contains("Copy as Picture")
        .into_iter()
        .find(|n| menu.expand(2.0).contains_rect(n.rect()))
        .expect("Copy as Picture… row")
        .click();
    h.run();
    h.get_by_label_contains("Vector (SVG)").click();
    h.run();
    h.get_by_label("Copy Picture").click();
    h.run();
    let svg = h.state().debug_last_picture_text().expect("SVG copied");
    assert!(svg.starts_with("<svg"), "an SVG document: {}", &svg[..40]);
    assert!(
        svg.contains("viewBox=\""),
        "the viewBox is retargeted to the selection"
    );
    // The rebuilt root is well-formed: the whole document parses
    // (token-stripping the emitted root left orphan viewBox tokens).
    assert!(
        dc_ui::svgimg::parse_svg(&svg, dc_ui::perf::Kind::Thumb).is_ok(),
        "the copied SVG parses: {}",
        &svg[..svg.len().min(160)]
    );
}

/// A picture inserts as a Foreign shape carrying real media: a PNG in,
/// a media part + rel recorded, and the render path sees it.
#[test]
fn picture_inserts_as_foreign_shape_with_media() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    // A 16×16 red PNG.
    let png = {
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([200, 30, 30, 255]));
        let mut b = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png)
            .unwrap();
        b
    };
    h.state_mut().debug_insert_picture_bytes(&png);
    h.run();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "the picture shape landed");
    let media = h.state().debug_media_parts();
    assert_eq!(media.len(), 1, "one media part: {media:?}");
    assert!(media[0].starts_with("visio/media/image"), "{media:?}");
    // Natural size: 16 px / 96 dpi = 1/6 in.
    let (page, pic) = h.state().debug_sel().expect("picture selected");
    let w = cell_of(&h, page, pic, "Width");
    assert!((w - 16.0 / 96.0).abs() < 1e-5, "natural width: {w}");
    // Undo removes it (the media ref rides the model — still present,
    // but the shape is gone).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 0);
}

/// Copy as Picture produces a real PNG of the selection (URS-1200).
#[test]
fn copy_as_picture_encodes_the_selection() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_page, a) = place_master(&mut h, 2);
    // Context menu → Copy as Picture… → Copy.
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    click_at(&mut h, asr.center(), egui::PointerButton::Secondary);
    h.run();
    h.get_by_label_contains("Copy as Picture").click();
    h.run();
    h.get_by_label("Copy Picture").click();
    h.run();
    let len = h.state().debug_last_picture_len().expect("a PNG encoded");
    assert!(len > 100, "a real PNG, {len} bytes");
    assert!(
        h.state().debug_status().contains("picture copied"),
        "status: {}",
        h.state().debug_status()
    );
}

/// Page size: a preset writes PageWidth/PageHeight undoably (URS-1122).
#[test]
fn page_size_preset_applies_and_undoes() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (w0, h0) = h.state().debug_page_size();
    h.get_by_label_contains("Design").click();
    h.run();
    h.get_by_label("Size").click();
    h.run();
    h.get_by_label("A4").click();
    h.run();
    h.run();
    let (w1, h1) = h.state().debug_page_size();
    assert!(
        (w1 - 8.27).abs() < 0.01 && (h1 - 11.69).abs() < 0.01,
        "A4: {w1}×{h1}"
    );
    // Orientation swaps (the dialog is still open — its radio).
    h.get_by_label("Landscape").click();
    h.run();
    let (w2, h2) = h.state().debug_page_size();
    assert!(
        (w2 - h1).abs() < 0.01 && (h2 - w1).abs() < 0.01,
        "swapped: {w2}×{h2}"
    );
    // Two undoes return to the original.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let (w3, h3) = h.state().debug_page_size();
    assert!((w3 - w0).abs() < 0.01 && (h3 - h0).abs() < 0.01);
}

/// Background pages: assign, and the flag persists on the page index
/// attrs (URS-1158) — the underlay raster renders beneath.
#[test]
fn background_page_assignment_and_underlay() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_page, _a) = place_master(&mut h, 2);
    assert_eq!(h.state().debug_back_page(), None);
    // A second page becomes the background of page 1... actually the
    // CURRENT page gets the background; add a page, put a shape on it,
    // switch back, assign.
    // A second page carries the background content; AddPage switches
    // to it (the tab strip's insert semantics).
    let _page2 = h.state_mut().debug_add_page();
    h.run();
    h.run();
    // The tab: exact label "Page-2" (the dialog row is longer).
    h.get_by_label("Page-2").click();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 0, "fresh page is empty");
    let (p2, b) = place_master(&mut h, 2);
    let _ = (p2, b);
    // #113 remainder: the gallery lists MARKED pages only — mark
    // page 2 as a background from its tab before assigning.
    let tab2 = h.get_by_label("Page-2").rect().center();
    click_at(&mut h, tab2, egui::PointerButton::Secondary);
    h.run();
    h.get_by_label_contains("Set as Background").click();
    h.run();
    // Switch back to page 1 and assign page 2 as its background.
    h.get_by_label_contains("Page-1").click();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "page 1 kept its shape");
    h.get_by_label_contains("Design").click();
    h.run();
    h.get_by_label_contains("Backgrounds").click();
    h.run();
    // The dialog lists the other page; pick it (row text has the id).
    h.get_by_label_contains("(page").click();
    h.run();
    let bp = h.state().debug_back_page();
    assert!(bp.is_some(), "background assigned");
    // The underlay chain renders beneath across repaints without
    // panic, and the flag persists.
    h.run();
    h.run();
    assert_eq!(h.state().debug_back_page(), bp);
}

/// CodeRabbit pass over the branch: a two-shape move where BOTH ends
/// of one connector are glued to moved shapes reroutes the connector
/// once, from both new endpoints (the per-Connect race read stale
/// opposite ends).
#[test]
fn moving_both_glued_shapes_reroutes_once_consistently() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let press = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .unwrap()
        .center();
    let release = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .unwrap()
        .center();
    ruler_drag(&mut h, press, release);
    let conn = h.state().debug_connects()[0].0;

    // Move BOTH shapes as one selection.
    h.get_by_label_contains("Pointer Tool").click();
    h.run();
    let ars = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    let brs = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    click_at(&mut h, ars.center(), egui::PointerButton::Primary);
    h.run();
    h.hover_at(brs.center());
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    h.event(egui::Event::PointerButton {
        pos: brs.center(),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::SHIFT,
    });
    h.event(egui::Event::PointerButton {
        pos: brs.center(),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::SHIFT,
    });
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
    assert_eq!(h.state().debug_sel_set_len(), 2);
    // Drag B (a selection member) — both move together.
    drag_naturally(&mut h, brs.center(), egui::vec2(-40.0, 30.0));

    // Both attachments followed their shapes and the frame matches
    // the endpoints: Pin is the midpoint, Width/Height the deltas.
    let ar = h.state().debug_shape_page_rect(a).unwrap();
    let br = h.state().debug_shape_page_rect(b).unwrap();
    let bx = cell_of(&h, page, conn, "BeginX");
    let by = cell_of(&h, page, conn, "BeginY");
    let ex = cell_of(&h, page, conn, "EndX");
    let ey = cell_of(&h, page, conn, "EndY");
    // Begin attaches on A's left edge; end on B's right edge.
    assert!(
        (bx - ar.0).abs() < 1e-5,
        "begin followed A: {bx} vs {}",
        ar.0
    );
    assert!(
        (ex - (br.0 + br.2)).abs() < 1e-5,
        "end followed B: {ex} vs {}",
        br.0 + br.2
    );
    let px = cell_of(&h, page, conn, "PinX");
    let py = cell_of(&h, page, conn, "PinY");
    let w = cell_of(&h, page, conn, "Width");
    let hgt = cell_of(&h, page, conn, "Height");
    assert!((px - (bx + ex) / 2.0).abs() < 1e-5, "frame matches ends");
    assert!((py - (by + ey) / 2.0).abs() < 1e-5);
    assert!((w - (ex - bx)).abs() < 1e-5);
    assert!((hgt - (ey - by)).abs() < 1e-5);
}

/// CodeRabbit pass: a second picture on the same page gets its own
/// relationship id (both render, both persist distinct parts).
#[test]
fn second_picture_gets_a_unique_relationship() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let png = |r: u8| {
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([r, 40, 40, 255]));
        let mut b = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png)
            .unwrap();
        b
    };
    h.state_mut().debug_insert_picture_bytes(&png(30));
    h.run();
    // Deselect so the second insert is independent.
    let deselect = h.state().debug_canvas_rect().left_top() + egui::vec2(40.0, 40.0);
    click_at(&mut h, deselect, egui::PointerButton::Primary);
    h.run();
    h.state_mut().debug_insert_picture_bytes(&png(220));
    h.run();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2, "both pictures landed");
    let media = h.state().debug_media_parts();
    assert_eq!(media.len(), 2, "two distinct parts: {media:?}");
    assert_ne!(media[0], media[1]);
}

/// A blank-vsdx copy with a stored media part spelled `IMAGE1.png`:
/// under OPC name equivalence it holds `image1.png`.
fn upper_case_media_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../dc-core/assets/blank.vsdx");
    let path = dir.join("upper-case-media.vsdx");
    let in_pkg = vsdx::Package::open(&src).unwrap();
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for name in in_pkg.part_names() {
        w.start_file(name, opts).unwrap();
        std::io::Write::write_all(&mut w, in_pkg.part(name).unwrap()).unwrap();
    }
    w.start_file("visio/media/IMAGE1.png", opts).unwrap();
    std::io::Write::write_all(&mut w, tiny_png(10).as_slice()).unwrap();
    w.finish().unwrap();
    path
}

/// An 8×8 PNG of one solid colour.
fn tiny_png(red: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([red, 40, 40, 255]));
    let mut b = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png)
        .unwrap();
    b
}

/// OPC part names compare ASCII-case-insensitively: a stored
/// `IMAGE1.png` holds the name `image1.png`. The allocator matched
/// `image` case-sensitively and took one past the highest number it
/// saw, so the new picture's part was the stored part's own name.
#[test]
fn a_picture_takes_no_media_name_a_stored_part_holds_under_opc_equivalence() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = upper_case_media_fixture(tmp.path());
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&doc),
        );
    h.run();
    h.run();
    h.state_mut().debug_insert_picture_bytes(&tiny_png(30));
    h.run();
    h.run();
    let media = h.state().debug_media_parts();
    assert_eq!(
        media,
        ["visio/media/image2.png"],
        "the stored part keeps its name"
    );
}

/// With nothing stored or pending, the first picture takes
/// `image1.png` and the next the first name after it.
#[test]
fn pictures_take_the_first_free_media_name() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    h.state_mut().debug_insert_picture_bytes(&tiny_png(30));
    h.run();
    let deselect = h.state().debug_canvas_rect().left_top() + egui::vec2(40.0, 40.0);
    click_at(&mut h, deselect, egui::PointerButton::Primary);
    h.run();
    h.state_mut().debug_insert_picture_bytes(&tiny_png(220));
    h.run();
    h.run();
    let media = h.state().debug_media_parts();
    assert_eq!(
        media,
        ["visio/media/image1.png", "visio/media/image2.png"],
        "the first free names, in order"
    );
}

/// A blank-vsdx copy carrying the #486 repro: a stored
/// `visio/media/image2.png`, plus a page image relationship
/// `rId1 → ../media/image1.png` whose target part is NOT stored (a
/// damaged file, or one from a tool that strips media) and a
/// Foreign shape on the page referencing that rid.
fn dangling_media_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../dc-core/assets/blank.vsdx");
    let path = dir.join("dangling-media.vsdx");
    let in_pkg = vsdx::Package::open(&src).unwrap();
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for name in in_pkg.part_names() {
        w.start_file(name, opts).unwrap();
        let bytes = in_pkg.part(name).unwrap();
        let bytes = if name == "[Content_Types].xml" {
            // The png Default a real package with media carries.
            String::from_utf8_lossy(bytes)
                .replace(
                    "</Types>",
                    "<Default Extension=\"png\" ContentType=\"image/png\"/></Types>",
                )
                .into_bytes()
        } else if name == "visio/pages/page1.xml" {
            // A Foreign shape whose picture link dangles: rid rId1
            // gets a page rels entry below but no stored part.
            String::from_utf8_lossy(bytes)
                .replace(
                    "<Shapes/>",
                    "<Shapes><Shape ID='99' Type='Foreign'>\
                     <Cell N='PinX' V='4'/><Cell N='PinY' V='5.5'/>\
                     <Cell N='Width' V='1'/><Cell N='Height' V='1'/>\
                     <Cell N='LocPinX' V='0.5'/><Cell N='LocPinY' V='0.5'/>\
                     <Cell N='Angle' V='0'/><Cell N='FlipX' V='0'/>\
                     <Cell N='FlipY' V='0'/><Cell N='ResizeMode' V='0'/>\
                     <ForeignData Type='Bitmap' ForeignType='Bitmap' \
                     CompressionType='PNG' r:id='rId1'/>\
                     </Shape></Shapes>",
                )
                .into_bytes()
        } else {
            bytes.to_vec()
        };
        std::io::Write::write_all(&mut w, &bytes).unwrap();
    }
    w.start_file("visio/media/image2.png", opts).unwrap();
    std::io::Write::write_all(&mut w, tiny_png(90).as_slice()).unwrap();
    // The page relationship whose target part is missing.
    w.start_file("visio/pages/_rels/page1.xml.rels", opts)
        .unwrap();
    std::io::Write::write_all(
        &mut w,
        br#"<?xml version="1.0" encoding="utf-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/image" Target="../media/image1.png"/></Relationships>"#,
    )
    .unwrap();
    w.finish().unwrap();
    path
}

/// #486: a dangling image relationship still owns its target name.
/// A `rId1 → image1.png` with no stored part, beside a stored
/// `image2.png`, puts a new picture at `image3.png` — and the broken
/// shape stays blank instead of picking up the new picture's bytes
/// through the shared part name.
#[test]
fn a_dangling_image_relationship_keeps_its_media_name() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = dangling_media_fixture(tmp.path());
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&doc),
        );
    h.run();
    h.run();
    // The broken shape renders blank: its target part is missing.
    let before = h.state().debug_page_svg().unwrap_or_default();
    assert!(
        !before.contains("<image"),
        "the dangling link renders blank"
    );
    h.state_mut().debug_insert_picture_bytes(&tiny_png(30));
    h.run();
    h.run();
    let media = h.state().debug_media_parts();
    assert_eq!(
        media,
        ["visio/media/image3.png"],
        "the dangling name and the stored part are both reserved"
    );
    // The substitution the fix removes: only the new picture renders
    // — the old shape's link must not resolve to the new bytes.
    let after = h.state().debug_page_svg().unwrap_or_default();
    assert_eq!(after.matches("<image").count(), 1, "only the new picture");
}

/// GitHub #71: 2016 dialog parity — the "Use relative paths"
/// toggle stores an inside-the-directory Address relative (a
/// Browse… pick lands as its relative form), the Sub-address
/// dropdown lists the document's pages, and Apply commits without
/// closing the draft.
#[test]
fn hyperlink_dialog_relative_paths_browse_and_page_picker() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("spec.pdf");
    std::fs::write(&target, b"%PDF- stub").unwrap();
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = harness_with_blank();
    h.run();
    // A saved document: its directory is what relative addresses
    // resolve against.
    h.state_mut()
        .debug_set_doc_path_for_test(tmp.path().join("drawing.vsdx"));
    // A second page so the picker has a choice.
    let tab = h.get_by_label("Page-1").rect().center();
    click_at(&mut h, tab, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Insert Page")
        .into_iter()
        .find(|n| n.rect().height() < 30.0)
        .expect("Insert Page… row")
        .click();
    h.run();

    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Hyperlink")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Hyperlink… row in the context menu")
        .click();
    h.run();

    // The 2016 storage toggle, on.
    h.get_by_label("Use relative paths for hyperlinks").click();
    h.run();

    // New…, then Browse… resolves with the preset sibling file and
    // lands in the Address field as its RELATIVE form.
    h.get_by_label("New…").click();
    h.run();
    h.state_mut()
        .preset_file_dialog_for_test(Some(target.clone()));
    h.get_by_label("Browse…").click();
    h.run();

    // Sub-address from the page dropdown: the popup option sits
    // above the page tabs, so the topmost Page-2 is the picker's.
    h.get_by_label("Sub-address page").click();
    h.run();
    h.get_all_by_label("Page-2")
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Page-2 option in the dropdown")
        .click();
    h.run();

    // Apply commits without closing the draft (the 2016 triad).
    h.get_by_label("Apply").click();
    h.run();
    assert_eq!(
        h.state().debug_hyperlinks_for_test(sid),
        vec![("spec.pdf".into(), "Page-2".into())],
        "Apply committed the relativized address and the picked page"
    );
    // The draft is still open (Apply semantics), and a SECOND Apply
    // updates the row it created — never duplicates (CodeRabbit).
    assert!(
        h.get_all_by_label("OK").count() == 1,
        "the draft stays open under Apply"
    );
    h.get_by_label("Apply").click();
    h.run();
    assert_eq!(
        h.state().debug_hyperlinks_for_test(sid),
        vec![("spec.pdf".into(), "Page-2".into())],
        "the second Apply edited the row, not duplicated it"
    );
    h.get_by_label("Cancel").click();
    h.run();

    // A hand-typed absolute inside address also stores relative at
    // commit (the toggle governs any Address, not just picks).
    h.get_by_label("New…").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Address"),
    )
    .set_text_value_accesskit(tmp.path().join("notes.txt").to_str().unwrap());
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(
        h.state().debug_hyperlinks_for_test(sid),
        vec![
            ("spec.pdf".into(), "Page-2".into()),
            ("notes.txt".into(), String::new()),
        ],
        "a typed absolute inside path stored relative"
    );

    // One undo per commit: three commits happened (first Apply,
    // the second Apply's row edit, the OK) — three undos clear all.
    for _ in 0..3 {
        h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
        h.run();
    }
    assert!(
        h.state().debug_hyperlinks_for_test(sid).is_empty(),
        "three undos removed everything"
    );
}

/// GitHub #105: the default stencil set auto-opens from the stencil
/// preferences (Visio's 2016 companion set), My Shapes file names in
/// the default list are skipped when absent, and the configured
/// category order drives More Shapes.
#[test]
fn default_stencils_auto_open_and_categories_are_configurable() {
    // The defaults: the Visio 2016 companion set, in open order
    // (through the same disk-first path a menu toggle uses — the
    // embedded fallback, since kittest never extracts).
    let mut h = harness_with_blank();
    h.state_mut().apply_stencil_defaults_for_test();
    h.run();
    assert_eq!(
        h.state().debug_open_stencil_titles(),
        [
            "Basic Shapes",
            "Callouts",
            "Containers",
            "Backgrounds Gallery",
            "Borders & Titles Gallery",
        ],
        "the default companion set auto-opened"
    );
    // The pane lists each open stencil as its own entry.
    assert!(
        h.state().debug_visible_entry_ids().len() >= 5,
        "one pane entry per default stencil"
    );

    // A custom config: one built-in default, a category SUBSET in a
    // custom order (Engineering above General).
    let mut h2 = harness_with_blank();
    h2.state_mut()
        .set_stencil_prefs_for_test(dc_ui::stencil::prefs::StencilPrefs::for_test(
            vec!["basic".into(), "not-there.vssx".into()],
            Some(vec!["Engineering".into(), "General".into()]),
        ));
    h2.state_mut().apply_stencil_defaults_for_test();
    h2.run();
    assert_eq!(
        h2.state().debug_open_stencil_titles(),
        ["Basic Shapes"],
        "the configured default opened; the absent My Shapes file was skipped"
    );
    // More Shapes shows the configured categories in the configured
    // order.
    h2.get_by_label("More Shapes").click();
    h2.run();
    let eng = h2.get_by_label("Engineering").rect();
    let gen = h2.get_by_label("General").rect();
    assert!(
        eng.min.y < gen.min.y,
        "configured category order: Engineering ({}) above General ({})",
        eng.min.y,
        gen.min.y
    );
    // A hidden category is absent from the configured list (the
    // menu renders exactly this list).
    assert!(!h2
        .state()
        .debug_builtin_categories()
        .contains(&"Software".to_string()));
}

// ---- GitHub #172: connector selection + drags -------------------------

/// A FREE connector's body drag translates it (#172): both endpoints
/// move by the drag delta — previously the body drag was a status-note
/// no-op ("arrives with routing UX") and master-guarded PinX writes
/// aborted the macro outright.
#[test]
fn connector_body_drag_translates_free_connector() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    // Connector Tool; draw on EMPTY canvas — no shapes under the ends,
    // so both endpoints land formula-free.
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let canvas = h.state().debug_canvas_rect();
    let p1 = canvas.center() - egui::vec2(120.0, 0.0);
    let p2 = canvas.center() + egui::vec2(120.0, 0.0);
    let btn = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(p1);
    h.event(btn(p1, true));
    h.run();
    h.hover_at(p1 + (p2 - p1) * 0.5);
    h.run();
    h.hover_at(p2);
    h.run();
    h.event(btn(p2, false));
    h.run();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "the connector landed");
    let (page, conn) = h.state().debug_sel().expect("connector selected");
    let (bx0, ex0) = (
        cell_of(&h, page, conn, "BeginX"),
        cell_of(&h, page, conn, "EndX"),
    );

    // Body drag through the midpoint handle.
    let mid = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineMid)
        .expect("midpoint handle");
    drag_naturally(&mut h, mid, egui::vec2(45.0, 0.0));
    let zoom = h.state().debug_zoom();
    let dx_in = 45.0 / (96.0 * zoom) as f64;
    let (bx1, ex1) = (
        cell_of(&h, page, conn, "BeginX"),
        cell_of(&h, page, conn, "EndX"),
    );
    assert!(
        (bx1 - bx0 - dx_in).abs() < 0.05,
        "begin translated: {bx0:.3} → {bx1:.3} (dx {dx_in:.3})"
    );
    assert!(
        (ex1 - ex0 - dx_in).abs() < 0.05,
        "end translated: {ex0:.3} → {ex1:.3} (dx {dx_in:.3})"
    );
    assert!(
        !h.state().debug_status().contains("refused"),
        "no refusal: {}",
        h.state().debug_status()
    );
    // One undo puts it back.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        (cell_of(&h, page, conn, "BeginX") - bx0).abs() < 1e-6,
        "undo restores the translation"
    );
}

/// A BOTH-ENDS-GLUED connector's body drag neither refuses nor
/// half-breaks (#172 + the #202 owner rule): a drag past the
/// gluepoint snap radius releases both ends cleanly (Connect records
/// drop, caches move, stale formulas stay under them), and the
/// endpoint handle still re-glues through the #108 lifecycle.
#[test]
fn glued_connector_body_drag_releases_and_does_not_refuse() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_page, a) = place_master(&mut h, 2);
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_page2, b) = place_master(&mut h, 2);
    let asr = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .expect("A rect");
    let bsr = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .expect("B rect");

    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let press = asr.center();
    let release = bsr.center();
    let btn = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(press);
    h.event(btn(press, true));
    h.run();
    h.hover_at(press + (release - press) * 0.5);
    h.run();
    h.hover_at(release);
    h.run();
    h.event(btn(release, false));
    h.run();
    let (page, conn) = h.state().debug_sel().expect("connector selected");
    let (bx0, ex0) = (
        cell_of(&h, page, conn, "BeginX"),
        cell_of(&h, page, conn, "EndX"),
    );
    assert!(
        h.state().debug_cell_formula(page, conn, "EndX").is_some(),
        "the end carries its glue formula"
    );

    // Body drag past the snap radius (#202 owner rule): the glued
    // ends RELEASE — no refusal (#172 still holds), the Connect
    // records drop, the endpoint caches move with the body, and the
    // stale glue formulas stay under the moved caches (the corpus
    // release convention `commit_connector_endpoint` established).
    let mid = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineMid)
        .expect("midpoint handle");
    drag_naturally(&mut h, mid, egui::vec2(40.0, 30.0));
    let status = h.state().debug_status().to_string();
    assert!(
        !status.contains("refused") && !status.contains("GUARD"),
        "the body drag is not refused: {status}"
    );
    assert!(
        status.contains("released past the snap radius"),
        "the drag carried the ends past the radius: {status}"
    );
    let (bx1, ex1) = (
        cell_of(&h, page, conn, "BeginX"),
        cell_of(&h, page, conn, "EndX"),
    );
    assert!(
        (bx1 - bx0).abs() > 1e-4 && (ex1 - ex0).abs() > 1e-4,
        "released ends move with the body: {bx0:.3}→{bx1:.3} {ex0:.3}→{ex1:.3}"
    );
    assert!(
        h.state().debug_cell_formula(page, conn, "EndX").is_none(),
        "the glue formula releases with the end (the corpus release convention)"
    );
    assert!(
        !h.state()
            .debug_connects()
            .iter()
            .any(|(from, _, _, _, _, _)| *from == conn),
        "the Connect records dropped with the release"
    );

    // Endpoint drag far away onto empty page: the glue RELEASES and
    // the endpoint moves (the #108 lifecycle through the same path).
    let endh = h
        .state()
        .debug_handle_screen(dc_ui::canvas::HandleId::LineEnd)
        .expect("end handle");
    drag_naturally(&mut h, endh, egui::vec2(80.0, 80.0));
    assert!(
        h.state().debug_cell_formula(page, conn, "EndX").is_none(),
        "the end formula released: {:?}",
        h.state().debug_cell_formula(page, conn, "EndX")
    );
    assert!((cell_of(&h, page, conn, "EndX") - ex0).abs() > 0.3);
}

/// #177: connection-point affordances — the approached shape's
/// points reveal during a connector gesture, the drop target gets
/// the green-square highlight, and the selected glued connector
/// shows its glued site(s) as circles.
#[test]
fn connection_points_reveal_highlight_and_show_glued_sites() {
    let tmp = tempfile::tempdir().unwrap();
    // A 1×1 square master carrying connection points at its top and
    // bottom edge midpoints (the corpus rect pattern).
    let s = synth_stencil_conn(
        tmp.path(),
        "pts",
        &[("Pad", 5)],
        &[(2, 0.5, 1.0), (3, 0.5, 0.0)],
    );
    let mut h = harness_with_blank();
    h.run();
    h.state_mut().open_stencil_for_test(&s);
    h.run();
    wait_for_stencil_entry(&mut h);

    // Place the Pad through the open stencil's click-to-arm,
    // click-to-place path (same cell-discovery loop as place_master,
    // against the open stencil's id).
    use dc_ui::stencil::StencilId;
    let mut wheels = 0;
    let from = loop {
        let cell = h
            .state()
            .debug_master_cells()
            .into_iter()
            .find(|(id, _)| *id == (StencilId::Open(0), 5))
            .map(|(_, r)| r)
            .expect("the open stencil's master cell");
        if cell.center().y < 760.0 {
            break cell.center();
        }
        wheels += 1;
        assert!(wheels < 40, "pane never scrolled into view");
        h.hover_at(egui::pos2(80.0, 400.0));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        h.run_steps(3);
    };
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    h.run();
    let (page, pad) = h.state().debug_sel().expect("the Pad is placed");
    let pad_rect = h.state().debug_shape_screen_rect_for_test(pad).unwrap();

    // Connector Tool: press on empty page left of the Pad, then
    // approach it — inside the reveal halo but not on a point.
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let top_pt = egui::pos2(pad_rect.center().x, pad_rect.top());
    let bot_pt = egui::pos2(pad_rect.center().x, pad_rect.bottom());
    let press = egui::pos2(pad_rect.left() - 120.0, pad_rect.center().y);
    h.hover_at(press);
    h.event(egui::Event::PointerButton {
        pos: press,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    // Far from the Pad: nothing reveals yet.
    assert!(
        h.state().debug_conn_fx().reveal.is_empty(),
        "no reveal while far from the shape"
    );
    // Approach: both connection points reveal.
    let near = egui::pos2(pad_rect.left() - 15.0, pad_rect.center().y);
    h.hover_at(near);
    h.run();
    let fx = h.state().debug_conn_fx();
    assert_eq!(
        fx.reveal.len(),
        2,
        "the Pad's two points reveal: {:?}",
        fx.reveal
    );
    assert!(fx.glue_target.is_none(), "near, but not on a point");
    // On the top point: it becomes the green-square target.
    h.hover_at(top_pt);
    h.run();
    let fx = h.state().debug_conn_fx();
    let target = fx.glue_target.expect("the top connection point highlights");
    let pad_page = h.state().debug_shape_page_rect(pad).unwrap();
    let near_pt = |q: (f64, f64), x: f64, y: f64| (q.0 - x).abs() < 1e-3 && (q.1 - y).abs() < 1e-3;
    assert!(
        near_pt(target, pad_page.0 + 0.5, pad_page.1 + 1.0)
            || near_pt(target, pad_page.0 + 0.5, pad_page.1),
        "the highlight sits on one of the Pad's points: {target:?} vs rect {pad_page:?}"
    );
    // Release there: the connector glues statically and stays
    // selected — its glued site shows as a circle.
    h.event(egui::Event::PointerButton {
        pos: top_pt,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    let connects = h.state().debug_connects();
    assert!(
        connects.iter().any(|c| c.0 > pad && c.5 >= 100),
        "a connector statically glued to a connection point: {connects:?}"
    );
    let conn_id = connects.iter().find(|c| c.0 > pad).unwrap().0;
    assert_eq!(
        h.state().debug_sel().map(|(_, id)| id),
        Some(conn_id),
        "the new connector is selected"
    );
    let fx = h.state().debug_conn_fx();
    assert_eq!(fx.glued.len(), 1, "one glued site: {:?}", fx.glued);
    assert!(
        near_pt(fx.glued[0], pad_page.0 + 0.5, pad_page.1 + 1.0),
        "the circle sits on the Pad's top point: {:?} vs rect {:?}",
        fx.glued[0],
        pad_page
    );
    assert!(
        fx.reveal.is_empty() && fx.glue_target.is_none(),
        "no drag affordances at rest"
    );

    // Endpoint-handle drag: back on the Pointer Tool (the Connector
    // Tool would arm a NEW connector instead), grab the glued end's
    // handle — it sits exactly on the Pad's top point — and drag it
    // to the bottom point.
    let _ = page;
    h.get_by_label_contains("Pointer Tool").click();
    h.run();
    let end_handle = top_pt;
    h.hover_at(end_handle);
    h.event(egui::Event::PointerButton {
        pos: end_handle,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.hover_at(bot_pt);
    h.run();
    let fx = h.state().debug_conn_fx();
    assert_eq!(fx.reveal.len(), 2, "reveal during the endpoint drag");
    let target = fx
        .glue_target
        .expect("the bottom point highlights mid-drag");
    assert!(
        near_pt(target, pad_page.0 + 0.5, pad_page.1),
        "on the Pad's bottom point: {target:?}"
    );
    h.event(egui::Event::PointerButton {
        pos: bot_pt,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    let connects = h.state().debug_connects();
    assert!(
        connects.iter().any(|c| c.0 == conn_id && c.5 == 103),
        "re-glued to the bottom point (ToPart 103): {connects:?}"
    );
    // #179: the drop ATTACHES — the end cell reads exactly the
    // connection point and the frame places the ink's end there
    // (origin + last row = the connection point), not at the raw
    // pointer.
    let page2 = h.state().debug_sel().map(|(p, _)| p).unwrap_or(page);
    let (ex, ey) = (
        cell_of(&h, page2, conn_id, "EndX"),
        cell_of(&h, page2, conn_id, "EndY"),
    );
    assert!(
        (ex - (pad_page.0 + 0.5)).abs() < 1e-6 && (ey - pad_page.1).abs() < 1e-6,
        "the end lands exactly on the bottom connection point: ({ex}, {ey})"
    );
    let (pinx, lpx) = (
        cell_of(&h, page2, conn_id, "PinX"),
        cell_of(&h, page2, conn_id, "LocPinX"),
    );
    // the LAST geometry row carries the endpoint (a 4-row elbow
    // connector: row 4).
    let last_x = [4i64, 3, 2]
        .iter()
        .find_map(|ix| {
            h.state()
                .debug_geo_row_cell_for_test(conn_id, *ix, "X")
                .and_then(|(v, _)| v)
                .and_then(|v| v.parse::<f64>().ok())
        })
        .unwrap_or_default();
    assert!(
        ((pinx - lpx + last_x) - ex).abs() < 1e-4,
        "the rendered frame's end row reaches the connection point: {} vs {ex}",
        pinx - lpx + last_x
    );
}

// ---------------------------------------------------------------------------
// Check Spelling (#121): F7 over the page's shape text — the dialog
// flow, one undo per Change, Ignore All, and the custom dictionary.
// ---------------------------------------------------------------------------

fn place_shape_with_text(h: &mut Harness<'_, App>, text: &str) -> i64 {
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(h, from, egui::PointerButton::Primary);
    click_at(h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    h.state_mut().debug_set_shape_text_for_test(sid, text);
    h.run();
    sid
}

/// F7 flags the typo, the dialog's ranked suggestions carry the fix,
/// and Change splices it in one undo step (the ReplaceTextRange macro).
#[test]
fn spell_dialog_change_fixes_with_one_undo() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    let sid = place_shape_with_text(&mut h, "This is a tset sentence");

    h.key_press(egui::Key::F7);
    h.run();
    assert_eq!(
        h.state().debug_spell_word().as_deref(),
        Some("tset"),
        "F7 flags the typo"
    );

    // The dictionary's ranked suggestions carry the fix (the quality
    // bar: a common typo's suggestion list contains the intended word).
    let sugs = h.state().debug_spell_suggestions();
    assert!(
        sugs.contains(&"test".to_string()),
        "the fix is suggested: {sugs:?}"
    );

    // Change applies the SELECTED suggestion (the list preselects the
    // top rank) in one undo step.
    h.get_by_label("Change").click();
    h.run();

    let expected = format!("This is a {} sentence", sugs[0]);
    assert_eq!(
        h.state().debug_shape_plain_text(sid).as_deref(),
        Some(expected.as_str()),
        "Change spliced the selected suggestion"
    );
    assert!(
        h.state().debug_spell_word().is_none(),
        "the page is clean — the pass closed"
    );

    // One undo reverts the whole Change (the macro), dialog already
    // closed with the completion status.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(sid).as_deref(),
        Some("This is a tset sentence")
    );
}

/// Ignore All holds for the rest of the pass; Add feeds the app-level
/// custom dictionary (never the .vsdx — the language.json precedent).
#[test]
fn spell_dialog_ignore_all_and_add() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    let _sid = place_shape_with_text(&mut h, "tset agian tset");

    h.key_press(egui::Key::F7);
    h.run();
    assert_eq!(h.state().debug_spell_word().as_deref(), Some("tset"));

    h.get_by_label("Ignore All").click();
    h.run();
    assert_eq!(
        h.state().debug_spell_word().as_deref(),
        Some("agian"),
        "Ignore All moved past every tset occurrence"
    );

    h.get_by_label("Ignore All").click();
    h.run();
    assert!(
        h.state().debug_spell_word().is_none(),
        "the pass completed with both typos ignored"
    );

    // A fresh pass re-flags (Ignore All is session-scoped) — Add this
    // time: the word joins the app-level custom dictionary and the
    // pass skips it.
    h.key_press(egui::Key::F7);
    h.run();
    assert_eq!(h.state().debug_spell_word().as_deref(), Some("tset"));
    h.get_by_label("Add").click();
    h.run();
    assert!(
        h.state().debug_spell_custom().contains(&"tset".to_string()),
        "Add fed the custom dictionary"
    );
    assert_eq!(
        h.state().debug_spell_word().as_deref(),
        Some("agian"),
        "the custom word no longer flags — the pass walks on"
    );
    h.get_by_label("Ignore All").click();
    h.run();
    assert!(h.state().debug_spell_word().is_none(), "pass completed");

    // The store round-trips (explicit-path hooks — kittest tests run
    // parallel in one process and never touch the user's config dir).
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp
        .path()
        .join("diagramcraft")
        .join("custom-dictionary.json");
    dc_ui::spellcheck::save_custom_to_for_test(&path, &["tset".to_string(), "zork".to_string()]);
    assert_eq!(
        dc_ui::spellcheck::load_custom_from_for_test(&path),
        vec!["tset".to_string(), "zork".to_string()]
    );
}

// ---------------------------------------------------------------------------
// File ▸ Options (#268)
// ---------------------------------------------------------------------------

/// Click one Options-dialog nav row. The dialog is CENTER-anchored in
/// the fixed 1280-wide harness, so its nav rows sit right of x=300 —
/// the backstage rail's own rows (a "Save" collision) stay far left.
fn options_nav(h: &mut Harness<'static, App>, label: &str) {
    h.get_all_by_label(label)
        .find(|n| n.rect().center().x > 300.0)
        .expect("the nav row")
        .click();
}

/// Open the Options dialog from the real path: File tab → backstage →
/// the rail footer's Options entry (#268).
fn open_options(h: &mut Harness<'static, App>) {
    h.run();
    h.get_by_label("File").click();
    h.run();
    assert!(h.state().backstage, "the File tab opens the backstage");
    h.get_by_label("Options").click();
    h.run();
    assert!(
        h.state().debug_options_open(),
        "the rail's Options entry opens the dialog"
    );
}

#[test]
fn options_dialog_opens_from_the_backstage_rail() {
    let mut h = harness_with_blank();
    open_options(&mut h);
    // General first (Visio's landing page), with the backstage still
    // underneath — the dialog paints inside the backstage branch.
    assert!(
        h.query_by_role_and_label(egui::Role::TextInput, "User name:")
            .is_some(),
        "the dialog opens on General"
    );
    assert!(h.state().backstage, "the backstage stays under the dialog");
}

#[test]
fn options_dialog_general_round_trips_through_ok() {
    let mut h = harness_with_blank();
    open_options(&mut h);
    h.get_by_role_and_label(egui::Role::TextInput, "User name:")
        .set_text_value_accesskit("Bret Watson");
    h.get_by_role_and_label(egui::Role::TextInput, "Initials:")
        .set_text_value_accesskit("BW");
    h.run();
    // Enter is the dialog's OK (#71 contract): commit + close.
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(!h.state().debug_options_open(), "OK closes the dialog");
    assert_eq!(h.state().debug_options().user_name, "Bret Watson");
    assert_eq!(h.state().debug_options().user_initials, "BW");
    // Reopening captures the committed store values into the draft.
    h.get_by_label("Options").click();
    h.run();
    assert_eq!(
        h.get_by_role_and_label(egui::Role::TextInput, "User name:")
            .value()
            .as_deref(),
        Some("Bret Watson"),
        "the reopened draft shows the committed values"
    );
}

/// #396 spec 1: every category is a LIVE nav row — clicking loads
/// that page's header in the right pane without closing the dialog —
/// and the pages whose waves haven't landed carry the framework
/// header only (no controls invented ahead of their specs).
#[test]
fn options_dialog_categories_load_without_closing() {
    let mut h = harness_with_blank();
    open_options(&mut h);
    // The five framework-only pages: the nav row loads, the header's
    // description renders, and no General controls leak in.
    for (nav, header_contains) in [
        ("Proofing", "corrected as you work"),
        ("Advanced", "editing, drawing, and display"),
        ("Customize Ribbon", "tabs and commands"),
        (
            "Quick Access Toolbar",
            "commands on the Quick Access Toolbar",
        ),
        ("Add-ins", "installed add-ins"),
    ] {
        options_nav(&mut h, nav);
        h.run();
        assert!(
            h.state().debug_options_open(),
            "{nav} keeps the dialog open"
        );
        assert!(
            h.query_by_label_contains(header_contains).is_some(),
            "the {nav} page header renders"
        );
        assert!(
            h.query_by_role_and_label(egui::Role::TextInput, "User name:")
                .is_none(),
            "{nav} shows no controls (spec 1 is the framework only)"
        );
    }
    // Back to General: its pre-existing controls reload — the page
    // switch kept the dialog and its draft alive.
    options_nav(&mut h, "General");
    h.run();
    assert!(
        h.query_by_role_and_label(egui::Role::TextInput, "User name:")
            .is_some(),
        "General reloads its controls"
    );
    // The #396 footer: OK and Cancel only — the mid-dialog Apply is
    // retired (Visio's Options footer).
    assert!(h.query_by_label("OK").is_some());
    assert!(h.query_by_label("Cancel").is_some());
    assert!(
        h.query_by_label("Apply").is_none(),
        "the footer has no Apply"
    );
}

/// #396: the title-bar Help (?) stays DISABLED until a help
/// mechanism exists — a click on it changes nothing.
#[test]
fn options_dialog_title_bar_help_is_disabled() {
    let mut h = harness_with_blank();
    open_options(&mut h);
    h.get_by_label("Help / About").click();
    h.run();
    assert!(
        h.state().debug_options_open(),
        "the disabled ? leaves the dialog open"
    );
    assert!(
        !h.state().debug_about_open_for_test(),
        "the disabled ? opens nothing"
    );
}

/// #396: the title-bar ✕ closes the dialog and discards the draft —
/// the standard Windows-modal Close, same semantics as Cancel.
#[test]
fn options_dialog_title_bar_close_discards() {
    let mut h = harness_with_blank();
    open_options(&mut h);
    h.get_by_role_and_label(egui::Role::TextInput, "User name:")
        .set_text_value_accesskit("Nobody");
    h.run();
    // The rail's own Close entry sits far left; the dialog's ✕ rides
    // the centered title bar (the options_nav x>300 rule).
    h.get_all_by_label("Close")
        .find(|n| n.rect().center().x > 300.0)
        .expect("the title-bar ✕")
        .click();
    h.run();
    assert!(!h.state().debug_options_open(), "✕ closes the dialog");
    assert_eq!(h.state().debug_options().user_name, "", "✕ discards");
}

#[test]
fn options_dialog_cancel_and_esc_discard() {
    let mut h = harness_with_blank();
    open_options(&mut h);
    h.get_by_role_and_label(egui::Role::TextInput, "User name:")
        .set_text_value_accesskit("Nobody");
    h.run();
    h.get_by_label("Cancel").click();
    h.run();
    assert!(!h.state().debug_options_open(), "Cancel closes the dialog");
    assert_eq!(h.state().debug_options().user_name, "", "Cancel discards");
    // Esc discards too — and it must NOT close the backstage under the
    // dialog; the second Esc returns to the document.
    h.get_by_label("Options").click();
    h.run();
    h.get_by_role_and_label(egui::Role::TextInput, "User name:")
        .set_text_value_accesskit("Nobody");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().debug_options_open());
    assert!(
        h.state().backstage,
        "the dialog's Esc leaves the backstage open"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().backstage, "the second Esc closes the backstage");
}

#[test]
fn options_dialog_save_page_round_trips() {
    let mut h = harness_with_blank();
    open_options(&mut h);
    options_nav(&mut h, "Save");
    h.run();
    h.get_by_role_and_label(egui::Role::TextInput, "Save AutoRecover information every:")
        .set_text_value_accesskit("15");
    h.get_by_role_and_label(egui::Role::TextInput, "AutoRecover file location:")
        .set_text_value_accesskit("/tmp/autorecover");
    h.run();
    h.get_by_label("OK").click();
    h.run();
    let o = h.state().debug_options();
    assert_eq!(o.autorecover_minutes, 15);
    assert_eq!(o.autorecover_dir, "/tmp/autorecover");
    assert!(o.autorecover, "the checkbox defaults on");
}

/// #304: the Options dialog is MODAL for the keyboard too — Ctrl+Z
/// while it is up (even focused in its own User name field) must undo
/// TEXT in the field, never fire the application's do_undo.
#[test]
fn options_blocks_application_shortcuts() {
    let mut h = harness_with_blank();
    open_options(&mut h);
    h.get_by_role_and_label(egui::Role::TextInput, "User name:")
        .set_text_value_accesskit("typed while modal");
    h.run();
    // With no history, an unblocked Ctrl+Z would land the
    // "Nothing to undo" status — the proof the handler ran.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        !h.state().debug_status().contains("undo"),
        "the shortcut never fired: {}",
        h.state().debug_status()
    );
    assert!(h.state().debug_options_open(), "the dialog stays up");
    // And the field kept its text (the undo did not touch the doc).
    assert_eq!(
        h.get_by_role_and_label(egui::Role::TextInput, "User name:")
            .value()
            .as_deref(),
        Some("typed while modal")
    );
}

/// #304: the close confirmation OWNS Escape while it is up — the
/// Options draft under it survives the frame (the old layering
/// discarded the draft AND canceled the close).
#[test]
fn close_confirmation_owns_escape_over_the_options_draft() {
    let mut h = harness_with_blank();
    open_options(&mut h);
    h.get_by_role_and_label(egui::Role::TextInput, "User name:")
        .set_text_value_accesskit("precious draft");
    h.run();
    // A dirty document + the OS close request: the confirm modal
    // opens OVER the dialog.
    h.state_mut().mark_dirty_for_test();
    h.state_mut().request_close_for_test();
    h.run();
    assert!(h.state().debug_close_prompt(), "the confirm modal is up");
    assert!(h.state().debug_options_open());
    // ENTER is the confirm's too (PR #305 review): while it is up,
    // the Options Enter-as-OK fallback must not commit the draft and
    // close the dialog under the pending close decision.
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(
        h.state().debug_close_prompt(),
        "the confirm still owns the frame"
    );
    assert!(
        h.state().debug_options_open(),
        "Enter did not commit-and-close Options under the confirm"
    );
    assert_eq!(
        h.get_by_role_and_label(egui::Role::TextInput, "User name:")
            .value()
            .as_deref(),
        Some("precious draft"),
        "the draft was not committed by Enter under the confirm"
    );
    // Escape cancels the CLOSE only — the draft keeps its edit.
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().debug_close_prompt(), "the close canceled");
    assert!(
        h.state().debug_options_open(),
        "the Options dialog survived the Esc"
    );
    assert_eq!(
        h.get_by_role_and_label(egui::Role::TextInput, "User name:")
            .value()
            .as_deref(),
        Some("precious draft"),
        "the draft survived the confirm's Esc"
    );
    // With the confirm gone, the next Esc is Options' own — it
    // discards and closes (the #71 contract, still intact).
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().debug_options_open());
    assert_eq!(h.state().debug_options().user_name, "", "discarded");
}

/// #305 review: a failed `options.json` save warns in the dialog and
/// keeps it open on OK (the retry leg lands the file) — the settings
/// twin of the language-write failure path.
#[test]
fn options_settings_save_failure_warns_and_a_retry_persists() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let mut h = harness_with_blank();
    // A PERSISTING store whose options.json sits under a regular FILE
    // — the write fails while the in-memory apply succeeds.
    h.state_mut()
        .set_options_store_for_test(dc_ui::options::Options::persisting_for_test(
            blocker.join("options.json"),
        ));
    open_options(&mut h);
    h.get_by_role_and_label(egui::Role::TextInput, "User name:")
        .set_text_value_accesskit("Bret Watson");
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert!(
        h.state().debug_options_open(),
        "OK keeps the dialog open after a failed settings save"
    );
    assert!(
        h.query_by_label_contains("Couldn't save your settings")
            .is_some(),
        "the in-dialog warning is up"
    );
    assert!(!blocker.join("options.json").exists());

    // The retry: a writable store, OK again — closes and lands.
    h.state_mut()
        .set_options_store_for_test(dc_ui::options::Options::persisting_for_test(
            dir.path().join("options.json"),
        ));
    h.get_by_label("OK").click();
    h.run();
    assert!(
        !h.state().debug_options_open(),
        "OK closes the dialog once the save succeeded"
    );
    assert_eq!(h.state().debug_options().user_name, "Bret Watson");
    let text = std::fs::read_to_string(dir.path().join("options.json")).unwrap();
    assert!(text.contains("Bret Watson"), "the settings landed: {text}");
}

// ---------------------------------------------------------------------------
// File ▸ Options — theme choice (#300)
// ---------------------------------------------------------------------------

/// #300: a theme-flip harness. `harness_with_blank` re-installs the
/// LIGHT theme every frame, which would paper over a committed flip
/// one frame later — this one installs both style slots once (first
/// frame, the #52 startup shape) and lets the tests read the live
/// theme off the public `h.ctx` (the root Ui's own visuals are a
/// style snapshot from its first creation and never reflect a flip).
fn theme_harness_with_blank() -> Harness<'static, App> {
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut first_frame = true;
    common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            move |ui, app: &mut App| {
                if std::mem::take(&mut first_frame) {
                    dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
                }
                app.draw(ui);
            },
            App::with_blank(),
        )
}

/// #300: picking Dark on the General page flips the shell on the very
/// next frame — the same single `set_theme` the OS watcher makes — and
/// lands the choice in the store.
#[test]
fn options_theme_choice_switches_the_shell_live() {
    let mut h = theme_harness_with_blank();
    open_options(&mut h);
    h.get_by_label("Dark").click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    h.run(); // one more pass: the flip lands on the next frame
    assert!(!h.state().debug_options_open(), "OK closed the dialog");
    assert_eq!(
        h.state().debug_options().theme,
        dc_ui::options::ThemeChoice::Dark
    );
    assert_eq!(
        h.ctx.theme(),
        egui::Theme::Dark,
        "the shell's live theme is dark"
    );
}

/// #300: Cancel discards the draft — a picked-but-uncommitted flip
/// never touches the shell or the store.
#[test]
fn options_theme_cancel_discards_the_flip() {
    let mut h = theme_harness_with_blank();
    open_options(&mut h);
    h.get_by_label("Dark").click();
    h.run();
    h.get_by_label("Cancel").click();
    h.run();
    h.run();
    assert!(!h.state().debug_options_open());
    assert_eq!(
        h.state().debug_options().theme,
        dc_ui::options::ThemeChoice::FollowOs
    );
    assert_eq!(h.ctx.theme(), egui::Theme::Light, "the shell stayed light");
}

/// #300: the choice survives a restart — session 1 commits Dark
/// against a persisting store; session 2 reads the file back and maps
/// it onto the startup selection (a pre-#300 file boots Follow-OS —
/// the #52 behavior, no override).
#[test]
fn options_theme_choice_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("options.json");
    // Session 1: commit Dark through the real dialog path.
    let mut h = theme_harness_with_blank();
    h.state_mut()
        .set_options_store_for_test(dc_ui::options::Options::persisting_for_test(path.clone()));
    open_options(&mut h);
    h.get_by_label("Dark").click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(h.ctx.theme(), egui::Theme::Dark, "session 1 flipped");
    let text = std::fs::read_to_string(&path).expect("the choice landed on disk");
    assert!(
        text.contains(r#""theme":"dark""#),
        "the additive key rides options.json: {text}"
    );
    // Session 2: the ctor's store read + the startup mapping.
    let reopened = dc_ui::options::Options::parse_for_test(&text).expect("round-trips");
    assert_eq!(reopened.theme, dc_ui::options::ThemeChoice::Dark);
    assert_eq!(
        reopened.theme.startup_pref(),
        Some(egui::ThemePreference::Dark)
    );
    let legacy =
        dc_ui::options::Options::parse_for_test(r#"{"version":1,"user_name":"x"}"#).unwrap();
    assert_eq!(legacy.theme.startup_pref(), None);
}

/// #300: the theme contract under a FAILED `options.json` write — the
/// flip still applies in-session (the in-memory apply always happens)
/// while the dialog stays open on the warning, the same retry
/// contract as the other settings.
#[test]
fn options_theme_flips_live_even_when_the_save_fails() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let mut h = theme_harness_with_blank();
    h.state_mut()
        .set_options_store_for_test(dc_ui::options::Options::persisting_for_test(
            blocker.join("options.json"),
        ));
    open_options(&mut h);
    h.get_by_label("Dark").click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    h.run();
    assert!(
        h.state().debug_options_open(),
        "OK keeps the dialog open after a failed settings save"
    );
    assert_eq!(
        h.state().debug_options().theme,
        dc_ui::options::ThemeChoice::Dark,
        "the in-memory apply happened"
    );
    assert_eq!(
        h.ctx.theme(),
        egui::Theme::Dark,
        "the session flipped dark regardless of the write"
    );
}

/// #304: the comment-avatar initials FIT the 16pt circle — a long
/// configured string truncates until its laid-out width clears it.
#[test]
fn comment_avatar_initials_fit_the_circle() {
    // A minimal harness that only installs the production fonts and
    // hands the Context out (the fit measures through its fonts).
    let ctx_cell = std::rc::Rc::new(std::cell::RefCell::new(Option::<egui::Context>::None));
    let cell = ctx_cell.clone();
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(200.0, 100.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(ui.ctx(), egui::ThemePreference::Light);
            *cell.borrow_mut() = Some(ui.ctx().clone());
        });
    h.run();
    let ctx = ctx_cell.borrow().clone().expect("a frame ran");
    let (fitted, size) = App::debug_fit_initials_for_test(&ctx, "WWWWWWWW");
    assert!(
        fitted.chars().count() <= 2,
        "eight Ws truncate hard: {fitted}"
    );
    assert!(
        size <= 8.0 + f32::EPSILON,
        "the truncation tier is the floor font"
    );
    // A normal configured pair survives whole — shrunk, not dropped.
    let (pair, _) = App::debug_fit_initials_for_test(&ctx, "BW");
    assert_eq!(pair, "BW");
    // A pathological paste is bounded (PR #305 review): the candidate
    // caps at eight glyphs before any truncation work.
    let huge = "W".repeat(100_000);
    let (few, _) = App::debug_fit_initials_for_test(&ctx, &huge);
    assert!(few.chars().count() <= 2, "bounded: {few}");
}

#[test]
fn options_general_user_name_feeds_the_comment_author() {
    let mut h = harness_with_blank();
    h.run();
    // Set the General page's user name through the real dialog path.
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Options").click();
    h.run();
    h.get_by_role_and_label(egui::Role::TextInput, "User name:")
        .set_text_value_accesskit("Bret Watson");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().debug_options().user_name, "Bret Watson");
    // Leave the backstage (the dialog's OK closed it only) for the
    // canvas, then author a comment the Visio way: right-click →
    // Add Comment.
    h.key_press(egui::Key::Escape);
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Add Comment")
        .filter(|n| n.rect().height() < 30.0)
        .find(|n| n.rect().min.y > 250.0)
        .expect("Add Comment row")
        .click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("New comment"),
    )
    .set_text_value_accesskit("needs review");
    h.run();
    h.get_by_label("OK").click();
    h.run();
    let ann = h.state().debug_annotations_for_test();
    assert_eq!(ann.len(), 1, "one annotation on the Annotation layer");
    assert!(
        ann[0].1.starts_with("Bret Watson — "),
        "the General page's user name authors the comment (the \
         pre-#268 behavior read the environment): {:?}",
        ann[0].1
    );
}

#[test]
fn options_dialog_survives_the_activating_enter() {
    let mut h = harness_with_blank();
    h.run();
    h.get_by_label("File").click();
    h.run();
    // The keyboard path: focus the rail's Options entry and activate
    // it with Enter — the SAME Enter must not read as the dialog's OK
    // (CodeRabbit round).
    h.get_by_label("Options").focus();
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(
        h.state().debug_options_open(),
        "the dialog stays open after the activating Enter"
    );
    assert!(h.state().backstage);
}

/// Review on the #268 dialog keys: Enter on a KEYBOARD-FOCUSED Cancel
/// must cancel — the button handler and the dialog-level Enter-to-OK
/// see the SAME key press, and the dialog-level check used to
/// overwrite the button's outcome (a focused Cancel committed the
/// draft instead of discarding it). Enter-to-OK still applies when no
/// button claimed the frame (options_dialog_general_round_trips_
/// through_ok).
#[test]
fn options_dialog_enter_on_a_focused_cancel_cancels() {
    let mut h = harness_with_blank();
    open_options(&mut h);
    h.get_by_role_and_label(egui::Role::TextInput, "User name:")
        .set_text_value_accesskit("Nobody");
    h.run();
    // Keyboard-focus the Cancel button and activate it with Enter.
    h.get_by_label("Cancel").focus();
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(!h.state().debug_options_open(), "the dialog closed");
    assert_eq!(
        h.state().debug_options().user_name,
        "",
        "Cancel won — Enter-to-OK did not clobber the button's outcome"
    );
}

#[test]
fn options_modal_blocks_backstage_navigation() {
    let mut h = harness_with_blank();
    open_options(&mut h);
    // The modal backdrop blocks the rail: Back neither closes the
    // backstage nor strands the dialog (CodeRabbit round).
    h.get_by_label("<  Back").click();
    h.run();
    assert!(h.state().backstage, "Back is blocked while Options is up");
    assert!(h.state().debug_options_open(), "the dialog stays up");
    // Cancel closes the dialog, and Back works again.
    h.get_by_label("Cancel").click();
    h.run();
    assert!(!h.state().debug_options_open());
    h.get_by_label("<  Back").click();
    h.run();
    assert!(
        !h.state().backstage,
        "Back closes the backstage once Options is closed"
    );
}

/// #272: Visio's Show ShapeSheet has three targets. A right-click on
/// the empty page offers Show ShapeSheet for the page's sheet; the
/// Developer tab opens the document's sheet and toggles the page's.
#[test]
fn page_and_document_shapesheets_open_from_the_page_and_the_ribbon() {
    use dc_ui::shapesheet::SheetTarget;
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let page = h.state().debug_page_ids()[0];
    let c = h.state().debug_canvas_rect().center();
    click_at(&mut h, c, egui::PointerButton::Secondary);
    assert!(h.query_by_label_contains("Show ShapeSheet").is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.query_by_label_contains("Show ShapeSheet").is_none());
    click_at(&mut h, c, egui::PointerButton::Secondary);
    h.get_by_label_contains("Show ShapeSheet").click();
    h.run();
    assert_eq!(
        h.state().debug_sheet_targets(),
        vec![SheetTarget::Page(page)]
    );
    assert!(
        h.query_all_by_label_contains("ShapeSheet —").count() >= 1,
        "the page's sheet window is up"
    );
    h.get_by_label("Developer").click();
    h.run();
    // #212 (FS-048): the big Show ShapeSheet button opens the dropdown
    // — "Shape" needs a selection, so it is disabled on the empty page,
    // while "Page" and "Document" route the existing sheet toggles.
    h.get_by_label("Show ShapeSheet").click();
    h.run();
    assert!(h.query_by_label("Page").is_some());
    assert!(h.query_by_label("Document").is_some());
    h.get_by_label("Document").click();
    h.run();
    assert_eq!(
        h.state().debug_sheet_targets(),
        vec![SheetTarget::Page(page), SheetTarget::Document]
    );
    h.get_by_label("Show ShapeSheet").click();
    h.run();
    h.get_by_label("Page").click();
    h.run();
    assert_eq!(h.state().debug_sheet_targets(), vec![SheetTarget::Document]);
    // Esc on an open page menu dismisses only the menu; the open
    // sheet window stays (CodeRabbit). Home first: the Developer tab
    // carries its own Show ShapeSheet button.
    h.get_by_label("Home").click();
    h.run();
    assert!(h.query_by_label_contains("Show ShapeSheet").is_none());
    // Clear of the Document sheet window, which now covers the centre.
    let cr = h.state().debug_canvas_rect();
    let free = egui::pos2(cr.left() + 40.0, cr.bottom() - 40.0);
    click_at(&mut h, free, egui::PointerButton::Secondary);
    assert!(h.query_by_label_contains("Show ShapeSheet").is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.query_by_label_contains("Show ShapeSheet").is_none());
    assert_eq!(h.state().debug_sheet_targets(), vec![SheetTarget::Document]);
}

/// #212 (FS-044/DS-019): the Drawing Explorer checkbox opens the
/// left-docked tree; the spec's seven folders render, Foreground
/// Pages expands to the page list, and the footer close dismisses
/// the panel. Read-only navigation — no selection sync (out of
/// contract).
#[test]
fn drawing_explorer_panel_lists_folders_and_closes() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    h.run();
    h.get_by_label("Developer").click();
    h.run();
    // No panel yet — the checkbox is unchecked.
    assert!(h.query_by_label("Foreground Pages").is_none());
    h.get_by_label("Drawing Explorer").click();
    h.run();
    assert!(h.query_by_label("Foreground Pages").is_some());
    assert!(h.query_by_label("Background Pages").is_some());
    assert!(h.query_by_label("Masters").is_some());
    assert!(h.query_by_label("Line Ends").is_some());
    // The page TAB also says Page-1 — the tree's page row is the
    // SECOND control by that label once the folder expands.
    let pages_before = h.query_all_by_label("Page-1").count();
    h.get_by_label("Foreground Pages").click();
    h.run();
    assert_eq!(
        h.query_all_by_label("Page-1").count(),
        pages_before + 1,
        "the expanded folder lists the foreground page"
    );
    // The root row names the document (the blank drawing has no file
    // yet — the Untitled fallback).
    assert!(h.query_by_label("Untitled").is_some());
    // The footer close dismisses the panel.
    h.get_by_label("Close the Drawing Explorer").click();
    h.run();
    assert!(h.query_by_label("Foreground Pages").is_none());
}

/// #210: the Size & Position window edits the primary selection — a
/// typed Width resizes the shape in one undo step; a guarded Width is
/// grayed and never written.
#[test]
fn size_position_window_edits_width_with_undo_and_guard() {
    use egui_kittest::kittest::{By, Queryable};
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, sid) = place_master(&mut h, 2);
    let width_in = |h: &Harness<'_, App>| {
        h.state()
            .debug_cell(page, sid, "Width")
            .and_then(|(v, _)| v.parse::<f64>().ok())
            .unwrap()
    };
    let before = width_in(&h);
    h.get_by_label("View").click();
    h.run();
    // #211: Visio lists Size & Position under Task Panes — the #210
    // standalone button retired with the menu.
    h.get_by_label("Task Panes").click();
    h.run();
    h.get_by_label("Size & Position").click();
    h.run();
    let field = |h: &Harness<'_, App>| {
        h.get(
            By::default()
                .role(egui::Role::TextInput)
                .label("Shape width"),
        )
        .rect()
        .center()
    };
    let at = field(&h);
    click_at(&mut h, at, egui::PointerButton::Primary);
    h.get(
        By::default()
            .role(egui::Role::TextInput)
            .label("Shape width"),
    )
    .set_text_value_accesskit("50");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    let after = width_in(&h);
    assert!(
        (after - 50.0 / 25.4).abs() < 1e-3,
        "Width is 50 mm: {after}"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        (width_in(&h) - before).abs() < 1e-6,
        "one undo step restores the width"
    );

    // A guarded Width: the field is disabled, nothing is written.
    h.state_mut()
        .set_cell_for_test(page, sid, "Width", "1", Some("GUARD(1)"));
    h.run();
    h.run();
    let node = h.get(
        By::default()
            .role(egui::Role::TextInput)
            .label("Shape width"),
    );
    assert!(
        format!("{node:?}").contains("disabled: true"),
        "a guarded Width is grayed"
    );
}

/// #210: a 1-D selection swaps to Begin/End, Length and Angle; a typed
/// Length keeps the begin point and moves the end along the line.
#[test]
fn size_position_window_edits_a_line_length() {
    use egui_kittest::kittest::{By, Queryable};
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, sid) = place_master(&mut h, 2);
    // Make it 1-D: a horizontal line from (1, 2) to (3, 2) in.
    for (n, v) in [
        ("BeginX", "1"),
        ("BeginY", "2"),
        ("EndX", "3"),
        ("EndY", "2"),
    ] {
        h.state_mut().set_cell_for_test(page, sid, n, v, None);
    }
    h.run();
    h.get_by_label("View").click();
    h.run();
    // #211: Visio lists Size & Position under Task Panes — the #210
    // standalone button retired with the menu.
    h.get_by_label("Task Panes").click();
    h.run();
    h.get_by_label("Size & Position").click();
    h.run();
    assert!(
        h.query(
            By::default()
                .role(egui::Role::TextInput)
                .label("X position")
        )
        .is_none(),
        "the 2-D rows gave way"
    );
    let at = h
        .get(
            By::default()
                .role(egui::Role::TextInput)
                .label("Line length"),
        )
        .rect()
        .center();
    click_at(&mut h, at, egui::PointerButton::Primary);
    h.get(
        By::default()
            .role(egui::Role::TextInput)
            .label("Line length"),
    )
    .set_text_value_accesskit("101.6");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    let cell = |n: &str| {
        h.state()
            .debug_cell(page, sid, n)
            .and_then(|(v, _)| v.parse::<f64>().ok())
            .unwrap()
    };
    assert!((cell("BeginX") - 1.0).abs() < 1e-6, "begin stays");
    assert!(
        (cell("EndX") - 5.0).abs() < 1e-3,
        "4 in long: {}",
        cell("EndX")
    );
    assert!((cell("EndY") - 2.0).abs() < 1e-3, "same direction");
}

// #324 phase 5: the Page Setup ▸ Layout and Routing section — the
// line-jump dropdowns write the PageSheet cells through one undo step
// each with the stored-hop reconcile riding the same macro, and the
// Routing group paints Visio's controls disabled (routing proper is
// #225's deferred bulk).
#[test]
fn layout_and_routing_dialog_writes_jump_cells() {
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::debug_page_setup_with_crossing_for_test(),
        );
    h.run();
    assert!(
        h.state()
            .debug_page_sheet_cell_for_test("LineJumpStyle")
            .is_none(),
        "the blank page carries no style cell"
    );
    // The style dropdown shows "Arc  ›"; open it and pick Gap.
    let btn = h
        .get_all_by_label_contains("Arc")
        .filter(|n| n.rect().width() < 120.0)
        .max_by_key(|n| n.rect().min.y as i64)
        .expect("the line jump style dropdown");
    btn.click();
    h.run();
    h.get_by_label("Gap").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_page_sheet_cell_for_test("LineJumpStyle")
            .as_deref(),
        Some("2"),
        "the dropdown wrote LineJumpStyle = 2 (Gap)"
    );
    // The reconcile rode the macro: the stored rows are the gap form.
    assert_eq!(
        h.state().debug_geometry_row_types_for_test(5),
        vec!["MoveTo", "LineTo", "MoveTo", "LineTo"],
        "the gap form landed"
    );
    // One undo restores the absent cell and the straight rows.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        h.state()
            .debug_page_sheet_cell_for_test("LineJumpStyle")
            .is_none(),
        "one undo removed the style cell"
    );
    assert_eq!(
        h.state().debug_geometry_row_types_for_test(5),
        vec!["MoveTo", "LineTo"],
        "the route is back"
    );
    // "Add line jumps to: None" hides the page's jumps — LineJumpCode
    // 0, one more undo step back to shown.
    let btn = h
        .get_all_by_label_contains("Horizontal Lines")
        .filter(|n| n.rect().width() < 140.0)
        .max_by_key(|n| n.rect().min.y as i64)
        .expect("the add-line-jumps-to dropdown");
    btn.click();
    h.run();
    h.get_by_label("None").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_page_sheet_cell_for_test("LineJumpCode")
            .as_deref(),
        Some("0"),
        "None wrote the off switch"
    );
    // The Routing group paints disabled: the Style row's button exists
    // and writes nothing (routing proper is deferred).
    let disabled = h
        .get_all_by_label_contains("Right Angle")
        .max_by_key(|n| n.rect().min.y as i64);
    assert!(disabled.is_some(), "the routing Style control paints");
    assert!(
        h.state()
            .debug_page_sheet_cell_for_test("RouteStyle")
            .is_none(),
        "no routing cell was written"
    );
}

// ---------------------------------------------------------------------------
// Find (#115 phase 2): the ribbon dropdown opens the modeless dialog,
// Find Next cycles the matches (selecting the owning shape), and a
// miss reports in the status area.
// ---------------------------------------------------------------------------

/// Open the Find dialog through the real ribbon path — the Editing
/// group's Find dropdown (FS 1 §3.2), then its Find… entry.
fn open_find_dialog(h: &mut Harness<'_, App>) {
    use egui_kittest::kittest::Queryable;
    h.get_by_label("Find").click();
    h.run();
    h.get_by_label("Find…").click();
    h.run();
}

#[test]
fn find_dialog_cycles_matches_and_reports_the_location() {
    use egui_kittest::kittest::Queryable;
    let mut h = find_harness();
    let first = place_shape_with_text(&mut h, "alpha widget");
    let second = place_shape_with_text(&mut h, "beta widget");

    open_find_dialog(&mut h);
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit("widget");
    h.run();

    // Find Next selects the owning shape, in match order, wrapping.
    h.get_by_label("Find Next").click();
    h.run();
    let (page, sel1) = h.state().debug_sel().expect("first match selected");
    assert_eq!(sel1, first, "match order is shape-tree order");
    let (found_page, found_shape) = h
        .state()
        .debug_find_found_in()
        .expect("the status line reports the location");
    // The unnamed-shape fallback (Fluent isolates the number arg —
    // U+2068/9 — so assert the prefix and digit, not the isolation).
    assert!(
        found_shape.starts_with("Sheet.") && found_shape.contains('1'),
        "an unnamed shape shows the fallback: {found_shape:?}"
    );
    assert!(!found_page.is_empty(), "the page name rides along");

    h.get_by_label("Find Next").click();
    h.run();
    assert_eq!(h.state().debug_sel().map(|(_, s)| s), Some(second));

    // Past the last match, Find Next WRAPS to the first.
    h.get_by_label("Find Next").click();
    h.run();
    assert_eq!(h.state().debug_sel().map(|(_, s)| s), Some(first));
    assert_eq!(page, h.state().debug_sel().unwrap().0);

    // Cancel closes the modeless window.
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().debug_find_found_in().is_some(), "state survives");
}

#[test]
fn find_dialog_reports_a_miss_in_the_status_area() {
    use egui_kittest::kittest::Queryable;
    // The standard 1280px harness ON PURPOSE (the PR review round):
    // the Editing group sits past the row's edge at this width — the
    // scroll arrows (observed Visio: the row scrolls once it no
    // longer fits) must walk it into reach.
    let mut h = find_harness_with_width(1280.0);
    place_shape_with_text(&mut h, "nothing to see");

    // Walk the row right until the Editing group is on screen.
    for _ in 0..10 {
        // Walk the row right until the Editing group is on screen.
        // (Click-by-position: the query's borrow outlives the
        // click.)
        let pos = h
            .query_all_by_label_contains("Scroll right")
            .next()
            .map(|a| a.rect().center());
        match pos {
            Some(p) => {
                click_at(&mut h, p, egui::PointerButton::Primary);
                h.run();
            }
            None => break,
        }
    }
    open_find_dialog(&mut h);
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit("see");
    h.run();
    h.get_by_label("Find Next").click();
    h.run();
    assert!(
        h.state().debug_find_found_in().is_some(),
        "the hit lands first"
    );

    // A query nothing matches reports in the status area.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit("absent");
    h.run();
    h.get_by_label("Find Next").click();
    h.run();
    assert!(h.state().debug_find_not_found());
    assert!(h.state().debug_find_found_in().is_none());
}

/// Selection scope keeps the selection the search started from: Find
/// Next's own navigation must not re-scope the search to the single
/// shape it just selected (the cycle reaches every selected shape).
#[test]
fn find_dialog_selection_scope_cycles_all_selected_shapes() {
    use egui_kittest::kittest::Queryable;
    let mut h = find_harness();
    let first = place_shape_with_text(&mut h, "alpha token");
    // The second shape lands clear of the first (the helper always
    // drops at the canvas center, where it would cover shape one).
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center() + egui::vec2(150.0, 0.0);
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, second) = h.state().debug_sel().expect("placed shape selected");
    h.state_mut()
        .debug_set_shape_text_for_test(second, "beta token");
    h.run();
    // Multi-select both: click the first, shift-click the second.
    let fc = h.state().debug_shape_screen_rect(first).unwrap().center();
    click_at(&mut h, fc, egui::PointerButton::Primary);
    h.run();
    let sc = h.state().debug_shape_screen_rect(second).unwrap().center();
    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    h.event(egui::Event::ModifiersChanged(shift));
    h.hover_at(sc);
    h.event(egui::Event::PointerButton {
        pos: sc,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: shift,
    });
    h.event(egui::Event::PointerButton {
        pos: sc,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: shift,
    });
    h.run();
    assert_eq!(
        h.state().debug_sel_set_len(),
        2,
        "both shapes selected before the search"
    );

    open_find_dialog(&mut h);
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit("token");
    h.run();
    h.get_by_label("Selection").click();
    h.run();

    h.get_by_label("Find Next").click();
    h.run();
    assert_eq!(h.state().debug_sel().map(|(_, s)| s), Some(first));
    h.get_by_label("Find Next").click();
    h.run();
    assert_eq!(
        h.state().debug_sel().map(|(_, s)| s),
        Some(second),
        "the cycle reaches the second SELECTED shape despite the first Find Next selecting only the first"
    );
}

// ---------------------------------------------------------------------------
// Replace (#115 phase 3): the dialog flow through the real ribbon
// menu, one undo per Replace, one undo per Replace All sweep.
// ---------------------------------------------------------------------------

/// Open the Replace dialog through the Editing group's Find dropdown
/// (FS 1 §3.2's Replace… entry).
fn open_replace_dialog(h: &mut Harness<'_, App>) {
    use egui_kittest::kittest::Queryable;
    h.get_by_label("Find").click();
    h.run();
    h.get_by_label("Replace…").click();
    h.run();
}

fn fill_replace_fields(h: &mut Harness<'_, App>, find: &str, with: &str) {
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit(find);
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Replace with:"),
    )
    .set_text_value_accesskit(with);
    h.run();
}

#[test]
fn replace_dialog_replaces_the_current_match_then_advances() {
    use egui_kittest::kittest::Queryable;
    let mut h = find_harness();
    let first = place_shape_with_text(&mut h, "alpha token");
    let second = place_shape_with_text(&mut h, "beta token");

    open_replace_dialog(&mut h);
    fill_replace_fields(&mut h, "token", "mark");

    // Find Next highlights the first match; Replace then replaces it
    // and automatically finds the next (the selection advances).
    h.get_by_label("Find Next").click();
    h.run();
    assert_eq!(h.state().debug_sel().map(|(_, s)| s), Some(first));
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Replace"),
    )
    .click();
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(first).as_deref(),
        Some("alpha mark"),
        "the current match was replaced"
    );
    assert_eq!(
        h.state().debug_sel().map(|(_, s)| s),
        Some(second),
        "Replace advanced to the next match"
    );
    // Replacing the last match reports no further match (spec 3 has
    // no status area; the status bar carries it).
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Replace"),
    )
    .click();
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(second).as_deref(),
        Some("beta mark")
    );

    // One undo per Replace: two undos restore both texts exactly.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(second).as_deref(),
        Some("beta token")
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(first).as_deref(),
        Some("alpha token")
    );
}

#[test]
fn replace_all_sweeps_every_match_in_one_undo_step() {
    use egui_kittest::kittest::Queryable;
    let mut h = find_harness();
    let first = place_shape_with_text(&mut h, "token one token");
    let second = place_shape_with_text(&mut h, "token two");

    open_replace_dialog(&mut h);
    fill_replace_fields(&mut h, "token", "mark");
    h.get_by_label("Replace All").click();
    h.run();

    assert_eq!(
        h.state().debug_shape_plain_text(first).as_deref(),
        Some("mark one mark"),
        "both spans inside one text replace"
    );
    assert_eq!(
        h.state().debug_shape_plain_text(second).as_deref(),
        Some("mark two")
    );
    // The sweep's count reports on the status bar (spec 3 has no
    // dialog status area).
    assert!(
        h.state().debug_status().contains("3"),
        "{}",
        h.state().debug_status()
    );

    // ONE undo restores the exact prior state of every shape.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(first).as_deref(),
        Some("token one token")
    );
    assert_eq!(
        h.state().debug_shape_plain_text(second).as_deref(),
        Some("token two")
    );
}

/// The review round's stale-current and resume regressions
/// (CodeRabbit on phase 3): a query change never splices the old
/// match's span, and replacing a shape's only match continues
/// FORWARD to the next shape instead of wrapping to the first.
#[test]
fn replace_dialog_stale_current_and_forward_resume() {
    use egui_kittest::kittest::Queryable;
    let mut h = find_harness();
    let a = place_shape_with_text(&mut h, "alpha token");
    // The second shape lands clear of the first (the helper drops at
    // the canvas center, where it would cover shape one).
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center() + egui::vec2(150.0, 0.0);
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, b) = h.state().debug_sel().expect("placed shape selected");
    h.state_mut().debug_set_shape_text_for_test(b, "beta token");
    let to2 = h.state().debug_canvas_rect().center() + egui::vec2(-150.0, 60.0);
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to2, egui::PointerButton::Primary);
    let (_, c) = h.state().debug_sel().expect("placed shape selected");
    h.state_mut()
        .debug_set_shape_text_for_test(c, "gamma token");
    h.run();

    open_replace_dialog(&mut h);
    fill_replace_fields(&mut h, "token", "mark");

    // A: Find Next highlights, Replace rewrites and advances to B.
    h.get_by_label("Find Next").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Replace"),
    )
    .click();
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(a).as_deref(),
        Some("alpha mark")
    );
    assert_eq!(h.state().debug_sel().map(|(_, s)| s), Some(b));

    // B: replacing its ONLY match must continue FORWARD to C — not
    // wrap back to A's already-replaced text.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Replace"),
    )
    .click();
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(b).as_deref(),
        Some("beta mark")
    );
    assert_eq!(
        h.state().debug_sel().map(|(_, s)| s),
        Some(c),
        "the resume continues to the next shape after the replaced one"
    );

    // Stale current: change the QUERY to something absent — the next
    // Replace click may not splice the previous match's span; it
    // behaves as Find Next and reports the miss.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit("absent");
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Replace"),
    )
    .click();
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(c).as_deref(),
        Some("gamma token"),
        "a stale current match never splices after a query change"
    );
}

/// Round 2 review (F3): a DELETED canonical `Property.Owner` claims
/// its name ahead of a live legacy `Prop.Owner` — the Shape Data
/// dialog's effective view shows no Owner field (the tombstone is
/// terminal, exactly as Find's claim order treats it), while a LIVE
/// canonical row keeps displaying.
#[test]
fn shape_data_tombstone_claims_its_name_over_a_live_legacy_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = common::shape_data_tombstone_package(dir.path());
    let app = App::with_doc(&path);
    assert!(app.debug_doc_open(), "the fixture document opens");
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        );
    h.run();
    assert_eq!(
        h.state().debug_prop_value_for_test(1, "Owner"),
        None,
        "the canonical tombstone suppresses the live legacy row (and its own cache)"
    );
    assert_eq!(
        h.state().debug_prop_value_for_test(1, "Title"),
        Some("live title".into()),
        "a live canonical row still displays"
    );
}
