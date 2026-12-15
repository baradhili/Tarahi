//! Autoconnect arrows, change-shape, and the autoadd popup.

use super::*;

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
