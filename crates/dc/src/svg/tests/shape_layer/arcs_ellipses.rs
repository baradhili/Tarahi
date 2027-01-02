//! Elliptical arc rows: along-over-across composition, chord/half-circle/junction cases, ellipse transforms, and Rel* control fractions.

use super::*;

/// #233: an authored D=0 (zero-width) EllipticalArcTo draws the
/// endpoint CHORD even when its A/B control is off the chord —
/// the old fallback's quadratic-through-m doubled back
/// (MisterDiagram M5.50; 887 corpus masters carry these rows). A
/// positive-width control on the same points still solves as an
/// arc.
#[test]
fn zero_width_elliptical_arc_to_draws_the_chord() {
    let doc = Document::default();
    let render = |d: &str| {
        let mut s = Shape::default();
        s.sheet.set_cell("Width", Cell::value("2"));
        s.sheet.set_cell("Height", Cell::value("2"));
        s.sheet.children.push(SheetChild::Section(Section {
            name: "Geometry".into(),
            ix: 0,
            rows: vec![
                w3_row(1, "MoveTo", &[("X", "0"), ("Y", "0")]),
                w3_row(
                    2,
                    "EllipticalArcTo",
                    &[
                        ("X", "1"),
                        ("Y", "0"),
                        ("A", "0.5"),
                        ("B", "1"),
                        ("C", "0"),
                        ("D", d),
                    ],
                ),
            ],
            ..Section::default()
        }));
        let chain = [&s];
        let mut out = String::new();
        render_shape(
            &doc,
            None,
            &s,
            11.0,
            &chain,
            "",
            None,
            None,
            None,
            None,
            (0.0, 0.0),
            &mut out,
        );
        out
    };
    let flat = render("0");
    assert!(
        flat.contains("L 1.00000 -0.00000"),
        "D=0 draws the endpoint chord: {flat}"
    );
    assert!(!flat.contains("Q "), "no doubled-back quadratic: {flat}");
    assert!(
        !flat.contains(" A "),
        "no solved arc for a zero-width row: {flat}"
    );
    let arc = render("0.5");
    assert!(
        arc.contains(" A "),
        "a positive width still solves an arc: {arc}"
    );
}

/// D is the ratio of the axis along C to the axis across it
/// (Visio 2021 witness t14, Greptile on PR #330): through
/// (0,.5)-(1,1)-(2,.5) in a 2×1 box with C = 0, D = 2 draws the
/// flat half-ellipse (along 1, across 0.5), D = 0.5 a tall one.
/// The ratio-1 solver tests alone would not catch an inverted D.
#[test]
fn elliptical_arc_d_is_along_over_across() {
    let arc = |d: f64| {
        let mut s = shape_at(1, (2.0, 2.0), 2.0, 1.0, 0.0);
        push_geo(
            &mut s,
            vec![
                geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.5)]),
                geo_row(
                    2,
                    "EllipticalArcTo",
                    &[
                        ("X", 2.0),
                        ("Y", 0.5),
                        ("A", 1.0),
                        ("B", 1.0),
                        ("C", 0.0),
                        ("D", d),
                    ],
                ),
            ],
        );
        let (doc, page) = page_fixture(vec![s]);
        let svg = render_page(&doc, &page).unwrap();
        let i = svg.find(" A ").unwrap_or_else(|| panic!("no arc: {svg}"));
        let v: Vec<f64> = svg[i + 3..]
            .split_whitespace()
            .take(3)
            .map(|t| t.parse().unwrap())
            .collect();
        // (along C, across C): rx/ry, swapped when the solver
        // reports the axes rotated by 90°.
        let rot = v[2].rem_euclid(180.0);
        if (rot - 90.0).abs() < 1e-3 {
            (v[1], v[0])
        } else {
            assert!(rot.abs() < 1e-3 || (rot - 180.0).abs() < 1e-3, "rot {rot}");
            (v[0], v[1])
        }
    };
    let (along, across) = arc(2.0);
    assert!(
        (along - 1.0).abs() < 1e-4 && (across - 0.5).abs() < 1e-4,
        "D=2: the flat half-ellipse ({along}, {across})"
    );
    let (along, across) = arc(0.5);
    assert!(
        (along / across - 0.5).abs() < 1e-4,
        "D=0.5: along/across = 0.5 ({along}, {across})"
    );
}

#[test]
fn elliptical_arc_half_circle() {
    // Upper half of the unit circle: start (-1,0), on-arc top (0,1),
    // end (1,0), axis angle 0, ratio 1 → rx = ry = 1, minor arc,
    // CLOCKWISE in the y-up frame (over the top, left → right),
    // which stays clockwise on the y-down page: sweep 1 (Visio 2021
    // witness t14 draws this arc above its chord).
    let (rx, ry, rot, large, sweep) =
        solve_ellipse_arc((-1.0, 0.0), (0.0, 1.0), (1.0, 0.0), 0.0, 1.0, (1.0, 1.0)).unwrap();
    assert!((rx - 1.0).abs() < 1e-9);
    assert!((ry - 1.0).abs() < 1e-9);
    assert!(rot.abs() < 1e-9);
    assert!(!large);
    assert_eq!(sweep, 1);
}

/// The junction-circle specimen from Analysis/06: MoveTo(0, W/2) then
/// two EllipticalArcTo rows (W = 0.0393700787…in) that must reconstruct
/// one shared circle of radius W/2 as two exact half-arcs.
#[test]
fn elliptical_arc_junction_circle() {
    let w = 0.03937007874015748;
    // Row 2: arc from (0, W/2) via on-arc point (W/2, W) to (W, W/2).
    let (rx, ry, _, large, sweep) = solve_ellipse_arc(
        (0.0, w / 2.0),
        (w / 2.0, w),
        (w, w / 2.0),
        0.0,
        1.0,
        (1.0, 1.0),
    )
    .unwrap();
    assert!(
        (rx - ry).abs() < 1e-9,
        "ratio 1 ⇒ circle, got rx={rx} ry={ry}"
    );
    assert!((rx - w / 2.0).abs() < 1e-9, "rx={rx} expected={}", w / 2.0);
    assert!(!large, "exact half arc");
    assert_eq!(sweep, 1, "over the top, left → right: clockwise");
    // Row 3 closes the circle back to (0, W/2) via (W/2, 0).
    let (rx2, ry2, _, large2, sweep2) = solve_ellipse_arc(
        (w, w / 2.0),
        (w / 2.0, 0.0),
        (0.0, w / 2.0),
        0.0,
        1.0,
        (1.0, 1.0),
    )
    .unwrap();
    assert!((rx2 - w / 2.0).abs() < 1e-9);
    assert!((ry2 - w / 2.0).abs() < 1e-9);
    assert!(!large2);
    assert_eq!(sweep2, 1, "under the bottom, right → left: clockwise");
}

#[test]
fn elliptical_arc_scaled_circle_becomes_ellipse() {
    // A unit circle scaled ×2 horizontally is an ellipse with rx=2.
    let (rx, ry, _, _, _) =
        solve_ellipse_arc((-1.0, 0.0), (0.0, 1.0), (1.0, 0.0), 0.0, 1.0, (2.0, 1.0)).unwrap();
    assert!((rx - 2.0).abs() < 1e-9, "rx={rx}");
    assert!((ry - 1.0).abs() < 1e-9, "ry={ry}");
}

#[test]
fn transform_ellipse_identity_and_rotation() {
    let (r1, r2, a) = transform_ellipse(2.0, 0.5, 0.3, (1.0, 1.0));
    assert!((r1 - 2.0).abs() < 1e-9 && (r2 - 1.0).abs() < 1e-9);
    assert!((a - 0.3).abs() < 1e-9);

    // Rotating then anisotropically scaling a circle: a circle has no
    // preferred axis, so scaling (2,1) gives rx=2, ry=1 regardless of
    // the incoming axis angle.
    let (r1, r2, a) = transform_ellipse(1.0, 1.0, std::f64::consts::FRAC_PI_2, (2.0, 1.0));
    assert!((r1 - 2.0).abs() < 1e-9 && (r2 - 1.0).abs() < 1e-9);
    assert!(a.abs() < 1e-9);
}

/// An instance that turns the master's PolylineTo row into an ArcTo
/// keeps its own bend; the master's POLYLINE() text is not pushed
/// into it (Greptile on PR #329).
#[test]
fn an_instance_arc_keeps_its_bend_over_a_master_polyline() {
    let arc = geo_row(2, "ArcTo", &[("X", 4.0), ("Y", 0.0), ("A", 0.5)]);
    let (doc, page) = polyline_master_and_instance(arc, "POLYLINE(1, 1, 0,1, 2,1)");
    let svg = render_page(&doc, &page).unwrap();
    assert!(
        !svg.contains("L 0.00000 -1.00000 L 4.00000 -1.00000"),
        "no master vertices on the arc: {svg}"
    );
    assert!(svg.contains(" A "), "the arc keeps its bend: {svg}");
}

/// #436: a RelEllipticalArcTo's A/B control point is a fraction of
/// Width/Height like X/Y. The issue's shape (4 in × 1 in) has a half
/// circle of radius 0.4 in through (2.0, 0.9); the old painter read A/B
/// as inches and drew a radius-2.84 arc instead.
#[test]
fn rel_elliptical_arc_control_point_is_a_fraction_of_width_height() {
    let mut s = shape_at(1, (2.0, 0.5), 4.0, 1.0, 0.0);
    push_geo(
        &mut s,
        vec![
            geo_row(1, "RelMoveTo", &[("X", 0.0), ("Y", 0.5)]),
            geo_row(2, "RelLineTo", &[("X", 0.4), ("Y", 0.5)]),
            geo_row(
                3,
                "RelEllipticalArcTo",
                &[
                    ("X", 0.6),
                    ("Y", 0.5),
                    ("A", 0.5),
                    ("B", 0.9),
                    ("C", 0.0),
                    ("D", 1.0),
                ],
            ),
            geo_row(4, "RelLineTo", &[("X", 1.0), ("Y", 0.5)]),
        ],
    );
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    // SVG y is flipped, so the arc runs from (1.6, -0.5) to (2.4, -0.5).
    // Radius 0.4, small arc (large-arc 0), sweep 1: the half circle that
    // bulges through (2.0, -0.9), i.e. (2.0, 0.9) in drawing inches.
    let arc = svg
        .split("A ")
        .nth(1)
        .unwrap_or_else(|| panic!("no arc in: {svg}"));
    let tok: Vec<&str> = arc
        .split(|c: char| c.is_whitespace() || c == 'L' || c == '"')
        .filter(|s| !s.is_empty())
        .take(7)
        .collect();
    assert_eq!(tok.len(), 7, "arc tokens: {arc}");
    let n = |i: usize| tok[i].parse::<f64>().unwrap();
    assert!(
        (n(0) - 0.4).abs() < 1e-3 && (n(1) - 0.4).abs() < 1e-3,
        "arc radius should be 0.4 in: {arc}"
    );
    assert_eq!(n(3), 0.0, "large-arc flag should be 0: {arc}");
    assert_eq!(n(4), 1.0, "sweep flag should be 1 (bulge up): {arc}");
    assert!(
        (n(5) - 2.4).abs() < 1e-3 && (n(6) + 0.5).abs() < 1e-3,
        "arc end point should be (2.4, -0.5): {arc}"
    );
}
