//! Shape and line drag, corner resize with guards/protection, and in-place text editing.

use super::*;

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

/// #616 review (PR #646): a commit the XML door guards refuse — a
/// pasted control character in the draft (egui-winit pastes
/// unfiltered) — must not throw the edit session away: the refusal
/// lands in the status bar and the draft and caret survive, so the
/// user can remove the character and commit again.
#[test]
fn a_refused_text_commit_keeps_the_edit_session() {
    let mut h = dblclick_harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    h.run();
    let sel = h.state().debug_sel().expect("placed shape selected");

    h.state_mut()
        .debug_begin_text_edit_for_test(sel.1, "bad \u{1} draft");
    h.run();
    assert_eq!(
        h.state().debug_text_edit(),
        Some(sel),
        "the in-place editor is open on the illegal draft"
    );
    let undo0 = h.state().debug_undo_len();
    let text0 = h.state().debug_shape_text(sel.1);

    // Click EMPTY canvas: the click outside commits (Visio
    // semantics) — and the commit is the refused one.
    click_at(
        &mut h,
        to + egui::vec2(200.0, 200.0),
        egui::PointerButton::Primary,
    );
    h.run();

    let status = h.state().debug_status().to_string();
    assert!(
        status.contains("U+0001"),
        "the refusal names the character: {status}"
    );
    assert_eq!(
        h.state().debug_text_edit(),
        Some(sel),
        "the session survives the refused commit"
    );
    assert_eq!(
        h.state().debug_shape_text(sel.1),
        text0,
        "the shape text is untouched"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0,
        "the refused commit recorded nothing"
    );
}

/// #648, the legal half: Edit Text on a SECOND shape while a session
/// is LIVE resolves the session first — the typed draft commits
/// through the same `end_text_edit(true)` every other exit takes
/// instead of being silently dropped, and the new edit opens on the
/// second shape. Driven through the session-state hook (which routes
/// through the real `begin_text_edit`): the canvas lock already
/// swallows the right-click that would open the context menu over a
/// live editor (`secondary_clicked() && !interaction_lock`), so no
/// shipped gesture reaches the switch today — this pins the contract
/// every route depends on (reachability noted on the issue).
#[test]
fn edit_text_on_a_second_shape_commits_the_live_draft() {
    let mut h = dblclick_harness_with_blank();
    h.run();
    let (p, a) = place_master(&mut h, 2);
    let (_, b) = place_master(&mut h, 2);
    h.state_mut()
        .debug_begin_text_edit_for_test(a, "typed on a");
    h.run();
    assert_eq!(
        h.state().debug_text_edit(),
        Some((p, a)),
        "the live editor is open on shape A"
    );
    let undo0 = h.state().debug_undo_len();

    // The switch: begin an edit on B while A's session is live.
    h.state_mut().debug_begin_text_edit_for_test(b, "");
    h.run();

    assert_eq!(
        h.state().debug_shape_text(a).as_deref(),
        Some("typed on a"),
        "the live draft committed before the switch"
    );
    assert_eq!(
        h.state().debug_text_edit(),
        Some((p, b)),
        "the new edit opened on shape B"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0 + 1,
        "the commit is one undo step"
    );
}

/// #648, the refused half: the same switch with a draft the XML door
/// guards refuse (a pasted control character) declines instead — the
/// commit's #616 refusal path restores the draft and caret on A, the
/// refusal sits in the status bar, and nothing records.
#[test]
fn edit_text_on_a_second_shape_declines_the_switch_on_a_refusal() {
    let mut h = dblclick_harness_with_blank();
    h.run();
    let (p, a) = place_master(&mut h, 2);
    let (_, b) = place_master(&mut h, 2);
    h.state_mut()
        .debug_begin_text_edit_for_test(a, "bad \u{1} draft");
    h.run();
    assert_eq!(
        h.state().debug_text_edit(),
        Some((p, a)),
        "the live editor is open on the illegal draft"
    );
    let undo0 = h.state().debug_undo_len();
    let text_a0 = h.state().debug_shape_text(a);
    let text_b0 = h.state().debug_shape_text(b);

    // The switch attempt: begin an edit on B while A's refused-prone
    // session is live.
    h.state_mut().debug_begin_text_edit_for_test(b, "");
    h.run();

    let status = h.state().debug_status().to_string();
    assert!(
        status.contains("U+0001"),
        "the refusal is in the status bar: {status}"
    );
    assert_eq!(
        h.state().debug_text_edit(),
        Some((p, a)),
        "the session survives on A — the switch is declined"
    );
    assert_eq!(h.state().debug_shape_text(a), text_a0, "shape A untouched");
    assert_eq!(h.state().debug_shape_text(b), text_b0, "shape B untouched");
    assert_eq!(
        h.state().debug_undo_len(),
        undo0,
        "the refused switch recorded nothing"
    );
}

/// Round-3 review, #648: re-invoking Edit Text on the shape ALREADY
/// under edit keeps the live session — its draft and caret are newer
/// than the caller's seed (which `selected_text` read PRE-commit), so
/// reopening would clobber the just-committed text with stale text.
#[test]
fn edit_text_on_the_shape_under_edit_keeps_the_live_session() {
    let mut h = dblclick_harness_with_blank();
    h.run();
    let (p, a) = place_master(&mut h, 2);
    h.state_mut().debug_begin_text_edit_for_test(a, "draft v2");
    h.run();
    assert_eq!(h.state().debug_text_edit(), Some((p, a)));

    // The caller's seed is the shape's PRE-commit text (empty here);
    // the re-invoke on the SAME shape must not reopen with it.
    h.state_mut().debug_begin_text_edit_for_test(a, "");
    h.run();
    assert_eq!(
        h.state().debug_text_edit(),
        Some((p, a)),
        "the session stays open on A"
    );

    // The kept session still holds ITS draft: committing lands the
    // draft, not the stale seed.
    h.state_mut().debug_end_text_edit_for_test(true);
    h.run();
    assert_eq!(
        h.state().debug_shape_text(a).as_deref(),
        Some("draft v2"),
        "the live draft won over the stale seed"
    );
}
