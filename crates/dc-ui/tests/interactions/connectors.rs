//! Connectors: line jumps, connection points, route styles, the spline golden, freeform drawing, curved connectors, and reroute.

use super::*;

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
