use super::*;

#[test]
fn my_shapes_defaults_under_documents() {
    assert_eq!(
        my_shapes_path(Some(PathBuf::from("/home/bret"))),
        PathBuf::from("/home/bret/Documents/My Shapes")
    );
}

/// #266: the My Shapes menu toggle opens a user stencil through
/// the file path — exactly a picker result (title = file stem,
/// pane identity = the path) — and the toggle on an open entry
/// closes it (the menu checkbox state). An unparseable file
/// surfaces as a status note, never a panic.
#[test]
fn my_shapes_toggle_opens_and_closes_the_file_stencil() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("community-pack.vssx");
    let basic = crate::stencil::builtin::by_slug("basic").expect("basic ships");
    std::fs::write(&path, basic.bytes).unwrap();

    let mut app = App::with_doc_opt(None);
    app.toggle_my_shapes_stencil(path.clone());
    assert_eq!(
        app.debug_open_stencil_titles(),
        vec!["community-pack".to_string()],
        "the menu open lands like a picker result: stem title, file identity"
    );
    app.toggle_my_shapes_stencil(path.clone());
    assert!(
        app.debug_open_stencil_titles().is_empty(),
        "the toggle on an open entry closes it"
    );
    app.toggle_my_shapes_stencil(path);
    assert_eq!(
        app.debug_open_stencil_titles(),
        vec!["community-pack".to_string()],
        "a closed entry re-opens through the same menu path"
    );

    let bad = tmp.path().join("broken.vssx");
    std::fs::write(&bad, b"not a package").unwrap();
    app.toggle_my_shapes_stencil(bad);
    assert!(!app.status.is_empty(), "an unreadable stencil is surfaced");
}

/// #188: a NURBSTo row's E-formula interior control points join
/// the selection's vertex handles — one circle per group, at the
/// fraction position over the bbox extents; the row's own X/Y
/// vertex handles stay.
#[test]
fn nurbs_row_gets_e_point_handles() {
    let mut sh = vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        ..vsdx::model::Shape::default()
    };
    for (n, v) in [
        ("PinX", 2.0),
        ("PinY", 1.0),
        ("Width", 4.0),
        ("Height", 2.0),
        ("LocPinX", 2.0),
        ("LocPinY", 1.0),
    ] {
        sh.sheet.set_cell(n, vsdx::Cell::value(format!("{v}")));
    }
    let e = "NURBS(1, 3, 0, 0, 1,0.5,0,1, 3,1.5,0,1)";
    let row = |t: &str, ix: i64, cells: Vec<(&str, f64)>| vsdx::model::Row {
        t: Some(t.into()),
        ix,
        cells: cells
            .into_iter()
            .map(|(n, v)| (n.to_string(), vsdx::Cell::value(format!("{v}"))))
            .collect(),
        ..vsdx::model::Row::default()
    };
    let mut sec = vsdx::model::Section {
        name: "Geometry".into(),
        ix: 0,
        ..vsdx::model::Section::default()
    };
    sec.rows = vec![
        row("MoveTo", 1, vec![("X", 0.0), ("Y", 0.0)]),
        row(
            "NURBSTo",
            2,
            vec![
                ("X", 4.0),
                ("Y", 2.0),
                ("A", 0.0),
                ("B", 1.0),
                ("C", 0.0),
                ("D", 1.0),
            ],
        ),
    ];
    let nurbs_row = &mut sec.rows[1];
    nurbs_row.cells.push((
        "E".to_string(),
        vsdx::Cell {
            v: Some(e.to_string()),
            f: Some(e.to_string()),
            ..vsdx::Cell::default()
        },
    ));
    sh.sheet
        .children
        .push(vsdx::model::SheetChild::Section(std::mem::take(&mut sec)));

    let mut ed = dc_core::Editor::new_blank();
    let page_id = ed.doc.pages[0].id;
    ed.doc.pages[0].shapes.push(sh);
    let mut app = App::with_doc_opt(None);
    app.ed = Some(ed);
    app.page_idx = 0;
    app.sel = Some((page_id, 1));
    let handles = app.selection_handles();
    let nurbs: Vec<_> = handles
        .iter()
        .filter(|h| {
            matches!(
                h.id,
                HandleId::GeoPoint {
                    cell: canvas::GeoCell::NurbsPt(_),
                    ..
                }
            )
        })
        .collect();
    assert_eq!(nurbs.len(), 2, "one handle per E group: {nurbs:?}");
    // Group 0 (1, 0.5) of the 4×2 bbox at origin (0,0): (4, 1).
    if let HandleId::GeoPoint {
        cell: canvas::GeoCell::NurbsPt(0),
        ..
    } = nurbs[0].id
    {
        assert!((nurbs[0].pos.0 - 4.0).abs() < 1e-9, "{}", nurbs[0].pos.0);
        assert!((nurbs[0].pos.1 - 1.0).abs() < 1e-9, "{}", nurbs[0].pos.1);
    } else {
        unreachable!()
    }
    // The row's own X/Y vertex handles stay (two per point row).
    let vertex = handles
        .iter()
        .filter(|h| {
            matches!(
                h.id,
                HandleId::GeoPoint {
                    cell: canvas::GeoCell::X | canvas::GeoCell::Y,
                    ..
                }
            )
        })
        .count();
    assert!(vertex >= 4, "MoveTo + NURBSTo X/Y handles: {vertex}");
}

// Dialogs must never block the UI thread; these tests drive the
// polling half directly (no real native dialog is ever spawned).

/// #132 (URS-1225): a sampled stroke becomes an editable shape —
/// the geometry rows land, the selection carries #137 vertex
/// handles for them, undo removes the shape.
#[test]
fn freeform_stroke_becomes_editable_geometry() {
    let ed = dc_core::Editor::new_blank();
    let page_id = ed.doc.pages[0].id;
    let mut app = App::with_doc_opt(None);
    app.ed = Some(ed);
    app.page_idx = 0;
    let stroke: Vec<(f64, f64)> = (0..=20)
        .map(|i| {
            let t = i as f64 / 20.0;
            (1.0 + t * 2.0, 2.0 + (t * std::f64::consts::PI).sin())
        })
        .collect();
    app.create_freeform(stroke);
    let page = &app.ed.as_ref().unwrap().doc.pages[0];
    assert_eq!(page.shapes.len(), 1, "the freeform shape exists");
    let s = &page.shapes[0];
    let geo = s.sheet.sections_named("Geometry");
    assert_eq!(geo.len(), 1, "one Geometry section");
    assert_eq!(geo[0].rows[0].t.as_deref(), Some("MoveTo"));
    assert!(geo[0].rows.len() >= 2, "at least one segment row");
    assert_eq!(app.debug_sel(), Some((page_id, s.id)), "selected");
    // Vertex handles for the point rows (#137) — editable.
    let handles = app.selection_handles();
    let vertex = handles
        .iter()
        .filter(|h| {
            matches!(
                h.id,
                HandleId::GeoPoint {
                    cell: canvas::GeoCell::X | canvas::GeoCell::Y,
                    ..
                }
            )
        })
        .count();
    assert!(vertex >= 4, "vertex handles on the freeform rows: {vertex}");
    // Undo removes the shape (one add-shape step).
    app.do_undo();
    let page = &app.ed.as_ref().unwrap().doc.pages[0];
    assert_eq!(page.shapes.len(), 0, "undo removes the shape");
}

/// #203: a spline/NURBS-authored CONNECTOR surfaces its
/// positional controls through the 1D handle branch — vertex
/// handles per SplineStart/SplineKnot/NURBSTo row (via the
/// HitFrame) plus NurbsPt handles for the E formula's interior
/// points.
#[test]
fn spline_connector_rows_get_handles() {
    let mut sh = vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        ..vsdx::model::Shape::default()
    };
    for (n, v) in [
        ("ObjType", 2.0),
        ("BeginX", 1.0),
        ("BeginY", 1.0),
        ("EndX", 5.0),
        ("EndY", 3.0),
        ("PinX", 3.0),
        ("PinY", 2.0),
        ("Width", 4.0),
        ("Height", 2.0),
        ("LocPinX", 2.0),
        ("LocPinY", 1.0),
    ] {
        sh.sheet.set_cell(n, vsdx::Cell::value(format!("{v}")));
    }
    // The E group (0.5, 1.0) = fractions of W=4/H=2 → local (2, 2)
    // → page (3, 3) through the identity-ish frame.
    let e = "NURBS(1, 3, 0, 0, 0.5,1,0,1)";
    let row = |ix: i64, t: &str, cells: Vec<(&str, f64)>| vsdx::model::Row {
        t: Some(t.into()),
        ix,
        cells: cells
            .into_iter()
            .map(|(n, v)| (n.to_string(), vsdx::Cell::value(format!("{v}"))))
            .collect(),
        ..vsdx::model::Row::default()
    };
    let mut sec = vsdx::model::Section {
        name: "Geometry".into(),
        ix: 0,
        ..vsdx::model::Section::default()
    };
    sec.rows = vec![
        row(1, "MoveTo", vec![("X", 0.0), ("Y", 0.0)]),
        row(
            2,
            "NURBSTo",
            vec![
                ("X", 4.0),
                ("Y", 2.0),
                ("A", 0.0),
                ("B", 1.0),
                ("C", 0.0),
                ("D", 1.0),
            ],
        ),
    ];
    let nurbs_row = &mut sec.rows[1];
    nurbs_row.cells.push((
        "E".to_string(),
        vsdx::Cell {
            v: Some(e.to_string()),
            f: Some(e.to_string()),
            ..vsdx::Cell::default()
        },
    ));
    sh.sheet
        .children
        .push(vsdx::model::SheetChild::Section(std::mem::take(&mut sec)));

    let ed = dc_core::Editor::new_blank();
    let page_id = ed.doc.pages[0].id;
    let mut app = App::with_doc_opt(None);
    app.ed = Some(ed);
    app.page_idx = 0;
    // The shape must be IN the doc for selection_handles: swap the
    // doc's blank shape out — simplest is to keep the fixture in a
    // second doc and copy the shape in.
    {
        let page = &mut app.ed.as_mut().unwrap().doc.pages[0];
        page.shapes.retain(|s| s.id != 1);
        page.shapes.push(sh);
    }
    app.sel = Some((page_id, 1));
    let handles = app.selection_handles();
    // The NURBSTo row's X/Y vertex handle + one NurbsPt per E
    // group.
    let nurbs_vertex = handles.iter().any(|h| {
        matches!(
            h.id,
            HandleId::GeoPoint {
                section_ix: 0,
                row_ix: 2,
                cell: canvas::GeoCell::X,
            }
        )
    });
    assert!(nurbs_vertex, "the NURBSTo endpoint handle exists");
    let pts: Vec<_> = handles
        .iter()
        .filter(|h| {
            matches!(
                h.id,
                HandleId::GeoPoint {
                    cell: canvas::GeoCell::NurbsPt(_),
                    ..
                }
            )
        })
        .collect();
    assert_eq!(pts.len(), 1, "one NurbsPt per E group: {pts:?}");
    // The interior point (2, 2) local → page through the frame
    // (Pin/LocPin identity here: origin (1,1), no rotation).
    assert!((pts[0].pos.0 - 3.0).abs() < 1e-6, "{}", pts[0].pos.0);
    assert!((pts[0].pos.1 - 3.0).abs() < 1e-6, "{}", pts[0].pos.1);
}

/// #187 slice 2: a ROTATED connector joins the crossing set the
/// canvas draws from — `page_jumps`, the same resolver as the
/// export and the reconciliation (#336); the Angle gate is gone;
/// the HitFrame polyline carries the rotated geometry, so it
/// crosses the axis-aligned line and hops.
#[test]
fn rotated_connector_joins_the_jump_lines() {
    let connector = |id: i64, pin: (f64, f64), w: f64, angle: f64| {
        let mut s = vsdx::model::Shape {
            id,
            type_: Some("Shape".into()),
            ..vsdx::model::Shape::default()
        };
        for (n, v) in [
            ("PinX", pin.0),
            ("PinY", pin.1),
            ("Width", w),
            ("Height", 0.0),
            ("LocPinX", w / 2.0),
            ("LocPinY", 0.0),
            ("Angle", angle),
            ("ObjType", 2.0),
        ] {
            s.sheet.set_cell(n, vsdx::Cell::value(format!("{v}")));
        }
        let mut sec = vsdx::model::Section {
            name: "Geometry".into(),
            ix: 0,
            ..vsdx::model::Section::default()
        };
        sec.rows = vec![
            vsdx::model::Row {
                t: Some("MoveTo".into()),
                ix: 1,
                cells: vec![
                    ("X".to_string(), vsdx::Cell::value("0")),
                    ("Y".to_string(), vsdx::Cell::value("0")),
                ],
                ..vsdx::model::Row::default()
            },
            vsdx::model::Row {
                t: Some("LineTo".into()),
                ix: 2,
                cells: vec![
                    ("X".to_string(), vsdx::Cell::value(format!("{w}"))),
                    ("Y".to_string(), vsdx::Cell::value("0")),
                ],
                ..vsdx::model::Row::default()
            },
        ];
        s.sheet.children.push(vsdx::model::SheetChild::Section(sec));
        s
    };
    let mut ed = dc_core::Editor::new_blank();
    ed.doc.pages[0]
        .shapes
        .push(connector(1, (3.0, 3.0), 4.0, 0.0));
    // The 45° rotated line through pin (3, 2.5) crosses the
    // horizontal at (3.5, 3), strictly inside both.
    ed.doc.pages[0].shapes.push(connector(
        2,
        (3.0, 2.5),
        2.8284271,
        std::f64::consts::FRAC_PI_4,
    ));
    let mut app = App::with_doc_opt(None);
    app.ed = Some(ed);
    app.page_idx = 0;
    let doc = &app.ed.as_ref().unwrap().doc;
    let jumps = dc::geom::page_jumps(doc, &doc.pages[0], &[]);
    assert_eq!(
        jumps.len(),
        1,
        "the rotated crossing hops once: {:?}",
        jumps
    );
    // And the crossing hops: the axis line (flatter) jumps.
    assert!(jumps[0].dir.1.abs() < 1e-6, "the axis line hops");
}

/// #336: the canvas overlay draws from THE crossing set — the same
/// `page_jumps` computation as the export and the reconciliation, never
/// a canvas-private re-crossing. A palette-index jumper (`LineColor`
/// value `2` = red, the [MS-VSDX] color table) hops in RED, not the
/// hex-fallback gray the old private builder drew; a connector on a
/// hidden layer leaves the set; hop for hop the overlay equals the
/// export; a zero radius paints nothing.
#[test]
fn canvas_jump_overlay_is_the_export_crossing_set() {
    let connector = |id: i64, pin: (f64, f64), w: f64, angle: f64, color: Option<&str>| {
        let mut s = vsdx::model::Shape {
            id,
            type_: Some("Shape".into()),
            ..vsdx::model::Shape::default()
        };
        for (n, v) in [
            ("PinX", pin.0),
            ("PinY", pin.1),
            ("Width", w),
            ("Height", 0.0),
            ("LocPinX", w / 2.0),
            ("LocPinY", 0.0),
            ("Angle", angle),
            ("ObjType", 2.0),
        ] {
            s.sheet.set_cell(n, vsdx::Cell::value(format!("{v}")));
        }
        if let Some(c) = color {
            s.sheet.set_cell("LineColor", vsdx::Cell::value(c));
        }
        let mut sec = vsdx::model::Section {
            name: "Geometry".into(),
            ix: 0,
            ..vsdx::model::Section::default()
        };
        sec.rows = vec![
            vsdx::model::Row {
                t: Some("MoveTo".into()),
                ix: 1,
                cells: vec![
                    ("X".to_string(), vsdx::Cell::value("0")),
                    ("Y".to_string(), vsdx::Cell::value("0")),
                ],
                ..vsdx::model::Row::default()
            },
            vsdx::model::Row {
                t: Some("LineTo".into()),
                ix: 2,
                cells: vec![
                    ("X".to_string(), vsdx::Cell::value(format!("{w}"))),
                    ("Y".to_string(), vsdx::Cell::value("0")),
                ],
                ..vsdx::model::Row::default()
            },
        ];
        s.sheet.children.push(vsdx::model::SheetChild::Section(sec));
        s
    };
    let mut ed = dc_core::Editor::new_blank();
    // The horizontal jumper carries the palette-index LineColor; the
    // 45° line through pin (3, 2.5) crosses it at (3.5, 3).
    ed.doc.pages[0]
        .shapes
        .push(connector(1, (3.0, 3.0), 4.0, 0.0, Some("2")));
    ed.doc.pages[0].shapes.push(connector(
        2,
        (3.0, 2.5),
        2.8284271,
        std::f64::consts::FRAC_PI_4,
        None,
    ));
    let mut app = App::with_doc_opt(None);
    app.ed = Some(ed);
    app.page_idx = 0;
    let radius = (0.0328084, 0.0328084);
    let fx = app.jump_fx(radius, &[]);
    assert_eq!(fx.len(), 1, "one hop on the crossing: {fx:?}");
    assert_eq!(
        fx[0].color,
        egui::Color32::from_rgb(255, 0, 0),
        "palette index 2 hops red, not the #424242 gray"
    );
    // Hop for hop, the overlay IS the export's crossing set: position,
    // ink color, and the hop's own half-chord — the axis radius the
    // ENGINE picked (widened on a merged hop, #421), one source for
    // every painter.
    let doc = &app.ed.as_ref().unwrap().doc;
    let page = &doc.pages[0];
    let export = dc::geom::page_jumps(doc, page, &[]);
    assert_eq!(fx.len(), export.len(), "no drift in the hop count");
    for (f, j) in fx.iter().zip(&export) {
        assert_eq!(f.at, j.at);
        // The under line repaints at ITS OWN crossing (== at on an
        // unmerged hop; the merged case keeps them apart, #421).
        assert_eq!(f.under_at, j.under_at);
        assert_eq!(
            f.color,
            egui::Color32::from_rgb(j.color.0, j.color.1, j.color.2)
        );
        // f32 width: the canvas carries the half-chord at f32 precision.
        assert!((f.radius_in as f64 - j.arc).abs() < 1e-7);
    }
    // A hidden-layer member leaves the crossing set — the list the
    // frame already hands the compositor is the list the overlay
    // skips.
    app.ed.as_mut().unwrap().doc.pages[0].shapes[1]
        .sheet
        .set_cell("LayerMember", vsdx::Cell::value("2"));
    let fx = app.jump_fx(radius, &[2]);
    assert!(fx.is_empty(), "a hidden under-line crosses nothing: {fx:?}");
    // Radius 0 paints nothing (the overlay's own gate).
    assert!(app.jump_fx((0.0, 0.0), &[]).is_empty());
}

#[test]
fn dialog_pending_keeps_polling() {
    let ctx = Context::default();
    let mut app = App::with_doc_opt(None);
    let (_tx, rx) = mpsc::channel::<Option<crate::platform::Picked>>();
    app.dialog = Some(PendingDialog::Open(rx));
    app.poll_dialog(&ctx);
    assert!(app.dialog.is_some(), "unanswered dialog stays pending");
}

#[test]
fn dialog_answered_open_consumes_result() {
    let ctx = Context::default();
    let mut app = App::with_doc_opt(None);
    let (tx, rx) = mpsc::channel::<Option<crate::platform::Picked>>();
    tx.send(Some(crate::platform::Picked::Path(PathBuf::from(
        "/nonexistent/x.vsdx",
    ))))
    .unwrap();
    app.dialog = Some(PendingDialog::Open(rx));
    app.poll_dialog(&ctx);
    assert!(app.dialog.is_none(), "answered dialog is consumed");
    // #224: the parse went to the worker — the opening status
    // shows, the poll lands the failure, the status flips.
    assert!(app.status.starts_with("Opening"), "status = {}", app.status);
    assert!(app.debug_loading_for_test());
    // The worker thread races this thread — pump the poll until the
    // result arrives (bounded; the failure path is fast).
    for _ in 0..2000 {
        if app.poll_loading().is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        app.status.starts_with("open failed"),
        "status = {}",
        app.status
    );
    assert!(!app.debug_loading_for_test());
}

#[test]
fn dialog_cancelled_is_silent() {
    let ctx = Context::default();
    let mut app = App::with_doc_opt(None);
    let (tx, rx) = mpsc::channel::<Option<crate::platform::Picked>>();
    tx.send(None).unwrap();
    app.dialog = Some(PendingDialog::SaveAs(rx));
    app.poll_dialog(&ctx);
    assert!(app.dialog.is_none());
    assert!(!app.dirty);
}

/// #32 W2.8 (CodeRabbit round 2): a template download that finishes
/// while a document-bound picker holds the document defers with the
/// gallery note — never a silent drop that leaves "Downloading…" up.
#[test]
fn template_download_defers_under_a_document_bound_picker() {
    let ctx = Context::default();
    let mut app = App::with_doc_opt(None);
    let (tx, rx) = mpsc::channel::<Result<(), String>>();
    tx.send(Ok(())).unwrap();
    app.tpl.download = Some(super::tpl::TplDownload {
        name: "Flowchart".into(),
        path: PathBuf::from("/tmp/flowchart.vsdx"),
        rx,
        superseded: false,
    });
    let (_pick_tx, pick) = mpsc::channel::<Option<crate::platform::Picked>>();
    app.dialog = Some(PendingDialog::DataSource(pick, 7));
    app.status = "Downloading…".into();
    app.poll_tpl(&ctx);
    assert!(app.tpl.download.is_none(), "the flight was consumed");
    assert!(
        app.status.contains("finished downloading"),
        "the deferral is reported: {}",
        app.status
    );
    assert!(app.loading.is_none(), "no load started under the picker");
    assert!(app.dialog.is_some(), "the picker is untouched");
}

/// #32 W2.8 (CodeRabbit round 3): a picked source path is kept exactly
/// — a path need not be UTF-8, and a refresh reads the file, not the
/// field's display of it — until the author edits the field.
#[cfg(unix)]
#[test]
fn picked_source_path_keeps_its_bytes_until_the_field_is_edited() {
    use std::os::unix::ffi::OsStringExt;
    let ctx = Context::default();
    let mut app = App::with_doc_opt(None);
    let picked = PathBuf::from(std::ffi::OsString::from_vec(b"/tmp/caf\xe9.csv".to_vec()));
    let (tx, rx) = mpsc::channel::<Option<crate::platform::Picked>>();
    tx.send(Some(crate::platform::Picked::Path(picked.clone())))
        .unwrap();
    app.dialog = Some(PendingDialog::DataSource(rx, 7));
    app.poll_dialog(&ctx);
    let src = app.external_data_sources.get(&7).expect("the pick landed");
    assert_eq!(src.read_path(), picked, "the read keeps the pick's bytes");
    assert!(
        src.path.contains('\u{FFFD}'),
        "the field shows the lossy display: {}",
        src.path
    );
    // An untouched field keeps the pick; an edit is the author's text.
    let src = app.external_data_sources.get_mut(&7).unwrap();
    let shown = src.path.clone();
    src.field_edited(&shown);
    assert_eq!(src.read_path(), picked, "no edit, the pick stands");
    src.path = "/tmp/typed.csv".into();
    src.field_edited(&shown);
    assert_eq!(src.read_path(), PathBuf::from("/tmp/typed.csv"));
}

/// #32 W2.8 (CodeRabbit round 1): the External Data window's source
/// browse is bound to what it was opened for — the pick lands on that
/// recordset, whichever one the window shows on return — and, like a
/// Save As, to the active document: a Window-menu activation and a
/// close wait the picker out. The sources named for a document travel
/// with it (recordset IDs collide across documents).
#[test]
fn data_source_picker_is_bound_to_its_recordset_and_document() {
    let ctx = Context::default();
    let mut app = App::with_doc_opt(None);
    app.do_new();
    app.path = PathBuf::from("/tmp/first.vsdx");
    app.stash_active_doc();
    app.do_new();
    app.path = PathBuf::from("/tmp/second.vsdx");
    assert_eq!(app.docs.len(), 1);

    // A pending source browse holds the active document.
    let (tx, rx) = mpsc::channel::<Option<crate::platform::Picked>>();
    app.dialog = Some(PendingDialog::DataSource(rx, 7));
    assert!(app.doc_bound_picker_pending());
    app.activate_doc(0);
    assert_eq!(
        app.path,
        PathBuf::from("/tmp/second.vsdx"),
        "the activation waited for the picker"
    );
    app.close_doc();
    assert_eq!(
        app.path,
        PathBuf::from("/tmp/second.vsdx"),
        "so did the close"
    );
    assert_eq!(app.docs.len(), 1, "nothing was stashed or dropped");

    // The pick lands on the recordset the Browse was opened for — not
    // the recordset the window shows now.
    app.external_data_rs = Some(9);
    tx.send(Some(crate::platform::Picked::Path(PathBuf::from(
        "/tmp/one.csv",
    ))))
    .unwrap();
    app.poll_dialog(&ctx);
    assert!(app.dialog.is_none());
    assert!(!app.doc_bound_picker_pending());
    assert_eq!(
        app.debug_data_sources_for_test(),
        vec![(7, "/tmp/one.csv".to_string())]
    );

    // Resolved, the activation goes through: the incoming document's
    // (empty) sources come in with it, and the shown recordset was
    // the other document's.
    app.activate_doc(0);
    assert_eq!(app.path, PathBuf::from("/tmp/first.vsdx"));
    assert!(
        app.external_data_sources.is_empty(),
        "the outgoing document's source did not carry over"
    );
    assert_eq!(app.external_data_rs, None);
    // Back again: the second document's source is where it was left.
    app.activate_doc(0);
    assert_eq!(app.path, PathBuf::from("/tmp/second.vsdx"));
    assert_eq!(
        app.debug_data_sources_for_test(),
        vec![(7, "/tmp/one.csv".to_string())]
    );
    // A close promotes the other document with ITS sources.
    app.close_doc();
    assert_eq!(app.path, PathBuf::from("/tmp/first.vsdx"));
    assert!(
        app.external_data_sources.is_empty(),
        "the closed document's sources went with it"
    );
}

#[test]
fn new_doc_from_nothing_creates_blank() {
    let mut app = App::with_doc_opt(None);
    assert!(app.ed.is_none());
    app.do_new();
    let ed = app.ed.as_ref().expect("blank doc opened");
    assert_eq!(ed.doc.pages.len(), 1);
    assert_eq!(ed.doc.pages[0].name, "Page-1");
    assert!(!app.dirty);
    assert!(app.path.as_os_str().is_empty());
}

#[test]
fn new_doc_with_dirty_state_prompts_instead_of_discarding() {
    let mut app = App::with_doc_opt(None);
    app.do_new();
    assert!(app.ed.is_some());
    app.dirty = true;
    app.do_new();
    assert!(app.confirm_new, "dirty doc must prompt, not discard");
    assert!(app.ed.is_some(), "document stays open while prompting");
    // Discard proceeds; Cancel keeps it.
    app.start_new();
    assert!(!app.confirm_new);
    assert!(!app.dirty);
}

// Recent-files (MRU) wiring: successful loads/saves record, failed
// ones must not (GitHub #16).

#[test]
fn opening_a_file_records_it_in_recent() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("recent-src.vsdx");
    Editor::new_blank().save_as(&p).unwrap();
    let mut app = App::with_doc_opt(None);
    app.debug_load_sync_for_test(&p);
    assert_eq!(
        app.debug_recent(),
        std::slice::from_ref(&p),
        "successful open records the path"
    );
    // Re-opening moves it to the (single) front.
    app.debug_load_sync_for_test(&p);
    assert_eq!(app.debug_recent(), &[p]);
}

#[test]
fn failed_open_does_not_record() {
    let mut app = App::with_doc_opt(None);
    app.debug_load_sync_for_test(&PathBuf::from("/nonexistent/missing.vsdx"));
    assert!(
        app.debug_recent().is_empty(),
        "a failed open must not record anything"
    );
}

#[test]
fn corrupt_package_open_surfaces_an_error_and_pollutes_nothing() {
    // #97 item 8: a truncated/garbage .vsdx must degrade to a
    // status error — never a panic — and leave the session state
    // (recent files, the open document) untouched.
    let tmp = tempfile::tempdir().unwrap();
    let bad = tmp.path().join("corrupt.vsdx");
    std::fs::write(&bad, b"this is not a zip archive at all").unwrap();
    let mut app = App::with_blank();
    app.debug_load_sync_for_test(&bad);
    assert!(
        app.status.starts_with("open failed"),
        "status = {}",
        app.status
    );
    assert!(
        !app.debug_recent()
            .iter()
            .any(|p| p.ends_with("corrupt.vsdx")),
        "a corrupt open must not be recorded in recent files"
    );
    assert!(app.ed.is_some(), "the previously open document survives");
}

#[test]
fn saving_records_the_saved_path() {
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_blank();
    let p = tmp.path().join("saved.vsdx");
    app.save_to(&p);
    assert_eq!(
        app.debug_recent(),
        &[p],
        "successful save-as records the path"
    );
    assert!(!app.dirty, "save clears the dirty flag");
}

// EventDblClick classification (GitHub #20): OPENTEXTWIN and
// DEFAULTEVENT open the text editor, no formula / No Formula keeps
// Visio's default (edit text), everything else defers.

#[test]
fn dbl_click_classifier_opens_text_for_default_formulas() {
    for f in [
        None,
        Some(""),
        Some("   "),
        Some("No Formula"),
        Some("  no formula "),
        Some("OPENTEXTWIN()"),
        Some("opentextwin()"),
        Some("DEFAULTEVENT()"),
    ] {
        assert_eq!(
            classify_dbl_click(f),
            DblClick::OpenText,
            "formula {f:?} must open the text editor"
        );
    }
}

#[test]
fn dbl_click_classifier_defers_other_formulas() {
    for f in [
        Some("RUNADDON(\"MyMacro\")"),
        Some("RUNMACRO(\"ThisDocument.m\")"),
        Some("GOTOPAGE(\"Page-2\")"),
        Some("DONOTHING()"),
        Some("OPENSHEETWINDOW()"),
    ] {
        match classify_dbl_click(f) {
            DblClick::Deferred(msg) => assert!(
                msg.contains(f.unwrap()),
                "deferral message names the formula: {msg}"
            ),
            other => panic!("formula {f:?} must defer, got {other:?}"),
        }
    }
}

/// A shape with `EventDblClick = RUNADDON(…)`: double-click reports
/// the deferral and opens no editor; with no formula the editor opens.
#[test]
fn dbl_click_honors_the_event_cell() {
    fn app_with_event_formula(f: Option<&str>) -> (App, i64) {
        let mut app = App::with_blank();
        let page_id = app.page_id().unwrap();
        let mut sh = vsdx::model::Shape {
            id: 42,
            ..Default::default()
        };
        for (n, v) in [
            ("PinX", "4.0"),
            ("PinY", "5.5"),
            ("Width", "2.0"),
            ("Height", "1.0"),
        ] {
            sh.sheet.set_cell(n, vsdx::Cell::value(v));
        }
        if let Some(f) = f {
            sh.sheet.set_cell(
                "EventDblClick",
                vsdx::Cell {
                    f: Some(f.into()),
                    ..Default::default()
                },
            );
        }
        app.apply(dc_core::commands::AddShape {
            page: page_id,
            parent: None,
            shape: sh,
        });
        (app, 42)
    }

    // No EventDblClick cell: Visio's default — open the editor.
    let (mut app, sid) = app_with_event_formula(None);
    app.on_canvas_dbl_click((4.0, 5.5));
    let sess = app.text_edit.as_ref().expect("default opens the editor");
    assert_eq!((sess.page, sess.shape), (app.page_id().unwrap(), sid));
    assert_eq!(sess.draft, "", "draft seeds from the shape's text");
    app.end_text_edit(true);
    assert!(app.text_edit.is_none(), "a no-change exit applies nothing");

    // RUNADDON: deferral status, no editor.
    let (mut app, _) = app_with_event_formula(Some("RUNADDON(\"x\")"));
    app.on_canvas_dbl_click((4.0, 5.5));
    assert!(app.text_edit.is_none(), "RUNADDON must not open the editor");
    assert!(
        app.status.contains("EventDblClick") && app.status.contains("RUNADDON"),
        "status explains the deferral: {}",
        app.status
    );

    // Double-click on empty page: nothing happens.
    let (mut app, _) = app_with_event_formula(None);
    app.on_canvas_dbl_click((0.1, 0.1));
    assert!(
        app.text_edit.is_none(),
        "empty page double-click is a no-op"
    );
}

/// #656: a refused text commit keeps the session, the draft AND the
/// editing view — and every transition that would replace the editor
/// (window activation, close, open, page switch, blank New) is
/// DECLINED until the draft commits or is abandoned: a surviving
/// session must never resolve its page/shape IDs against a different
/// editor. Fixing the draft lets every transition through again.
#[test]
fn a_refused_text_commit_stops_the_document_transitions() {
    let mut app = App::with_doc_opt(None);
    app.do_new();
    app.path = PathBuf::from("/tmp/first.vsdx");
    app.stash_active_doc();
    app.do_new();
    app.path = PathBuf::from("/tmp/second.vsdx");
    assert_eq!(app.docs.len(), 1);

    // A shape to edit in the ACTIVE (second) document, its existing
    // text differing from the draft about to refuse.
    let page_id = app.page_id().unwrap();
    let mut sh = vsdx::model::Shape {
        id: 42,
        ..Default::default()
    };
    for (n, v) in [
        ("PinX", "4.0"),
        ("PinY", "5.5"),
        ("Width", "2.0"),
        ("Height", "1.0"),
    ] {
        sh.sheet.set_cell(n, vsdx::Cell::value(v));
    }
    sh.sheet.text = Some("ok".into());
    app.apply(dc_core::commands::AddShape {
        page: page_id,
        parent: None,
        shape: sh,
    });

    // The draft carries what the XML door refuses (#616); the entry
    // zoom stands in for the one the central panel applies.
    assert!(app.begin_text_edit(42, "\u{1}".into()));
    app.view.zoom = 4.0;
    assert!(!app.end_text_edit(true), "the commit refuses");
    assert!(app.text_edit.is_some(), "the draft survives the refusal");
    assert_eq!(app.view.zoom, 4.0, "the editing view survives with it");

    // Window activation: declined — the incoming document stays in
    // the list and the active one keeps the live draft.
    app.activate_doc(0);
    assert_eq!(
        app.path,
        PathBuf::from("/tmp/second.vsdx"),
        "the activation stopped — the draft stays with its document"
    );
    assert_eq!(app.docs.len(), 1, "nothing was dropped from the list");
    assert!(app.text_edit.is_some());

    // Close: declined the same way.
    app.close_doc();
    assert_eq!(app.path, PathBuf::from("/tmp/second.vsdx"));
    assert!(app.text_edit.is_some(), "the close stopped too");

    // Open: refused — no editor lands.
    let fresh = dc_core::Editor::new_blank().doc;
    assert!(!app.finish_load("/tmp/third.vsdx".into(), Ok(fresh), None));
    assert_eq!(app.path, PathBuf::from("/tmp/second.vsdx"));
    assert!(app.text_edit.is_some(), "the open was refused");

    // A RESTORE flight is refused the same way, and its landing must
    // not survive the refusal (CodeRabbit round 2): a landing left
    // standing would rebind the NEXT successful open to the
    // recovery's original path — a Save there would overwrite the
    // recovery's file. The entry re-offers instead (#213).
    let dir = std::env::temp_dir().join(format!("dc-656-restore-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let snapshot = dir.join("doc.autorecover.vsdx");
    std::fs::write(&snapshot, b"not-a-real-package").unwrap();
    let original = dir.join("original.vsdx");
    std::fs::write(
        dir.join("doc.autorecover.json"),
        format!(r#"{{"version":1,"original":"{}"}}"#, original.display()),
    )
    .unwrap();
    let entries = crate::autorecover::scan(std::slice::from_ref(&dir));
    assert_eq!(entries.len(), 1, "the synthetic snapshot scans in");
    let entry = entries.into_iter().next().unwrap();
    app.restore_landing = Some(crate::autorecover::RestoreLanding {
        original: Some(original.clone()),
        entry: entry.clone(),
    });
    assert!(!app.finish_load(snapshot.clone(), Ok(dc_core::Editor::new_blank().doc), None));
    assert!(
        app.restore_landing.is_none(),
        "the refused flight aborted its landing"
    );
    assert_eq!(
        app.recoveries,
        vec![entry],
        "the recovery entry is re-offered"
    );
    // The landing never poisons a later open: the draft still
    // refuses, and the abort above is the only thing that stood
    // between the recovery's original path and the next document.
    assert!(!app.finish_load(
        "/tmp/fourth.vsdx".into(),
        Ok(dc_core::Editor::new_blank().doc),
        None
    ));
    assert!(app.restore_landing.is_none());
    std::fs::remove_dir_all(&dir).unwrap();

    // The blank-New gate: declined.
    app.do_new();
    assert_eq!(app.path, PathBuf::from("/tmp/second.vsdx"));
    assert!(app.text_edit.is_some(), "the New stopped too");

    // The page switch: declined (a second page exists to switch to)
    // — and the switch now SAYS so (#656, PR #659 round).
    assert!(app.apply(dc_core::commands::AddPage::new("Page-2")));
    assert!(!app.switch_page(1), "the switch reports its refusal");
    assert_eq!(app.page_idx, 0, "the page switch stopped");
    assert!(app.text_edit.is_some());

    // The slide-show entry: refused the same way (PR #659 round) —
    // the show's canvas is gone, the same editor-replacement class;
    // the show never starts behind a refused draft.
    app.enter_slideshow(crate::ribbon::ShowFrom::First);
    assert!(app.slideshow.is_none(), "the show entry was refused");
    assert!(app.text_edit.is_some(), "the draft survives it");

    // The find navigation: a match on the second page is DECLINED —
    // no page switch, no selection, no zoom ride the refusal.
    let page2 = app.ed.as_ref().unwrap().doc.pages[1].id;
    let sel_before = app.sel;
    let zoom_before = app.zoom_selection_pending;
    app.tellme_goto_match(&dc_core::FindMatch {
        page: page2,
        shape: 42,
        target: dc_core::FindTarget::Text { start: 0, len: 1 },
    });
    assert_eq!(app.page_idx, 0, "the find navigation stopped");
    assert_eq!(app.sel, sel_before, "no selection rode the refusal");
    assert_eq!(
        app.zoom_selection_pending, zoom_before,
        "no zoom rode the refusal"
    );
    assert!(app.text_edit.is_some());

    // Fixing the draft lets everything through: the commit lands, the
    // view restores, and the activation proceeds.
    app.text_edit.as_mut().unwrap().draft = "fixed".into();
    assert!(app.end_text_edit(true), "the fixed draft commits");
    assert!(app.text_edit.is_none());
    assert_eq!(app.view.zoom, 1.0, "the ended session restores the view");
    let text = app
        .ed
        .as_ref()
        .unwrap()
        .doc
        .pages
        .iter()
        .find(|p| p.id == page_id)
        .and_then(|p| vsdx::model::find_shape_by_id(&p.shapes, 42))
        .and_then(|s| s.sheet.text.clone())
        .unwrap_or_default();
    assert_eq!(text, "fixed", "the cleaned draft is the shape's text");
    app.activate_doc(0);
    assert_eq!(
        app.path,
        PathBuf::from("/tmp/first.vsdx"),
        "the activation goes through once the draft is gone"
    );
}

/// A stencil placement consumes its click pair: the double-click
/// completing it must not open an editor over the placed shape,
/// while a later, separate double-click works normally.
#[test]
fn dbl_click_after_stencil_placement_defers_to_the_placement() {
    let mut app = App::with_blank();
    let master = app
        .ed
        .as_ref()
        .unwrap()
        .doc
        .masters
        .first()
        .map(|m| m.id)
        .unwrap();
    app.stencil.armed = Some((StencilId::Document, master));
    app.on_canvas_click((4.0, 5.0), false, false);
    assert_eq!(app.debug_shape_count(), 1, "armed master placed on click");
    assert!(app.placed_last_click);

    app.on_canvas_dbl_click((4.0, 5.0));
    assert!(
        app.text_edit.is_none(),
        "the placement's click pair must not open an editor"
    );
    assert_eq!(app.debug_shape_count(), 1, "exactly one placement");

    app.on_canvas_dbl_click((4.0, 5.0));
    assert!(
        app.text_edit.is_some(),
        "a later double-click on the placed shape opens the editor"
    );
}

/// #389: the frame's jump overlay is cached — an idle frame reuses the
/// last pass while the document version, the page, the hidden layers
/// and the radii are unchanged, and any edit (a version bump) recomputes.
/// The per-frame recomputation ran the backdrop walk for every hop on
/// every frame (tens of seconds per frame on large pages).
#[test]
fn jump_overlay_is_cached_until_the_document_changes() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dc/tests/fixtures/b01-linejumps.vsdx");
    let mut app = App::with_doc(&path);
    let r = {
        let doc = &app.ed.as_ref().unwrap().doc;
        crate::connectors::jump_radii_in(doc, &doc.pages[app.page_idx])
    };
    let fresh = app.jump_fx_cached(r, &[]);
    assert!(!fresh.is_empty(), "the fixture page has hops");
    // Poison the stored pass: an unchanged key must serve it as is.
    let key = app.jump_fx_cache.as_ref().unwrap().0.clone();
    app.jump_fx_cache = Some((key, Vec::new()));
    assert!(
        app.jump_fx_cached(r, &[]).is_empty(),
        "an idle frame reuses the pass"
    );
    // Any key change recomputes: other hidden layers, other radii, an
    // edit.
    assert_eq!(app.jump_fx_cached(r, &[999]).len(), fresh.len());
    app.jump_fx_cache = Some((app.jump_fx_cache.as_ref().unwrap().0.clone(), Vec::new()));
    app.simulate_edit_for_test();
    assert_eq!(
        app.jump_fx_cached(r, &[999]).len(),
        fresh.len(),
        "an edit recomputes"
    );
    // A test hook that writes geometry outside the command layer bumps
    // the version too (CodeRabbit on PR #391).
    let (pid, sid) = {
        let doc = &app.ed.as_ref().unwrap().doc;
        let page = &doc.pages[app.page_idx];
        (page.id, page.shapes[0].id)
    };
    app.jump_fx_cache = Some((app.jump_fx_cache.as_ref().unwrap().0.clone(), Vec::new()));
    app.debug_set_geo_row_for_test(pid, sid, 0, 1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]);
    assert!(
        !app.jump_fx_cached(r, &[999]).is_empty(),
        "a hook write recomputes"
    );
    // The index-backed pass matches the per-hop lookup it replaced.
    let doc = &app.ed.as_ref().unwrap().doc;
    let page = &doc.pages[app.page_idx];
    let jumps = dc::geom::page_jumps(doc, page, &[]);
    assert_eq!(fresh.len(), jumps.len(), "one effect per hop");
    for (fx, j) in fresh.iter().zip(&jumps) {
        let (gr, gg, gb) = dc::svg::backdrop_color_at(doc, page, j.at, j.jumper, &[]);
        assert_eq!(fx.gap_color, egui::Color32::from_rgb(gr, gg, gb));
    }
}

/// PR #415 review: the background-underlay chain shares the JOINT
/// texture budget with the foreground layers — the chain degrades
/// against what the store holds (the starvation math is pinned by
/// `pages::tests::underlay_chain_ppi_shares_the_joint_budget`; it
/// only binds on real devices, where the 8192 ceiling and a fat
/// foreground push the chain past the budget), and the bytes the
/// chain RETAINS are re-reserved so the store's own degradation sees
/// them. This test pins the wiring end-to-end: the builder lands the
/// chain at full density when the budget is healthy, and its live
/// bytes land in the store's reservation.
#[test]
fn underlay_chain_reserves_its_bytes_against_the_store_budget() {
    let mut app = App::with_blank();
    // One background page under the current page (no PageWidth cells
    // → the builder's 8.5×11 defaults; an empty page renders its
    // paper, which is all the raster needs).
    let doc = vsdx::Document {
        pages: vec![
            vsdx::model::Page {
                id: 0,
                name: "BG".into(),
                ..Default::default()
            },
            vsdx::model::Page {
                id: 1,
                name: "FG".into(),
                attrs: vec![("BackPage".to_string(), "0".to_string())],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    app.ed = Some(dc_core::Editor::new(doc));
    app.page_idx = 1;
    let ctx = egui::Context::default();
    let out = app.build_bg_underlays(&ctx);
    assert_eq!(out.len(), 1, "the chain's one background still lands");
    // A healthy budget keeps full density: 8.5 in at 96 ppi ≈ 816 px
    // (the early return never touches the ppi).
    let [w, h] = app.bg_underlays[0].3.resolution();
    assert!(w > 700 && h > 900, "full-density underlay: {w}×{h}");
    // The chain's landed bytes are re-reserved for the foreground's
    // next degradation decision — the store sees exactly what the
    // retained handles hold.
    let held = (w * h * 4) as u64;
    assert_eq!(
        app.layers.reserved_bytes_for_test(),
        held,
        "the held reservation matches the texture's own bytes"
    );
    // Rebuilding is stable: the cache hit keeps the texture and the
    // reservation idempotent.
    let out = app.build_bg_underlays(&ctx);
    assert_eq!(out.len(), 1);
    assert_eq!(app.bg_underlays[0].3.resolution(), [w, h]);
    assert_eq!(app.layers.reserved_bytes_for_test(), held);
    // Dropping the background (attrs change) empties the chain, and
    // the reservation follows it to zero — a stale reservation would
    // starve the foreground forever.
    app.ed.as_mut().unwrap().doc.pages[1].attrs.clear();
    let out = app.build_bg_underlays(&ctx);
    assert!(out.is_empty(), "no chain, no underlays");
    assert_eq!(
        app.layers.reserved_bytes_for_test(),
        0,
        "the reservation drops with the chain"
    );
}

/// #454 C8: an open palette popup is an app-owned surface — keytips
/// refuse to arm over it (`shell_surface_open`), the rule every
/// dialog and app popup follows.
#[test]
fn open_palette_refuses_keytip_arming() {
    let mut app = App::with_doc_opt(None);
    app.do_new();
    assert!(!app.shell_surface_open(), "no surface without a palette");
    app.palette_open = Some(ColorTarget::Fill);
    assert!(
        app.shell_surface_open(),
        "the open palette popup refuses Alt arming"
    );
}
