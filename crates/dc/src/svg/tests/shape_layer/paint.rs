//! Fill and gradient paint: even-odd closed geometry, one-D fills, transparency, gradient stops/directions/easing, and hatch patterns.

use super::*;

/// #228: every fill-eligible Geometry section of one shape joins
/// ONE alternate-fill path (`fill-rule="evenodd"`) under the
/// per-section strokes — nesting and overlap toggle coverage
/// regardless of winding direction (MisterDiagram M5.109: the
/// two rects here wind in OPPOSITE directions, which nonzero
/// fill would paint solid). NoFill opts a section out of the
/// fill only; NoLine leaves the fill in and drops the stroke.
#[test]
fn sections_fill_one_even_odd_path() {
    let doc = Document::default();
    let mut s = Shape::default();
    // Outer rect, clockwise.
    s.sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".into(),
        ix: 0,
        rows: vec![
            w3_row(1, "MoveTo", &[("X", "0"), ("Y", "0")]),
            w3_row(2, "LineTo", &[("X", "2"), ("Y", "0")]),
            w3_row(3, "LineTo", &[("X", "2"), ("Y", "2")]),
            w3_row(4, "LineTo", &[("X", "0"), ("Y", "2")]),
            w3_row(5, "LineTo", &[("X", "0"), ("Y", "0")]),
        ],
        ..Section::default()
    }));
    // Inner rect, COUNTER-clockwise — same coverage under
    // even-odd, solid under nonzero.
    s.sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".into(),
        ix: 1,
        rows: vec![
            w3_row(1, "MoveTo", &[("X", "0.5"), ("Y", "0.5")]),
            w3_row(2, "LineTo", &[("X", "0.5"), ("Y", "1.5")]),
            w3_row(3, "LineTo", &[("X", "1.5"), ("Y", "1.5")]),
            w3_row(4, "LineTo", &[("X", "1.5"), ("Y", "0.5")]),
            w3_row(5, "LineTo", &[("X", "0.5"), ("Y", "0.5")]),
        ],
        ..Section::default()
    }));
    // A NoFill section: stroke only, excluded from the union.
    s.sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".into(),
        ix: 2,
        cells: vec![("NoFill".to_string(), Cell::value("1"))],
        rows: vec![
            w3_row(1, "MoveTo", &[("X", "3"), ("Y", "0")]),
            w3_row(2, "LineTo", &[("X", "3"), ("Y", "1")]),
        ],
        ..Section::default()
    }));
    // A NoLine section: fill only — joins the union, no stroke.
    s.sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".into(),
        ix: 3,
        cells: vec![("NoLine".to_string(), Cell::value("1"))],
        rows: vec![
            w3_row(1, "MoveTo", &[("X", "4"), ("Y", "0")]),
            w3_row(2, "LineTo", &[("X", "4"), ("Y", "1")]),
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
    // ONE even-odd fill element, first among the paths (under the
    // ink), carrying exactly the three fill-eligible subpaths.
    assert_eq!(
        out.matches("fill-rule=\"evenodd\"").count(),
        1,
        "one alternate fill per shape: {out}"
    );
    let fill_elem = out
        .split("fill-rule=\"evenodd\"")
        .nth(1)
        .expect("fill element present");
    let fill_elem = &fill_elem[..fill_elem.find("/>").unwrap_or(fill_elem.len())];
    assert_eq!(
        fill_elem.matches("M ").count(),
        3,
        "the two rects (either winding) and the NoLine section join; NoFill stays out: {fill_elem}"
    );
    // The strokes stay per-section: outer, inner, NoFill open
    // line — three stroke paths after the fill element.
    let after_fill = out.split("fill-rule=\"evenodd\"").nth(1).unwrap_or("");
    assert_eq!(
        after_fill.matches("<path").count(),
        3,
        "three per-section strokes follow the fill: {after_fill}"
    );
    assert!(
        after_fill.contains(r#"fill="none""#),
        "stroke paths carry no fill: {after_fill}"
    );
}

/// 1-D shapes (BeginX/EndX) fill their CLOSED sections — the
/// block-arrow masters (Visio 2021 witness, t04) — while an open
/// path keeps ignoring a decorative FillPattern.
#[test]
fn one_d_shape_fills_closed_geometry_only() {
    let render = |closed: bool| {
        let mut s = shape_at(1, (2.0, 2.0), 3.0, 1.0, 0.0);
        for (n, v) in [
            ("BeginX", "0.5"),
            ("BeginY", "2"),
            ("EndX", "3.5"),
            ("EndY", "2"),
        ] {
            s.sheet.set_cell(n, Cell::value(v));
        }
        s.sheet.set_cell("FillForegnd", Cell::value("#ed7d31"));
        s.sheet.set_cell("FillPattern", Cell::value("1"));
        let mut rows = vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.25)]),
            geo_row(2, "LineTo", &[("X", 2.5), ("Y", 0.25)]),
            geo_row(3, "LineTo", &[("X", 3.0), ("Y", 0.5)]),
            geo_row(4, "LineTo", &[("X", 2.5), ("Y", 0.75)]),
            geo_row(5, "LineTo", &[("X", 0.0), ("Y", 0.75)]),
        ];
        if closed {
            rows.push(geo_row(6, "LineTo", &[("X", 0.0), ("Y", 0.25)]));
        }
        push_geo(&mut s, rows);
        let (doc, page) = page_fixture(vec![s]);
        render_page(&doc, &page).unwrap()
    };
    assert!(render(true).contains(r##"fill="#ed7d31""##));
    assert!(!render(false).contains("#ed7d31"));
}

/// A closed curve followed by a second closed outline in the same
/// section still fills: the curve row ends without a space, so the
/// next `MoveTo` arrives glued to its last number (Greptile on PR
/// #328).
#[test]
fn one_d_shape_fills_a_closed_curve_before_another_outline() {
    let mut s = shape_at(1, (2.0, 2.0), 3.0, 1.0, 0.0);
    for (n, v) in [
        ("BeginX", "0.5"),
        ("BeginY", "2"),
        ("EndX", "3.5"),
        ("EndY", "2"),
    ] {
        s.sheet.set_cell(n, Cell::value(v));
    }
    s.sheet.set_cell("FillForegnd", Cell::value("#ed7d31"));
    s.sheet.set_cell("FillPattern", Cell::value("1"));
    push_geo(
        &mut s,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.5)]),
            geo_row(
                2,
                "QuadBezTo",
                &[("X", 1.0), ("Y", 0.5), ("A", 0.5), ("B", 1.0)],
            ),
            geo_row(
                3,
                "QuadBezTo",
                &[("X", 0.0), ("Y", 0.5), ("A", 0.5), ("B", 0.0)],
            ),
            geo_row(4, "MoveTo", &[("X", 2.0), ("Y", 0.25)]),
            geo_row(5, "LineTo", &[("X", 3.0), ("Y", 0.25)]),
            geo_row(6, "LineTo", &[("X", 3.0), ("Y", 0.75)]),
            geo_row(7, "LineTo", &[("X", 2.0), ("Y", 0.25)]),
        ],
    );
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(svg.contains(r##"fill="#ed7d31""##), "{svg}");
}

/// Closure is per subpath (Greptile on PR #328): two closed
/// outlines with different starts both fill, an open subpath next
/// to a closed one stays out of the fill, and a closed curve made
/// of a single row fills too.
#[test]
fn closed_subpaths_are_judged_one_by_one() {
    let two = "M 0 0 L 1 0 L 1 1 L 0 0 M 5 5 L 6 5 L 6 6 L 5 5 ";
    assert_eq!(closed_subpaths(two).split_whitespace().count(), 24);
    let mixed = "M 0 0 L 1 0 L 1 1 M 5 5 L 6 5 L 6 6 L 5 5 ";
    let f = closed_subpaths(mixed);
    assert!(f.starts_with("M 5 5") && !f.contains("M 0 0"), "{f}");
    let curve = "M 0 0 C 1 0 0 1 0 0 ";
    assert_eq!(closed_subpaths(curve).trim(), curve.trim());
    assert_eq!(closed_subpaths("M 0 0 L 1 1 Z").trim(), "M 0 0 L 1 1 Z");
    assert!(closed_subpaths("M 0 0 L 1 0").is_empty());
    assert!(closed_subpaths("M 0 0").is_empty());
    // Curve rows end without a space, so the next `M` arrives
    // glued to the last number; both outlines still close.
    let glued = "M 0 0 C 1 0 0 1 0 0M 5 5 L 6 5 L 6 6 L 5 5 ";
    let f = closed_subpaths(glued);
    assert!(f.contains("M 0 0") && f.contains("M 5 5"), "{f}");
    let open_after_curve = "M 0 0 C 1 0 0 1 0 0M 5 5 L 0 0";
    let f = closed_subpaths(open_after_curve);
    assert!(f.contains("M 0 0") && !f.contains("M 5 5"), "{f}");
}

/// Fill/line transparency (Visio 2021 witness, t01): the *Trans
/// cells are fractions; 0.5 paints at half alpha, 1 paints
/// nothing at all (the stencils' invisible helper boxes), and
/// opaque paint carries no opacity attribute.
#[test]
fn fill_and_line_transparency() {
    let render = |cells: &[(&str, &str)]| {
        let mut s = rect_shape(1, (2.0, 2.0));
        s.sheet.set_cell("FillForegnd", Cell::value("#ff0000"));
        s.sheet.set_cell("LineColor", Cell::value("#00ff00"));
        for (n, v) in cells {
            s.sheet.set_cell(n, Cell::value(*v));
        }
        let (doc, page) = page_fixture(vec![s]);
        render_page(&doc, &page).unwrap()
    };
    let opaque = render(&[]);
    assert!(opaque.contains("#ff0000") && !opaque.contains("opacity="));
    let half = render(&[("FillForegndTrans", "0.5"), ("LineColorTrans", "0.25")]);
    assert!(
        half.contains(r##"fill="#ff0000" fill-opacity="0.500""##),
        "{half}"
    );
    assert!(half.contains(r#"stroke-opacity="0.750""#), "{half}");
    let gone = render(&[("FillForegndTrans", "1"), ("LineColorTrans", "1")]);
    assert!(
        !gone.contains("#ff0000") && !gone.contains("#00ff00"),
        "100 % transparent paint is dropped: {gone}"
    );
    // A hatch pattern's dominant background color fades by
    // FillBkgndTrans, not FillForegndTrans.
    let bk = render(&[
        ("FillPattern", "2"),
        ("FillBkgnd", "#0000ff"),
        ("FillBkgndTrans", "0.5"),
    ]);
    assert!(bk.contains(r#"fill-opacity="0.500""#), "{bk}");
}

/// LineColorTrans also applies to the arrowheads: a half
/// transparent line fades them, a fully transparent one hides them
/// with the shaft (Greptile on PR #327).
#[test]
fn line_transparency_fades_and_hides_arrowheads() {
    let render = |trans: &str| {
        let mut s = shape_at(1, (2.0, 2.0), 1.0, 0.0, 0.0);
        push_geo(
            &mut s,
            vec![
                geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
                geo_row(2, "LineTo", &[("X", 1.0), ("Y", 0.0)]),
            ],
        );
        s.sheet.set_cell("EndArrow", Cell::value("2"));
        s.sheet.set_cell("LineColor", Cell::value("#00ff00"));
        s.sheet.set_cell("LineColorTrans", Cell::value(trans));
        let (doc, page) = page_fixture(vec![s]);
        render_page(&doc, &page).unwrap()
    };
    let opaque = render("0");
    assert!(
        opaque.contains("dc-ah"),
        "an opaque line draws its head: {opaque}"
    );
    let half = render("0.5");
    assert!(
        half.contains("dc-ah")
            && half.contains(r#"<g fill-opacity="0.500" stroke-opacity="0.500">"#),
        "a half transparent line fades its head: {half}"
    );
    let gone = render("1");
    assert!(
        !gone.contains("dc-ah") && !gone.contains("#00ff00"),
        "a fully transparent line hides its head: {gone}"
    );
}

/// A stop whose position or transparency is only a formula evaluates
/// it (Greptile on PR #351: both read as 0).
#[test]
fn gradient_stop_formulas_evaluate() {
    let formula = |f: &str| Cell {
        f: Some(f.into()),
        ..Cell::default()
    };
    let row = |ix: i64, color: &str, pos: Cell, trans: Cell| Row {
        ix,
        cells: vec![
            ("GradientStopColor".into(), Cell::value(color)),
            ("GradientStopPosition".into(), pos),
            ("GradientStopColorTrans".into(), trans),
        ],
        ..Row::default()
    };
    let mut s = rect_shape(1, (2.0, 2.0));
    s.sheet.set_cell("Width", Cell::value("2"));
    s.sheet.set_cell("FillGradientEnabled", Cell::value("1"));
    s.sheet.children.push(SheetChild::Section(Section {
        name: "FillGradient".into(),
        rows: vec![
            row(0, "#ff0000", Cell::value("0"), formula("Width*0.25")),
            row(1, "#0000ff", formula("Width*0.5"), Cell::value("0")),
        ],
        ..Section::default()
    }));
    let (doc, _) = page_fixture(vec![s.clone()]);
    assert_eq!(
        gradient_stops(&doc, None, &s, &[&s], "Fill"),
        vec![
            ("#ff0000".to_string(), 0.5, 0.0),
            ("#0000ff".to_string(), 1.0, 1.0),
        ]
    );
}

/// With geometry inherited from a smaller master, a shape's stop formulas
/// still use the shape's own Width (CodeRabbit on PR #578).
#[test]
fn gradient_stop_formulas_use_the_instance_size() {
    let mut inst = shape_at(1, (2.0, 2.0), 2.0, 1.0, 0.0);
    inst.master = Some(7);
    let stop = |ix: i64, color: &str, f: &str| Row {
        ix,
        cells: vec![
            ("GradientStopColor".into(), Cell::value(color)),
            (
                "GradientStopPosition".into(),
                Cell {
                    f: Some(f.into()),
                    ..Cell::default()
                },
            ),
        ],
        ..Row::default()
    };
    for kind in ["Fill", "Line"] {
        inst.sheet
            .set_cell(&format!("{kind}GradientEnabled"), Cell::value("1"));
        inst.sheet.children.push(SheetChild::Section(Section {
            name: format!("{kind}Gradient"),
            rows: vec![
                stop(0, "#ff0000", "Width*0"),
                stop(1, "#0000ff", "Width*0.25"),
            ],
            ..Section::default()
        }));
    }
    let (mut doc, page) = page_fixture(vec![inst]);
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![rect_shape(1, (0.5, 0.5))],
        ..vsdx::model::Master::default()
    });
    let svg = render_page(&doc, &page).unwrap();
    let last = |svg: &str| -> Vec<String> {
        svg.split("<stop ")
            .skip(1)
            .filter(|t| t.contains("#0000ff"))
            .filter_map(|t| {
                t.split("offset=\"")
                    .nth(1)?
                    .split('"')
                    .next()
                    .map(String::from)
            })
            .collect()
    };
    let offsets = last(&svg);
    assert!(!offsets.is_empty(), "{svg}");
    for o in offsets {
        assert!((o.parse::<f64>().unwrap() - 0.5).abs() < 1e-6, "{svg}");
    }
}

/// Visio 2013+ gradients (Visio 2021 witnesses t08–t10): the
/// FillGradient stop rows drive the paint; Dir 0 runs along the
/// angle (0° left → right), Dir 1–7 are radial from a box anchor,
/// Dir 8–13 rectangular tiles clipped to the outline, and
/// LineGradientEnabled paints the stroke.
#[test]
fn gradient_fill_directions_and_line_gradient() {
    let stops = |name: &str| {
        let mut sec = Section {
            name: name.into(),
            ..Section::default()
        };
        for (ix, (c, p)) in [("#ff0000", "0"), ("#0000ff", "1")].into_iter().enumerate() {
            sec.rows.push(Row {
                ix: ix as i64,
                cells: vec![
                    ("GradientStopColor".into(), Cell::value(c)),
                    ("GradientStopPosition".into(), Cell::value(p)),
                ],
                ..Row::default()
            });
        }
        SheetChild::Section(sec)
    };
    let render = |cells: &[(&str, &str)], line: bool| {
        let mut s = rect_shape(1, (2.0, 2.0));
        s.sheet
            .children
            .push(stops(if line { "LineGradient" } else { "FillGradient" }));
        for (n, v) in cells {
            s.sheet.set_cell(n, Cell::value(*v));
        }
        let (doc, page) = page_fixture(vec![s]);
        render_page(&doc, &page).unwrap()
    };
    let lin = render(
        &[("FillGradientEnabled", "1"), ("FillGradientAngle", "0")],
        false,
    );
    assert!(
        lin.contains(r#"x1="0.00000" y1="-0.50000" x2="1.00000" y2="-0.50000""#),
        "0° runs left → right across the box: {lin}"
    );
    assert!(lin.contains(r##"stop-color="#ff0000""##) && lin.contains("url(#dc-grad"));
    let rad = render(
        &[("FillGradientEnabled", "1"), ("FillGradientDir", "3")],
        false,
    );
    assert!(
        rad.contains(r#"<radialGradient id="#) && rad.contains(r#"cx="0.50000" cy="-0.50000""#),
        "{rad}"
    );
    let rect = render(
        &[("FillGradientEnabled", "1"), ("FillGradientDir", "10")],
        false,
    );
    assert!(rect.contains("<clipPath") && rect.matches("<linearGradient").count() == 4);
    // Disabled: the plain FillForegnd paint, no gradient.
    assert!(!render(&[("FillGradientEnabled", "0")], false).contains("Gradient id"));
    // A right-to-left connector (negative Width) keeps the
    // left → right sense of a 0° gradient.
    let mut neg = rect_shape(1, (2.0, 2.0));
    neg.sheet.set_cell("Width", Cell::value("-1"));
    neg.sheet.set_cell("FillGradientEnabled", Cell::value("1"));
    neg.sheet.set_cell("FillGradientAngle", Cell::value("0"));
    neg.sheet.children.push(stops("FillGradient"));
    let (doc, page) = page_fixture(vec![neg]);
    let neg = render_page(&doc, &page).unwrap();
    assert!(
        neg.contains(r#"x1="-1.00000" y1="-0.50000" x2="0.00000""#),
        "{neg}"
    );
    let stroke = render(&[("LineGradientEnabled", "1")], true);
    assert!(stroke.contains(r#"stroke="url(#dc-grad"#), "{stroke}");
}

/// Visio eases a two-colour gradient spanning the box with smoothstep
/// and mixes in linear light (Visio 2021 witness: its own PNG export of
/// linear and radial ramps fits this to 0.01 RMS). Black → white: the
/// halfway sub-stop is the linear-light midpoint #bcbcbc, not sRGB
/// #808080, and the quarter stop sits low on the eased curve. Other
/// gradients keep a linear sRGB ramp.
#[test]
fn gradient_stops_ease_in_linear_light() {
    let svg = stop_elems(&[("#000000".into(), 1.0, 0.0), ("#ffffff".into(), 1.0, 1.0)]);
    assert_eq!(svg.matches("<stop ").count(), EASE_STEPS + 1, "{svg}");
    assert!(
        svg.contains(r##"<stop offset="0.5000" stop-color="#bcbcbc"/>"##),
        "{svg}"
    );
    // u = 0.25 → smoothstep 0.15625 → linear 0.156 → sRGB #6e6e6e.
    assert!(
        svg.contains(r##"<stop offset="0.2500" stop-color="#6e6e6e"/>"##),
        "{svg}"
    );
    // A mirrored A-B-A spanning the box eases too (each half).
    let mirrored = stop_elems(&[
        ("#000000".into(), 1.0, 0.0),
        ("#ffffff".into(), 1.0, 0.4),
        ("#000000".into(), 1.0, 1.0),
    ]);
    assert_eq!(mirrored.matches("<stop ").count(), 2 * EASE_STEPS + 1);
    // Anything else ramps linearly in sRGB, as Visio draws it: an end
    // stop inset from the box edge (the network LLD's router discs,
    // 0.01/0.5/1), three distinct colours, or four stops.
    for stops in [
        vec![
            ("#990099".into(), 1.0, 0.01),
            ("#ccccff".into(), 1.0, 0.5),
            ("#990099".into(), 1.0, 1.0),
        ],
        vec![
            ("#990099".into(), 1.0, 0.0),
            ("#cc804d".into(), 1.0, 0.5),
            ("#ffff00".into(), 1.0, 1.0),
        ],
        vec![("#990099".into(), 1.0, 0.0), ("#ffff00".into(), 1.0, 0.99)],
        vec![
            ("#990099".into(), 1.0, 0.0),
            ("#ffff00".into(), 1.0, 0.33),
            ("#990099".into(), 1.0, 0.67),
            ("#ffff00".into(), 1.0, 1.0),
        ],
    ] {
        let svg = stop_elems(&stops);
        assert_eq!(svg.matches("<stop ").count(), stops.len(), "{svg}");
    }
    // Non-hex colors keep a plain two-stop ramp.
    let named = stop_elems(&[("red".into(), 1.0, 0.0), ("blue".into(), 1.0, 1.0)]);
    assert_eq!(named.matches("<stop ").count(), 2, "{named}");
}

/// Legacy fill patterns (Visio 2021 witness t12): 2–7 draw 1/96 in
/// lines at a 1/12 in period in FillForegnd over FillBkgnd, clipped
/// to the outline; dither patterns mix the two colors.
#[test]
fn hatch_patterns_draw_lines_over_the_background() {
    let render = |pat: &str| {
        let mut s = rect_shape(1, (2.0, 2.0));
        s.sheet.set_cell("FillForegnd", Cell::value("#0000ff"));
        s.sheet.set_cell("FillBkgnd", Cell::value("#ffff00"));
        s.sheet.set_cell("FillPattern", Cell::value(pat));
        let (doc, page) = page_fixture(vec![s]);
        render_page(&doc, &page).unwrap()
    };
    let horiz = render("6");
    assert!(
        horiz.contains("<clipPath")
            && horiz.contains(r##"stroke="#0000ff" stroke-width="0.01042""##),
        "{horiz}"
    );
    assert!(horiz.contains(r##"fill="#ffff00""##));
    let dither = render("9");
    assert!(dither.contains(r##"fill="#808080""##), "{dither}");
}

/// An Ellipse row joins the shape's even-odd fill (Visio 2021
/// witness, t07): a rectangle section plus an ellipse section is a
/// square with a round hole — one fill path carrying both contours,
/// no separately filled <ellipse> on top.
#[test]
fn ellipse_row_joins_the_even_odd_fill() {
    let mut s = rect_shape(1, (2.0, 2.0));
    s.sheet.set_cell("FillForegnd", Cell::value("#ff0000"));
    let mut sec = Section {
        name: "Geometry".into(),
        ix: 1,
        ..Section::default()
    };
    sec.rows.push(geo_row(
        1,
        "Ellipse",
        &[
            ("X", 0.5),
            ("Y", 0.5),
            ("A", 0.8),
            ("B", 0.5),
            ("C", 0.5),
            ("D", 0.8),
        ],
    ));
    s.sheet.children.push(SheetChild::Section(sec));
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(!svg.contains("<ellipse"), "{svg}");
    let fill = svg
        .lines()
        .find(|l| l.contains(r#"fill-rule="evenodd""#))
        .expect("one even-odd fill path");
    assert_eq!(
        fill.matches('M').count(),
        2,
        "rect + ellipse contours: {fill}"
    );
    assert_eq!(fill.matches(" A ").count(), 2, "two half arcs: {fill}");
}
