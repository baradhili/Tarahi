//! Arrowheads and line ends: per-value heads at their measured sizes, the gallery and marker golds, trim-at, and the padded/zero-length walk edge cases.

use super::*;

/// #72 + #199 + #185: arrowheads render per value at their
/// measured physical sizes — each gallery entry emits its own
/// head group matching the 600 dpi Visio print (open heads 14–22
/// stroke, the dimension set composes ticks with rings/dots, 12
/// is the single wide V, 43 the double chevron), the head scales
/// with the LineWeight + C[size] unit law, and 0/46–50 emit none.
#[test]
fn arrow_heads_render_per_value_and_scale() {
    let doc = Document::default();
    let line_with = |cells: &[(&str, &str)]| {
        let mut s = Shape::default();
        for (n, v) in cells {
            s.sheet.set_cell(n, Cell::value(*v));
        }
        s.sheet.children.push(SheetChild::Section(Section {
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
                    t: Some("LineTo".into()),
                    cells: vec![
                        ("X".into(), Cell::value("1")),
                        ("Y".into(), Cell::value("1")),
                    ],
                    ..Row::default()
                },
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
    // 0 = no head at all.
    let none = line_with(&[("EndArrow", "0")]);
    assert!(!none.contains("dc-ah"), "value 0 emits no head: {none}");
    // Each gallery value emits a head group with its own unit-space
    // shape (#169 + #199 + the #185 print re-measure).
    for (v, needle) in [
        (1, "M-1,-1 L0,0 L-1,1"),
        (2, "M0,0 L-1,-1 L-1,1 Z"),
        (3, "M-2,-1 L0,0 L-2,1"),
        (4, "M0,0 L-2,-1 L-2,1 Z"),
        (5, "C-1.68524,-0.37049"),
        (6, "C-2.31476,-0.37049"),
        (9, "M1,-1 L-1,1"),
        (11, "M-0.75,-0.75 L0.75,-0.75 L0.75,0.75 L-0.75,0.75 Z"),
        (12, "M-3,-1 L0,0 L-3,1"),
        (13, "M0,0 L-3,-1 L-3,1 Z"),
        (14, "M0,0 L-3,-1 L-3,1 Z"),
        (15, "M0,0 L-1,-1 L-1,1 Z"),
        (22, "M0,0 L-2.25,-1.125 L-4.5,0 L-2.25,1.125 Z"),
        (25, "M-2.25,-0.75 L-2.25,0.75"),
        (27, "M0,-0.75 L-1.5,0 L0,0.75"),
        (40, "M0,0 L-2,-1 L-2,1 Z M-2,0 L-4,-1 L-4,1 Z"),
        (43, "M-4,-1 L-2,0 L-4,1"),
        (45, "M-5,-0.75 L-5,0.75"),
    ] {
        let out = line_with(&[("EndArrow", &v.to_string())]);
        assert!(out.contains("dc-ah"), "value {v} emits a head group: {out}");
        assert!(out.contains(needle), "value {v} draws its shape: {out}");
    }
    // The dots/rings are circle elements (10/42 filled, 20/41
    // rings; the 35–37 dots carry the measured 0.825 radius).
    for (v, ring) in [(10i64, false), (20, true), (41, true), (42, false)] {
        let out = line_with(&[("EndArrow", &v.to_string())]);
        assert!(out.contains("<circle"), "value {v} is a circle: {out}");
        let head = out.split(r#"class="dc-ah""#).nth(1).expect("head group");
        assert_eq!(head.contains("fill=\"none\""), ring, "value {v}: {out}");
    }
    let dot35 = line_with(&[("EndArrow", "35")]);
    assert!(
        dot35.contains(r#"r="0.825""#) && dot35.contains("M-2.25,-0.75 L-2.25,0.75"),
        "value 35 composes tick + 0.825 dot: {dot35}"
    );
    // 8 shares the stealth-dart glyph with 5 (the native SVG alias;
    // the print's concave rear agrees).
    let a5 = line_with(&[("EndArrow", "5")]);
    let a8 = line_with(&[("EndArrow", "8")]);
    let d5 = a5.split(r#"class="dc-ah""#).nth(1).expect("5");
    let d8 = a8.split(r#"class="dc-ah""#).nth(1).expect("8");
    assert_eq!(d5, d8, "8 renders the 5 glyph");
    // #169 regression: 13 is a SINGLE head — one closed triangle —
    // and the other filled singles (2, 4) never stack.
    for v in [2i64, 4, 13] {
        let out = line_with(&[("EndArrow", &v.to_string())]);
        let closes = out.matches(" Z").count();
        assert!(closes <= 1, "value {v} must not stack triangles: {out}");
    }
    // #199: the open heads 14–22 stroke (fill="none"), never fill;
    // the double triangles 39/40 stack two heads, filled vs open.
    for v in 14..=22i64 {
        let out = line_with(&[("EndArrow", &v.to_string())]);
        assert!(
            out.contains("fill=\"none\""),
            "value {v} is an open head: {out}"
        );
    }
    let d39 = line_with(&[("EndArrow", "39")]);
    assert_eq!(d39.matches(" Z").count(), 2, "39 stacks two: {d39}");
    let d40 = line_with(&[("EndArrow", "40")]);
    assert_eq!(d40.matches(" Z").count(), 2, "40 stacks two: {d40}");
    assert!(d40.contains("fill=\"none\""), "40 is the open double");
    // #158: past the gallery, Visio draws a bare end (fixture
    // values 46–50 print no head).
    for v in 46..=50i64 {
        let out = line_with(&[("EndArrow", &v.to_string())]);
        assert!(!out.contains("dc-ah"), "value {v} emits no head: {out}");
    }
    // The unit law (#185): the head scales by LineWeight + C[size]
    // — size 1 (C=1.8 pt) at a 0.05 in pen gives 0.075 in.
    let heavy = line_with(&[
        ("EndArrow", "1"),
        ("EndArrowSize", "1"),
        ("LineWeight", "0.05"),
    ]);
    assert!(
        heavy.contains("scale(0.07500)"),
        "the head rides LineWeight + C[size]: {heavy}"
    );
    // Begin + end heads face outward/along the travel: the
    // diagonal runs to (1, -1) in the y-down frame, so the end
    // head points at -45° and the begin head outward at 135°.
    let both = line_with(&[("BeginArrow", "1"), ("EndArrow", "1")]);
    assert!(
        both.contains("rotate(-45.0000)"),
        "end head along the travel: {both}"
    );
    assert!(
        both.contains("rotate(135.0000)"),
        "begin head faces outward: {both}"
    );
    // The shaft trims at the head's rear (setback 2 × unit for the
    // classic triangle), the head anchoring at the ORIGINAL end.
    let unit = 0.75 / 72.0 + 2.52 / 72.0;
    let t = (2.0f64.sqrt() - 2.0 * unit) / 2.0f64.sqrt();
    let trimmed = line_with(&[("EndArrow", "4")]);
    assert!(
        trimmed.contains(&format!("L {:.5} -{:.5}", t, t)),
        "the shaft stops at the setback: {trimmed}"
    );
    assert!(
        trimmed.contains("translate(1.00000"),
        "the head keeps the original endpoint: {trimmed}"
    );
    // The begin setback is the end setback minus max(1%, 0.36 pt).
    let both4 = line_with(&[("BeginArrow", "4"), ("EndArrow", "4")]);
    let begin_setback = 2.0 * unit - (2.0 * unit * 0.01).max(0.36 / 72.0);
    let bt = begin_setback / 2.0f64.sqrt();
    assert!(
        both4.contains(&format!("M {:.5} -{:.5}", bt, bt)),
        "the begin trim is the smaller one: {both4}"
    );
}

/// #227: a geometry whose walk closes draws no line ends — Visio
/// renders a closed rectangle with EndArrow=5 as a clean corner
/// (MisterDiagram #105 field batch); an open control line beside
/// it keeps its head, and the closed section keeps its stroke.
#[test]
fn closed_geometry_draws_no_arrowheads() {
    let doc = Document::default();
    let render = |rows: Vec<Row>, cells: &[(&str, &str)]| {
        let mut s = Shape::default();
        for (n, v) in cells {
            s.sheet.set_cell(n, Cell::value(*v));
        }
        s.sheet.children.push(SheetChild::Section(Section {
            name: "Geometry".into(),
            ix: 0,
            rows,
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
    // A closed rectangle walk (returns to its start) with both
    // arrow cells set.
    let closed = render(
        vec![
            w3_row(1, "MoveTo", &[("X", "0"), ("Y", "0")]),
            w3_row(2, "LineTo", &[("X", "1"), ("Y", "0")]),
            w3_row(3, "LineTo", &[("X", "1"), ("Y", "1")]),
            w3_row(4, "LineTo", &[("X", "0"), ("Y", "1")]),
            w3_row(5, "LineTo", &[("X", "0"), ("Y", "0")]),
        ],
        &[("EndArrow", "5"), ("BeginArrow", "5")],
    );
    assert!(
        !closed.contains("dc-ah"),
        "a closed walk draws no line ends: {closed}"
    );
    assert!(
        closed.contains("<path") && closed.contains("L 0.00000 -0.00000"),
        "the closed contour still strokes: {closed}"
    );
    // The open control keeps its head.
    let open = render(
        vec![
            w3_row(1, "MoveTo", &[("X", "0"), ("Y", "0")]),
            w3_row(2, "LineTo", &[("X", "1"), ("Y", "1")]),
        ],
        &[("EndArrow", "5")],
    );
    assert!(
        open.contains("dc-ah"),
        "the open line keeps its head: {open}"
    );
    // A MULTI-subpath walk takes no heads either — Visio gives
    // them none (the trim_path evidence note; CodeRabbit flagged
    // the last-subpath-closed case, #278).
    let multi = render(
        vec![
            w3_row(1, "MoveTo", &[("X", "0"), ("Y", "0")]),
            w3_row(2, "LineTo", &[("X", "1"), ("Y", "0")]),
            w3_row(3, "MoveTo", &[("X", "2"), ("Y", "0")]),
            w3_row(4, "LineTo", &[("X", "3"), ("Y", "1")]),
        ],
        &[("EndArrow", "5"), ("BeginArrow", "5")],
    );
    assert!(
        !multi.contains("dc-ah"),
        "a multi-subpath walk draws no line ends: {multi}"
    );
}

/// The sibling of the PolylineTo skip above: a straight LineTo walk
/// that PADS its run with repeated endpoint rows (the UI router's
/// classic 4-row contract, #555) keeps its arrowhead. The shaft is
/// still trimmed to the kind-4 setback (0.8375 − 0.09083 = 0.74667);
/// only the head was lost, because `path_frames` took its end tangent
/// from the last — zero-length — segment.
#[test]
fn padded_duplicate_rows_keep_their_arrowhead() {
    let mut s = shape_at(1, (2.0, 2.0), 1.0, 1.0, 0.0);
    let mut rows = vec![geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)])];
    for ix in 2..=4 {
        rows.push(geo_row(ix, "LineTo", &[("X", 0.0), ("Y", 0.8375)]));
    }
    push_geo(&mut s, rows);
    s.sheet.set_cell("EndArrow", Cell::value("4"));
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(
        svg.contains("dc-ah"),
        "the padded walk draws its head: {svg}"
    );
    assert!(
        svg.contains("L 0.00000 -0.74667"),
        "the shaft is trimmed to the setback: {svg}"
    );
}

/// A walk of nothing but zero-length segments draws no head at all —
/// the backward/forward tangent search of #555 manufactures a
/// direction from padding only.
#[test]
fn padded_all_zero_length_walk_draws_no_arrowhead() {
    let mut s = shape_at(1, (2.0, 2.0), 1.0, 1.0, 0.0);
    let mut rows = vec![geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)])];
    for ix in 2..=3 {
        rows.push(geo_row(ix, "LineTo", &[("X", 0.0), ("Y", 0.0)]));
    }
    push_geo(&mut s, rows);
    s.sheet.set_cell("EndArrow", Cell::value("4"));
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(
        !svg.contains("dc-ah"),
        "a degenerate walk draws no head: {svg}"
    );
}

/// The #227 closure gate reads the walk's TRUE end, so a closed walk
/// padded with trailing endpoint copies stays headless. The walk
/// exits AT the gate — `path_frames` returns before the tangent
/// search runs — so this pins the gate, not the search; the padded
/// open walks cover the search itself.
#[test]
fn padded_closed_walk_draws_no_arrowhead() {
    let mut s = shape_at(1, (2.0, 2.0), 1.0, 1.0, 0.0);
    let mut rows = vec![geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)])];
    let corners = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.0)];
    for (i, (x, y)) in corners.into_iter().enumerate() {
        rows.push(geo_row(i as i64 + 2, "LineTo", &[("X", x), ("Y", y)]));
    }
    // Two trailing endpoint copies on top of the closing corner.
    for ix in 6..=7 {
        rows.push(geo_row(ix, "LineTo", &[("X", 0.0), ("Y", 0.0)]));
    }
    push_geo(&mut s, rows);
    s.sheet.set_cell("EndArrow", Cell::value("5"));
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(
        !svg.contains("dc-ah"),
        "a padded closed walk draws no head: {svg}"
    );
}

/// A curve followed by a zero-length tail keeps the CURVE's end
/// tangent: the search past the padding lands on the C segment, whose
/// tangent (2−1, −0−(−1)) points at 45° — not the 0° chord from the
/// path start.
#[test]
fn curve_with_a_zero_length_tail_keeps_its_arrow_tangent() {
    let mut s = shape_at(1, (2.0, 2.0), 1.0, 1.0, 0.0);
    push_geo(
        &mut s,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(
                2,
                "CubicBezTo",
                &[
                    ("X", 3.0),
                    ("Y", 0.0),
                    ("A", 1.0),
                    ("B", 1.0),
                    ("C", 2.0),
                    ("D", 1.0),
                ],
            ),
            geo_row(3, "LineTo", &[("X", 3.0), ("Y", 0.0)]),
            geo_row(4, "LineTo", &[("X", 3.0), ("Y", 0.0)]),
        ],
    );
    s.sheet.set_cell("EndArrow", Cell::value("2"));
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(
        svg.contains("dc-ah"),
        "the curve's padded tail keeps its head: {svg}"
    );
    assert!(
        svg.contains(r#"translate(3.00000 0.00000) rotate(45.0000)"#),
        "the head rides the curve's end tangent, not the chord: {svg}"
    );
}

/// The mirrored case of the regression above: LEADING duplicate rows
/// with a BeginArrow. The forward begin search skips the zero-length
/// head of the walk, the tip stays at the true start (the origin),
/// and the shaft is trimmed by the begin setback — the begin
/// outward direction is the reversed travel tangent (−90° travel →
/// +90° outward).
#[test]
fn padded_leading_duplicate_rows_keep_the_begin_arrowhead() {
    let mut s = shape_at(1, (2.0, 2.0), 1.0, 1.0, 0.0);
    push_geo(
        &mut s,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(2, "LineTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(3, "LineTo", &[("X", 0.0), ("Y", 0.8375)]),
        ],
    );
    s.sheet.set_cell("BeginArrow", Cell::value("4"));
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(
        svg.contains(r#"translate(0.00000 0.00000) rotate(90.0000)"#),
        "the begin head sits at the true start, facing outward: {svg}"
    );
    assert!(
        svg.contains("M 0.00000 -0.08583 L 0.00000 -0.83750"),
        "the shaft is trimmed by the begin setback: {svg}"
    );
}

/// A collapsed cubic (P1 ON P0) at the head of a padded walk: the
/// forward begin search lands on the C segment, whose limiting start
/// direction is P2−P0 — (1,−1) reversed faces outward at 135° — not
/// the 0° chord (CodeRabbit on PR #696).
#[test]
fn padded_collapsed_cubic_start_rides_the_limiting_tangent() {
    let mut s = shape_at(1, (2.0, 2.0), 1.0, 1.0, 0.0);
    push_geo(
        &mut s,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(2, "LineTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(
                3,
                "CubicBezTo",
                &[
                    ("X", 3.0),
                    ("Y", 0.0),
                    ("A", 0.0),
                    ("B", 0.0),
                    ("C", 1.0),
                    ("D", 1.0),
                ],
            ),
        ],
    );
    s.sheet.set_cell("BeginArrow", Cell::value("4"));
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(
        svg.contains(r#"translate(0.00000 0.00000) rotate(135.0000)"#),
        "the begin head rides the limiting start tangent, not the chord: {svg}"
    );
}

/// A collapsed cubic (P3 ON P2) with a zero-length tail: the backward
/// end search lands on the C segment, whose limiting end direction is
/// P3−P1 — (2,1) in the flipped path frame, 26.5651° — not the 0°
/// chord (CodeRabbit on PR #696).
#[test]
fn padded_collapsed_cubic_end_rides_the_limiting_tangent() {
    let mut s = shape_at(1, (2.0, 2.0), 1.0, 1.0, 0.0);
    push_geo(
        &mut s,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(
                2,
                "CubicBezTo",
                &[
                    ("X", 3.0),
                    ("Y", 0.0),
                    ("A", 1.0),
                    ("B", 1.0),
                    ("C", 3.0),
                    ("D", 0.0),
                ],
            ),
            geo_row(3, "LineTo", &[("X", 3.0), ("Y", 0.0)]),
        ],
    );
    s.sheet.set_cell("EndArrow", Cell::value("2"));
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(
        svg.contains(r#"translate(3.00000 0.00000) rotate(26.5651)"#),
        "the end head rides the limiting end tangent, not the chord: {svg}"
    );
}

/// #199 + #185: the gallery matches the 600 dpi Visio print (the
/// authoritative oracle in Analysis/arrow-gallery-visio2016.md) —
/// the open-head set 14–22 strokes instead of filling, the
/// dimension set composes ticks with rings/dots, 12 is the single
/// wide V while 43 is the double chevron, the rear arcs of
/// 5/6/8/18 are circular, and the bare ends 46–50 have no head.
#[test]
fn arrow_gallery_matches_the_visio_print() {
    // The open heads 14–22: stroked paths, never filled.
    for kind in [14, 15, 16, 17, 18, 19, 20, 21, 22] {
        let Some(parts) = arrow_spec(kind) else {
            panic!("arrow {kind} should exist");
        };
        assert!(
            parts.iter().all(|p| !p.filled),
            "arrow {kind} is an open head"
        );
    }
    // 22 is the stroked diamond (4.5 × 2.25 units).
    let parts = arrow_spec(22).unwrap();
    assert!(
        parts[0].d.contains("L-2.25,-1.125 L-4.5,0"),
        "diamond profile"
    );
    // #239: 38's diamond STROKES (the 600 dpi print's interior runs
    // a gap — the earlier "filled" read was the low-res gallery's);
    // its dot stays filled, like 34's ring stays open.
    let d38 = arrow_spec(38).unwrap();
    assert!(d38[0].circle.is_some() && d38[0].filled, "38's dot fills");
    assert!(
        !d38[1].filled && d38[1].circle.is_none(),
        "38's diamond strokes open"
    );
    // 12 is ONE wide open V; 43 is the double chevron (the print
    // correction — the old table had the two swapped up).
    let v12 = arrow_spec(12).unwrap();
    assert_eq!(v12[0].d, "M-3,-1 L0,0 L-3,1", "12 is the single wide V");
    let v43 = arrow_spec(43).unwrap();
    assert_eq!(v43[0].d.matches('M').count(), 2, "43 is the double chevron");
    // The 5/6/8/18 rears are circular arcs (exact cubic handles);
    // 5/8 concave, 6/18 convex.
    for kind in [5, 8, 6, 18] {
        let parts = arrow_spec(kind).unwrap();
        assert!(
            parts.iter().all(|p| p.d.contains('C')),
            "arrow {kind} carries the circular rear arc"
        );
    }
    let concave = arrow_spec(5).unwrap()[0].d;
    let convex = arrow_spec(6).unwrap()[0].d;
    assert!(concave.contains("C-1.68524"), "5 bows toward the tip");
    assert!(convex.contains("C-2.31476"), "6 bows away from the tip");
    // 39/40: double triangles — filled vs stroked.
    let filled = arrow_spec(39).unwrap();
    assert!(filled.iter().all(|p| p.filled));
    assert_eq!(filled[0].d.matches('M').count(), 2, "two heads");
    let open = arrow_spec(40).unwrap();
    assert!(open.iter().all(|p| !p.filled));
    // 20/41: rings; 42: a filled dot.
    for kind in [20, 41] {
        let parts = arrow_spec(kind).unwrap();
        assert!(parts.iter().all(|p| p.circle.is_some() && !p.filled));
    }
    let dot_parts = arrow_spec(42).unwrap();
    assert!(dot_parts[0].circle.is_some() && dot_parts[0].filled);
    // 25/26: two / three tick strokes in one part.
    let t2 = arrow_spec(25).unwrap();
    assert_eq!(t2[0].d.matches('M').count(), 2);
    let t3 = arrow_spec(26).unwrap();
    assert_eq!(t3[0].d.matches('M').count(), 3);
    // 35: a filled-dot part plus a tick part (composite).
    let comp = arrow_spec(35).unwrap();
    assert_eq!(comp.len(), 2);
    assert!(comp[0].filled && comp[0].circle.is_some());
    assert!(!comp[1].filled && comp[1].circle.is_none());
    // 9 leans "/" through the tip; 23 leans "\" behind it (the
    // print's two slanted ticks oppose).
    assert_eq!(arrow_spec(9).unwrap()[0].d, "M1,-1 L-1,1");
    assert_eq!(arrow_spec(23).unwrap()[0].d, "M-2.9,-1 L-0.9,1");
    // 46–50: bare ends.
    for kind in [46, 47, 48, 49, 50] {
        assert!(arrow_spec(kind).is_none(), "arrow {kind} is bare");
    }
}

/// #199 + #185 smoke: a line with EndArrow renders the head from
/// the verified table at its measured size — the open diamond 22
/// strokes with its shaft trimmed to the rear, the classic
/// triangle 4 fills with the shaft under its fill, the zero-weight
/// line uses the C[size] + 0.75 pt unit, and the bare end 46
/// carries no head.
#[test]
fn arrow_markers_render_from_the_verified_table() {
    let fixture = |kind: i64| -> String {
        let mut shape = Shape {
            id: 1,
            ..Shape::default()
        };
        shape
            .sheet
            .set_cell("EndArrow", Cell::value(kind.to_string()));
        shape.sheet.children.push(SheetChild::Section(Section {
            name: "Geometry".into(),
            rows: vec![
                Row {
                    t: Some("MoveTo".into()),
                    ix: 0,
                    cells: vec![
                        ("X".into(), Cell::value("0")),
                        ("Y".into(), Cell::value("0")),
                    ],
                    ..Row::default()
                },
                Row {
                    t: Some("LineTo".into()),
                    ix: 1,
                    cells: vec![
                        ("X".into(), Cell::value("2")),
                        ("Y".into(), Cell::value("0")),
                    ],
                    ..Row::default()
                },
            ],
            ..Section::default()
        }));
        let mut page = Page {
            id: 1,
            name: "Page-1".into(),
            ..Page::default()
        };
        page.shapes.push(shape);
        let mut doc = Document::default();
        doc.pages.push(page);
        render_page(&doc, &doc.pages[0]).expect("render")
    };
    // The unit at the default 0.75 pt pen, size 2: 0.75/72 +
    // 2.52/72 = 0.045417 in.
    let unit = 0.75 / 72.0 + 2.52 / 72.0;
    // #239: the diamonds trim TWO PENS short of their rear vertex
    // (the ink-tangency rule), so 22's setback is 4.5·unit − 2·pen.
    let pen = 0.75 / 72.0;
    // The open diamond 22 strokes, and its setback trims the shaft
    // to 2 − (4.5·unit − 2·pen).
    let open22 = fixture(22);
    assert!(open22.contains("dc-ah"), "head attached: {open22}");
    assert!(open22.contains("M0,0 L-2.25,-1.125 L-4.5,0 L-2.25,1.125 Z"));
    assert!(open22.contains("fill=\"none\" stroke=\"#000000\""));
    let cut = 2.0 - (4.5 * unit - 2.0 * pen);
    assert!(
        open22.contains(&format!("{cut:.5}")),
        "the shaft trims two pens short of the diamond's rear: {open22}"
    );
    // 34 (ring + open diamond) trims the same rule under its 6-unit
    // rear; 38's diamond STROKES (the #239 fixture pass: the print's
    // interior is hollow) and trims identically.
    let comp34 = fixture(34);
    let cut34 = 2.0 - (6.0 * unit - 2.0 * pen);
    assert!(
        comp34.contains(&format!("{cut34:.5}")),
        "34 trims two pens short of its rear: {comp34}"
    );
    let comp38 = fixture(38);
    assert!(
        comp38.contains("M-1.5,0 L-3.75,-1.125 L-6,0 L-3.75,1.125 Z\" fill=\"none\""),
        "38's diamond strokes open (the print's interior is hollow): {comp38}"
    );
    assert!(
        comp38.contains(&format!("{cut34:.5}")),
        "38 trims with the diamond rule: {comp38}"
    );
    // The classic triangle 4 fills; its 2-unit setback hides under
    // the fill (trim to 2 − 2·unit).
    let classic4 = fixture(4);
    assert!(classic4.contains("dc-ah"), "head attached: {classic4}");
    assert!(classic4.contains("<path d=\"M0,0 L-2,-1 L-2,1 Z\" fill=\"#000000\"/>"));
    assert!(classic4.contains(&format!("{:.5}", 2.0 - 2.0 * unit)));
    // The bare end 46 carries no head at all.
    let bare46 = fixture(46);
    assert!(!bare46.contains("dc-ah"), "bare ends carry no head");
}

/// #185: the shaft trim — a straight line shortens from each end
/// by the physical setbacks, closed loops and multi-subpath data
/// stay untouched, a cut that would consume the path keeps the
/// original, a quadratic splits exactly onto the original curve,
/// and an arc sub-span lands on the cut angle.
#[test]
fn trim_path_cuts_open_contours_only_and_exactly() {
    // Straight line: symmetric and one-sided trims.
    assert_eq!(
        trim_path("M 0 0 L 1 0 ", 0.1, 0.1),
        "M 0.10000 0.00000 L 0.90000 0.00000"
    );
    assert_eq!(
        trim_path("M 0 0 L 1 0 ", 0.0, 0.25),
        "M 0.00000 0.00000 L 0.75000 0.00000"
    );
    assert_eq!(
        trim_path("M 0 0 L 1 0 ", 0.25, 0.0),
        "M 0.25000 0.00000 L 1.00000 0.00000"
    );
    // A closed loop never trims.
    let closed = "M 0 0 L 1 0 L 1 1 L 0 0";
    assert_eq!(trim_path(closed, 0.1, 0.1), closed);
    // Multi-subpath data never trims.
    let multi = "M 0 0 L 1 0 M 2 0 L 3 0";
    assert_eq!(trim_path(multi, 0.1, 0.1), multi);
    // A cut that would consume the whole path keeps the original.
    assert_eq!(trim_path("M 0 0 L 1 0 ", 0.6, 0.6), "M 0 0 L 1 0 ");
    // Malformed data comes back untouched.
    assert_eq!(trim_path("garbage", 1.0, 1.0), "garbage");
    // A quadratic splits exactly: the trimmed sub-curve's endpoint
    // is the original at the cut parameter, and its own middle is
    // the original at half the kept span.
    let q = "M 0 0 Q 1 2 2 0 ";
    let samples = segment_samples('Q', &[1.0, 2.0, 2.0, 0.0], (0.0, 0.0));
    let total = polyline_length(&samples);
    let t_cut = sample_time_at_length(&samples, total - 0.5);
    let trimmed = trim_path(q, 0.0, 0.5);
    let expected_end = quad_at((0.0, 0.0), (1.0, 2.0), (2.0, 0.0), t_cut);
    assert!(
        trimmed.contains(&format!("{:.5} {:.5}", expected_end.0, expected_end.1)),
        "the cut lands on the curve: {trimmed}"
    );
    let q_part = trimmed.split("Q ").nth(1).expect("sub-quadratic");
    let nums: Vec<f64> = q_part
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    let got = quad_at((0.0, 0.0), (nums[0], nums[1]), (nums[2], nums[3]), 0.5);
    let want = quad_at((0.0, 0.0), (1.0, 2.0), (2.0, 0.0), t_cut * 0.5);
    assert!(
        (got.0 - want.0).abs() < 1e-4 && (got.1 - want.1).abs() < 1e-4,
        "the sub-quadratic tracks the original: {got:?} vs {want:?}"
    );
    // An arc sub-span: trimming a semicircle by a quarter of its
    // length lands the endpoint at the 270° point (1, -1), small
    // arc, sweep preserved.
    let a = "M 0 0 A 1 1 0 0 1 2 0 ";
    let trimmed = trim_path(a, 0.0, std::f64::consts::PI / 2.0);
    let a_part = trimmed.split("A ").nth(1).expect("sub-arc");
    let nums: Vec<f64> = a_part
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    assert!(
        (nums[5] - 1.0).abs() < 5e-3 && (nums[6] + 1.0).abs() < 5e-3,
        "the arc cut lands at the quarter point: {trimmed}"
    );
    assert_eq!(nums[3], 0.0, "the quarter arc is not large");
    assert_eq!(nums[4], 1.0, "the sweep survives the split");
}
