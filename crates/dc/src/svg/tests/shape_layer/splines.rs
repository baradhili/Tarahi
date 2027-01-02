//! NURBS/spline rows: goldens, the evaluated curve, E-formula rendering, and fractional controls in the master frame.

use super::*;

/// #72 + #199 + #185: arrowheads render per value at their
/// measured physical sizes — each gallery entry emits its own
/// head group matching the 600 dpi Visio print (open heads 14–22
/// stroke, the dimension set composes ticks with rings/dots, 12
/// is the single wide V, 43 the double chevron), the head scales
/// with the LineWeight + C[size] unit law, and 0/46–50 emit none.
/// #218 review round: fractional NURBS controls (xType/yType = 0)
/// in the MASTER frame scale exactly once — a fraction lands at
/// gx·W instance units (gx·mw master units through the one
/// master→instance scale), never the old gx·W·scale. A degree-1
/// NURBS flattens through its control points, so the emitted
/// path pins them.
#[test]
fn nurbs_fractional_controls_scale_once_in_master_frame() {
    // Master: a 2×2 canvas; a degree-1 NURBS whose interior
    // controls sit at x fractions 0.5 and 0.75, y fraction 0.5.
    let mut mroot = Shape {
        id: 1,
        ..Shape::default()
    };
    for (n, v) in [("Width", "2"), ("Height", "2")] {
        mroot.sheet.set_cell(n, Cell::value(v));
    }
    mroot.sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".into(),
        ix: 0,
        rows: vec![
            Row {
                ix: 1,
                t: Some("MoveTo".into()),
                cells: vec![
                    ("X".into(), Cell::value("0")),
                    ("Y".into(), Cell::value("0")),
                ],
                ..Row::default()
            },
            Row {
                ix: 2,
                t: Some("NURBSTo".into()),
                cells: vec![
                    ("X".into(), Cell::value("2")),
                    ("Y".into(), Cell::value("2")),
                    ("A".into(), Cell::value("2")),
                    ("B".into(), Cell::value("1")),
                    ("C".into(), Cell::value("0")),
                    ("D".into(), Cell::value("1")),
                    (
                        "E".into(),
                        Cell {
                            v: Some("NURBS(3, 1, 0, 0, 0.5,0.5,1,1, 0.75,0.5,2,1)".into()),
                            ..Cell::default()
                        },
                    ),
                ],
                ..Row::default()
            },
        ],
        ..Section::default()
    }));
    let doc = Document {
        masters: vec![vsdx::model::Master {
            id: 7,
            shapes: vec![mroot],
            ..vsdx::model::Master::default()
        }],
        ..Document::default()
    };
    // Instance: 4×2 — double the master width, equal height.
    let mut inst = Shape {
        id: 9,
        master: Some(7),
        ..Shape::default()
    };
    for (n, v) in [
        ("PinX", "3"),
        ("PinY", "3"),
        ("Width", "4"),
        ("Height", "2"),
        ("LocPinX", "0"),
        ("LocPinY", "0"),
    ] {
        inst.sheet.set_cell(n, Cell::value(v));
    }
    let chain: Vec<&Shape> = Vec::new();
    let mut out = String::new();
    render_shape(
        &doc,
        None,
        &inst,
        8.5,
        &chain,
        "",
        None,
        None,
        None,
        None,
        (0.0, 0.0),
        &mut out,
    );
    // The controls land at gx·W: 0.5 → 2.0 and 0.75 → 3.0; the y
    // fraction 0.5 of H=2 → 1.0 (emitted negated). The old
    // double-scale put them at 4.0 and 6.0.
    assert!(
        out.contains("2.00000 -1.00000"),
        "control 1 (0.5·W) missing: {out}"
    );
    assert!(
        out.contains("3.00000 -1.00000"),
        "control 2 (0.75·W) missing: {out}"
    );
    assert!(
        !out.contains("6.00000"),
        "double-scaled control leaked: {out}"
    );
}

/// #203: the golden fixture page — (1) a SplineStart+2×SplineKnot
/// cubic, (2) a NURBSTo with uniform weights, (3) a NURBSTo with
/// NON-uniform weights (the rational case the chord approximates
/// wrongly). Committed as an SVG golden; regenerate with
/// UPDATE_SPLINE_GOLDENS=1.
#[test]
fn spline_nurbs_goldens() {
    // 1. the spline: MoveTo(0,0), SplineStart (second control
    //    point) with knots 0/0.3/1 degree 3, knots at 0.6/1.
    let mut spline = shape_at(1, (2.0, 2.0), 4.0, 2.0, 0.0);
    push_geo(
        &mut spline,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(
                2,
                "SplineStart",
                &[
                    ("X", 1.0),
                    ("Y", 1.5),
                    ("A", 0.3),
                    ("B", 0.0),
                    ("C", 1.0),
                    ("D", 3.0),
                ],
            ),
            geo_row(3, "SplineKnot", &[("X", 2.5), ("Y", 0.4), ("A", 0.6)]),
            geo_row(4, "SplineKnot", &[("X", 4.0), ("Y", 2.0), ("A", 1.0)]),
        ],
    );
    // 2. NURBS uniform: M(0,0) → NURBSTo(4,2), interior points
    //    (1.2, 1.6) and (2.8, 0.2), weights 1.
    let mut nurbs_u = shape_at(2, (7.0, 2.0), 4.0, 2.0, 0.0);
    push_geo(
        &mut nurbs_u,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            nurbs_row(2, 4.0, 2.0, "NURBS(1, 3, 0, 0, 1.2,1.6,0,1, 2.8,0.2,0,1)"),
        ],
    );
    // 3. NURBS rational: the same geometry with the middle
    //    control weighted 2 — the belly pulls toward that point.
    let mut nurbs_r = shape_at(3, (12.0, 2.0), 4.0, 2.0, 0.0);
    push_geo(
        &mut nurbs_r,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            nurbs_row(2, 4.0, 2.0, "NURBS(1, 3, 0, 0, 1.2,1.6,0,2, 2.8,0.2,0,1)"),
        ],
    );
    let (doc, page) = page_fixture(vec![spline, nurbs_u, nurbs_r]);
    let svg = render_page(&doc, &page).unwrap();

    let regenerate = std::env::var("UPDATE_SPLINE_GOLDENS").is_ok();
    let golden_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/goldens/spline_nurbs.svg");
    if regenerate {
        let _ = std::fs::create_dir_all(golden_path.parent().unwrap());
        std::fs::write(&golden_path, &svg).unwrap();
    }
    let golden = std::fs::read_to_string(&golden_path)
        .expect("the spline/NURBS golden exists (regenerate with UPDATE_SPLINE_GOLDENS=1)");
    // Git's autocrlf normalizes text files to CRLF on Windows
    // checkouts; the renderer emits LF. Compare newline-normalized.
    let norm = |s: &str| s.replace('\r', "");
    assert_eq!(
        norm(&svg).trim(),
        norm(&golden).trim(),
        "the spline/NURBS golden drifted — if the change is intended, \
         regenerate with UPDATE_SPLINE_GOLDENS=1 and review the diff"
    );
    // Each curve emits a multi-point polyline well above the
    // chord: count `L` segments (16 per knot span, >8 per curve).
    let segments = svg.match_indices("L ").count();
    assert!(
        segments > 24,
        "three flattened curves produce many segments: {segments}"
    );
}

/// #188: SplineStart + SplineKnot rows render the EVALUATED
/// B-spline — a multi-segment path that leaves the control-point
/// chord — not the v0.2 single chord.
#[test]
fn spline_rows_render_the_evaluated_curve() {
    let mut s = shape_at(1, (2.0, 2.0), 4.0, 2.0, 0.0);
    // P0=(0,0); P1=SplineStart (1,1); P2/P3=SplineKnots; cubic.
    push_geo(
        &mut s,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(
                2,
                "SplineStart",
                &[
                    ("X", 1.0),
                    ("Y", 1.5),
                    ("A", 0.4),
                    ("B", 0.0),
                    ("C", 1.0),
                    ("D", 3.0),
                ],
            ),
            geo_row(3, "SplineKnot", &[("X", 2.0), ("Y", 0.5), ("A", 0.6)]),
            geo_row(4, "SplineKnot", &[("X", 4.0), ("Y", 2.0), ("A", 1.0)]),
        ],
    );
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    let path = svg.match_indices("L ").count();
    assert!(
        path > 8,
        "the spline flattens to many segments, not a chord: {} L segments",
        path
    );
    // The ink leaves the P0→P3 chord (the S bulge through P1/P2).
    // The chord from (0,0) to (4,2): at x=2 the chord y is 1; the
    // spline's belly passes well below (through ~(2, 0.9±)) — assert
    // some emitted coordinate off the chord line instead of exact.
    let off = svg
        .match_indices("L ")
        .map(|(i, _)| &svg[i + 2..i + 30])
        .filter_map(|seg| {
            let mut it = seg.split_whitespace();
            let x: f64 = it.next()?.parse().ok()?;
            let y: f64 = it.next()?.parse().ok()?;
            Some((x, y))
        })
        .find(|(x, y)| (0.5 * x + 2.0 - y).abs() > 0.05);
    assert!(off.is_some(), "some flattened point leaves the chord");
}

/// #188: the corpus NURBSTo row (E = NURBS(...) with the row-cell
/// frame) renders off its chord — the v0.2 single chord is gone.
#[test]
fn nurbs_to_row_renders_from_the_e_formula() {
    let mut s = shape_at(1, (2.0, 2.0), 4.0, 2.0, 0.0);
    let e = "NURBS(1, 3, 0, 0, 0.35,0.9,0,1, 0.65,0.1,0,1)";
    push_geo(
        &mut s,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(
                2,
                "NURBSTo",
                &[
                    ("X", 4.0),
                    ("Y", 2.0),
                    ("A", 0.0),
                    ("B", 1.0),
                    ("C", 0.0),
                    ("D", 1.0),
                ],
            ),
        ],
    );
    // The E cell with its formula text.
    {
        let sec = s
            .sheet
            .children
            .iter_mut()
            .find_map(|c| match c {
                SheetChild::Section(sec) if sec.name == "Geometry" => Some(sec),
                _ => None,
            })
            .unwrap();
        let r2 = sec.rows.iter_mut().find(|r| r.ix == 2).unwrap();
        r2.cells.push((
            "E".to_string(),
            Cell {
                v: Some(e.to_string()),
                f: Some(e.to_string()),
                ..Cell::default()
            },
        ));
    }
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    let segments = svg.match_indices("L ").count();
    assert!(
        segments > 8,
        "the NURBS flattens to many segments: {segments}"
    );
    // Interior points (0.35·4=1.4, 0.9·2=1.8) and (2.6, 0.2) pull
    // the curve off the (0,0)→(4,2) chord; some emitted point must
    // sit off it (chord: y = 0.5x).
    let off = svg
        .match_indices("L ")
        .map(|(i, _)| &svg[i + 2..i + 30])
        .filter_map(|seg| {
            let mut it = seg.split_whitespace();
            let x: f64 = it.next()?.parse().ok()?;
            let y: f64 = it.next()?.parse().ok()?;
            Some((x, y))
        })
        .find(|(x, y)| (0.5 * x + 2.0 - y).abs() > 0.05);
    assert!(off.is_some(), "some flattened point leaves the chord");
}
