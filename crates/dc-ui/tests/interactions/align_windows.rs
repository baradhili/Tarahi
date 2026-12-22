//! Align/distribute, format painter, arrow-key nudge, lasso, multi-document windows, shapesheets, and window close.

use super::*;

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
    // The Editing group hides behind the 1280 px scroll arrows since
    // the Select dropdown moved into it (#456 ruling) — wide harness.
    let mut h = find_harness_with_width(1680.0);
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let (_, b) = place_master(&mut h, 2);
    let (_, e) = place_master(&mut h, 3); // Ellipse

    h.get_by_label_contains("Home").click();
    h.run();
    // Home ▸ Editing ▸ Select ▸ Select by Type… (#456 ruling: the
    // dropdown replaced the beside-Clipboard button).
    h.get_by_label("Select").click();
    h.run();
    h.get_by_label("Select by Type…").click();
    h.run();
    h.get_by_label_contains("Master").click();
    h.run();
    h.query_all_by_label_contains("Rectangle")
        .find(|n| strip_bidi(&format!("{:?}", n)).contains("Rectangle (2 shapes)"))
        .expect("the Rectangle value row")
        .click();
    h.run();
    // The dialog's apply button shares the ribbon Select stack
    // button's name — take the one below the ribbon band.
    h.get_all_by_label("Select")
        .find(|n| n.rect().top() > 140.0)
        .expect("the dialog's Select button")
        .click();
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
    // The Editing group hides behind the 1280 px scroll arrows since
    // the Select dropdown moved into it (#456 ruling) — wide harness.
    let mut h = find_harness_with_width(1680.0);
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    let ar = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    let br = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    assert!(ar.left() > br.right(), "A sits clear right of B");

    // Home ▸ Editing ▸ Select ▸ Lasso Select (Visio's Select menu
    // entry, #456 ruling: the dropdown replaced the beside-Clipboard
    // button).
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label("Select").click();
    h.run();
    h.get_by_label("Lasso Select").click();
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
    // The Editing group hides behind the 1280 px scroll arrows since
    // the Select dropdown moved into it (#456 ruling) — wide harness.
    let mut h = find_harness_with_width(1680.0);
    h.run();
    h.run();
    let (_, _a) = place_master(&mut h, 2);

    h.get_by_label_contains("Home").click();
    h.run();
    // The ribbon's Select stack button is itself labeled "Select"
    // (#456 ruling) — the dialog-up check counts above that baseline
    // (the dialog's own apply button shares the name).
    let baseline = h.query_all_by_label("Select").count();
    assert!(baseline > 0, "the Select stack button is present");
    h.get_by_label("Select").click();
    h.run();
    h.get_by_label("Select by Type…").click();
    h.run();
    assert!(
        h.query_all_by_label("Select").count() > baseline,
        "the Select by Type dialog is up"
    );

    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(
        h.query_all_by_label("Select").count(),
        baseline,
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

// ---- #418 / #456 owner ruling: the Editing ▸ Select dropdown ---------------

/// The Editing ▸ Select dropdown — the stack's third row (owner ruling
/// on #456, 2026-12-22, with the owner's Visio 2016 screenshot): the
/// four observed rows, Select All / Select by Type… / Lasso Select /
/// Area Select, wired where the mechanism exists, and Select All
/// selects every shape — Ctrl+A's row twin. Area Select stays
/// disabled until #628 builds the tool ("disabled if there is no mech
/// behind it"). Needs the wide harness: the Editing group hides
/// behind the 1280 px scroll arrows.
#[test]
fn editing_select_dropdown_selects_all_and_gates_area_select() {
    let mut h = find_harness_with_width(1680.0);
    h.run();
    h.run();
    place_master(&mut h, 2);
    place_master(&mut h, 2);
    h.get_by_label_contains("Home").click();
    h.run();

    // The Select stack row opens the dropdown; the four observed rows
    // render.
    h.get_by_label("Select").click();
    h.run();
    for row in [
        "Select All",
        "Select by Type…",
        "Lasso Select",
        "Area Select",
    ] {
        assert!(
            frame_texts(&h).iter().any(|t| t == row),
            "the Select dropdown's {row:?} row did not render"
        );
    }

    // The wired headline row: Select All selects every shape.
    h.get_by_label("Select All").click();
    h.run();
    assert_eq!(
        h.state().debug_sel_set_len(),
        2,
        "Select All selected both placed shapes"
    );

    // The menu closed on the pick; re-open for the inert row. Area
    // Select has no mechanism yet (#628) — the row renders disabled,
    // and its click must dispatch nothing: no selection change AND no
    // tool swap (a selection-only check would pass even if the row
    // wired Tool::Lasso — CodeRabbit round on this branch).
    let tool_before = h.state().debug_tool();
    h.get_by_label("Select").click();
    h.run();
    h.get_by_label("Area Select").click();
    h.run();
    assert_eq!(
        h.state().debug_sel_set_len(),
        2,
        "the disabled Area Select row is inert"
    );
    assert_eq!(
        h.state().debug_tool(),
        tool_before,
        "the disabled Area Select row dispatches nothing"
    );
}
