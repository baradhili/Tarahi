//! Corner rounding and polyline rendering: rounding formulas, vertex walks, endpoint skips, and master inheritance.

use super::*;

/// An instance PolylineTo row without its own A cell takes the
/// master's POLYLINE() text; absolute vertices scale master →
/// instance like X/Y (CodeRabbit on PR #329).
#[test]
fn polyline_to_inherits_the_master_polyline_text() {
    let poly_row = |x: f64, a: Option<&str>| {
        let mut r = geo_row(2, "PolylineTo", &[("X", x), ("Y", 0.0)]);
        if let Some(a) = a {
            r.cells.push((
                "A".into(),
                Cell {
                    v: Some(a.into()),
                    ..Cell::default()
                },
            ));
        }
        r
    };
    let mut master = shape_at(1, (1.0, 0.5), 2.0, 1.0, 0.0);
    push_geo(
        &mut master,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            poly_row(2.0, Some("POLYLINE(1, 1, 0,1, 2,1)")),
        ],
    );
    let mut inst = shape_at(1, (4.0, 5.0), 4.0, 1.0, 0.0);
    inst.master = Some(7);
    push_geo(
        &mut inst,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            poly_row(4.0, None),
        ],
    );
    let (mut doc, page) = page_fixture(vec![inst]);
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![master],
        ..vsdx::model::Master::default()
    });
    let svg = render_page(&doc, &page).unwrap();
    assert!(
        svg.contains("L 0.00000 -1.00000 L 4.00000 -1.00000 L 4.00000 -0.00000"),
        "the master's vertices, stretched to the instance width: {svg}"
    );
}

/// A last vertex on the endpoint leaves no zero-length segment, so
/// the end tangent and the arrowheads survive (CodeRabbit on PR
/// #329).
#[test]
fn polyline_to_skips_a_vertex_on_its_endpoint() {
    // One copy of the endpoint, and several trailing copies
    // (Greptile on PR #329).
    for text in [
        "POLYLINE(1, 1, 1,0, 1,1)",
        "POLYLINE(1, 1, 1,0, 1,1, 1,1, 1,1)",
    ] {
        let mut s = shape_at(1, (2.0, 2.0), 1.0, 1.0, 0.0);
        let mut poly = geo_row(2, "PolylineTo", &[("X", 1.0), ("Y", 1.0)]);
        poly.cells.push((
            "A".into(),
            Cell {
                v: Some(text.into()),
                ..Cell::default()
            },
        ));
        push_geo(
            &mut s,
            vec![geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]), poly],
        );
        s.sheet.set_cell("EndArrow", Cell::value("2"));
        let (doc, page) = page_fixture(vec![s]);
        let svg = render_page(&doc, &page).unwrap();
        assert!(
            svg.contains("dc-ah"),
            "{text}: the arrowhead survives: {svg}"
        );
        assert!(
            !svg.contains("L 1.00000 -1.00000 L 1.00000 -1.00000"),
            "{text}: no repeated endpoint: {svg}"
        );
    }
}

/// PolylineTo walks its POLYLINE() vertices (Visio 2021 witness,
/// t05): fractions of Width/Height for type 0, absolute local
/// coordinates for type 1, then the row's X/Y endpoint — the
/// stencils' router glyphs used to collapse to a single chord.
#[test]
fn polyline_to_draws_its_vertices() {
    let mut s = shape_at(1, (2.0, 2.0), 2.0, 1.0, 0.0);
    let mut poly = geo_row(2, "PolylineTo", &[("X", 0.0), ("Y", 0.0)]);
    poly.cells.push((
        "A".into(),
        Cell {
            v: Some("POLYLINE(0, 0, 1,0, 1,1)".into()),
            ..Cell::default()
        },
    ));
    push_geo(
        &mut s,
        vec![geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]), poly],
    );
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    // (1,0)·(2,1) → (2,0) and (1,1)·(2,1) → (2,1) (y flipped).
    assert!(
        svg.contains("L 2.00000 -0.00000 L 2.00000 -1.00000 L 0.00000 -0.00000"),
        "{svg}"
    );
}

/// Rounding (Visio 2021 witness, t06): every corner of a straight
/// walk becomes a tangent arc of the cell's radius, clamped to half
/// the shorter leg; curved paths keep their authored shape.
#[test]
fn rounding_rounds_polyline_corners() {
    let sq = "M 0 0 L 2 0 L 2 -1 L 0 -1 L 0 0 ";
    let r = round_corners(sq, 0.25).expect("straight walk rounds");
    assert_eq!(r.matches(" A 0.25000 0.25000").count(), 4, "{r}");
    assert!(
        r.starts_with("M 0.25000 0.00000") && r.ends_with("Z "),
        "{r}"
    );
    // A radius larger than half the short leg clamps to it.
    let big = round_corners(sq, 5.0).unwrap();
    assert!(big.contains(" A 0.50000 0.50000"), "{big}");
    // An open walk keeps its endpoints and rounds the interior.
    let open = round_corners("M 0 0 L 1 0 L 1 -1 ", 0.25).unwrap();
    assert!(open.starts_with("M 0.00000 0.00000") && open.ends_with("L 1.00000 -1.00000 "));
    assert_eq!(open.matches(" A ").count(), 1);
    assert!(round_corners("M 0 0 C 1 1 2 2 3 3 ", 0.25).is_none());
    // A pill drawn as a flat end plus a shallow arc end (the network
    // LLD's BVI labels): Rounding above half the height rounds both
    // ends fully — the arc's bulge is shallower than the radius, so
    // it rounds through as its chord.
    // Radii too small for the chord scale up uniformly (SVG): this
    // arc is half of a 0.49 × 0.05 ellipse, far deeper than the
    // radius, so it stays (CodeRabbit on PR #354).
    let wide = "M 0 0 L 0.77570 0 A 0.39349 0.03937 0 0 1 0.77570 -0.09843 L 0 -0.09843 L 0 0 ";
    let w = round_corners(wide, 0.15748).expect("the straight corners round");
    assert!(
        w.contains("A 0.39349 0.03937 0 0 1 0.77570 -0.09843"),
        "{w}"
    );
    assert_eq!(w.matches(" A 0.04921 0.04921").count(), 2, "{w}");
    // As the renderer writes it: the arc row ends without a space,
    // so the next `L` arrives glued to its last number.
    let glued = "M 0.00000 -0.00000 L 0.77570 -0.00000 A 0.08228 0.05895 -90.0000 0 0 0.77570 -0.09843L 0.00000 -0.09843 L 0.00000 -0.00000 Z";
    let g = round_corners(glued, 0.15748).expect("the glued pill rounds");
    assert_eq!(g.matches(" A 0.04921 0.04921").count(), 4, "{g}");
    // A deep arc stays a curve: its corners keep their shape and
    // only the straight corners round.
    let deep = "M 0 0 L 2 0 A 1 1 0 0 1 2 -2 L 0 -2 L 0 0 ";
    let d = round_corners(deep, 0.25).expect("straight corners round");
    assert!(
        d.contains("A 1.00000 1.00000 0 0 1 2.00000 -2.00000"),
        "{d}"
    );
    assert_eq!(d.matches(" A 0.25000 0.25000").count(), 2, "{d}");
    // A shallow arc whose ends round no corner keeps its shape:
    // only the right angle before it rounds (CodeRabbit on PR #354).
    let tail = round_corners("M 1 0 L 1 -2 L 2 -2 A 1 0.25 0 0 1 3 -2 ", 0.1)
        .expect("the right angle rounds");
    assert!(
        tail.ends_with("A 1.00000 0.25000 0 0 1 3.00000 -2.00000 "),
        "{tail}"
    );
    assert_eq!(tail.matches(" A 0.10000 0.10000").count(), 1, "{tail}");
    // Through the renderer: the cell reaches the stroked outline.
    let mut s = rect_shape(1, (2.0, 2.0));
    s.sheet.set_cell("Rounding", Cell::value("0.125"));
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert_eq!(
        svg.matches(" A 0.12500 0.12500").count(),
        8,
        "fill + stroke"
    );
}

/// A spline samples into `L` segments but is a curve: a positive
/// `Rounding` leaves it as drawn (Greptile on PR #344).
#[test]
fn rounding_leaves_sampled_splines_alone() {
    let render = |rounding: Option<&str>| {
        let mut s = shape_at(1, (2.0, 2.0), 4.0, 2.0, 0.0);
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
        if let Some(r) = rounding {
            s.sheet.set_cell("Rounding", Cell::value(r));
        }
        let (doc, page) = page_fixture(vec![s]);
        render_page(&doc, &page).unwrap()
    };
    assert_eq!(render(Some("0.125")), render(None));
}

/// A formula-only `Rounding` on an instance of a resized master
/// evaluates with the INSTANCE's size: `Width/10` on a 4 in wide
/// instance is 0.4, not the 1 in master's 0.1 (Greptile on PR #344).
#[test]
fn rounding_formulas_use_the_instance_size() {
    // A formula-only cell on the instance, and the master's cell with
    // the master's cache `V='0.1'` (Greptile on PR #344, twice): both
    // evaluate with the instance's size.
    for on_master in [false, true] {
        let mut master = rect_shape(1, (1.0, 1.0));
        master.sheet.set_cell("Width", Cell::value("1"));
        master.sheet.set_cell("Height", Cell::value("1"));
        let mut inst = shape_at(1, (4.0, 5.0), 4.0, 4.0, 0.0);
        inst.master = Some(7);
        let cell = Cell {
            v: on_master.then(|| "0.1".to_string()),
            f: Some("Width/10".into()),
            ..Cell::default()
        };
        if on_master {
            master.sheet.set_cell("Rounding", cell);
        } else {
            inst.sheet.set_cell("Rounding", cell);
        }
        let (mut doc, page) = page_fixture(vec![inst]);
        doc.masters.push(vsdx::model::Master {
            id: 7,
            shapes: vec![master],
            ..vsdx::model::Master::default()
        });
        let svg = render_page(&doc, &page).unwrap();
        assert!(
            svg.contains(" A 0.40000 0.40000"),
            "on_master={on_master}: {svg}"
        );
        assert!(
            !svg.contains(" A 0.10000 0.10000"),
            "on_master={on_master}: {svg}"
        );
    }
}

/// A deleted spline row draws nothing and does not block the
/// rounding of the straight walk that remains (Greptile on PR #344).
#[test]
fn deleted_curve_rows_do_not_block_rounding() {
    let mut s = rect_shape(1, (2.0, 2.0));
    s.sheet.set_cell("Rounding", Cell::value("0.125"));
    let mut gone = geo_row(6, "SplineKnot", &[("X", 0.5), ("Y", 0.5), ("A", 1.0)]);
    gone.attrs.push(("Del".into(), "1".into()));
    if let Some(SheetChild::Section(sec)) = s
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(sec) if sec.name == "Geometry"))
    {
        sec.rows.push(gone);
    }
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(svg.contains(" A 0.12500 0.12500"), "{svg}");
}
