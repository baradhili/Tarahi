//! Stroke weight plumbing: the half-octave floor, canvas-layer hairline/dash/arrow-pen flooring, hatch device-pixel scaling, line caps, and dash arrays.

use super::*;

#[test]
fn line_pattern_dasharrays_scale_with_weight() {
    // #171 measured the INK (the owner-authored lines.vsdx fixture
    // printed at 600 dpi — Analysis/line-patterns-visio2016.md);
    // #235 reconciles it with MisterDiagram's canonical grammar:
    // Visio strokes dashes with ROUND caps, so the emitted
    // geometry is ink − 1w per mark / ink + 1w per gap (pattern 2
    // = the canonical 7/5, 14 = 9/3/3, 21 = 39/9/15/9), and dots
    // (ink 1w) become the 0.0001w tangent lead with the following
    // gap returning it — same painted ink, canonical parameters.
    // The values below are the CANONICAL GEOMETRY × weight, dotted
    // against the three witnessed grammar entries.
    let w = 0.02; // the fixture's weight
    let arr = |p: f64| line_dasharray(p, w);
    assert_eq!(arr(2.0).as_deref(), Some("0.14000 0.10000")); // canonical 7/5
    assert_eq!(arr(3.0).as_deref(), Some("0.0000020000 0.10000"));
    assert_eq!(
        arr(4.0).as_deref(),
        Some("0.14000 0.10000 0.0000020000 0.10000")
    );
    assert_eq!(
        arr(5.0).as_deref(),
        Some("0.14000 0.10000 0.0000020000 0.10000 0.0000020000 0.10000")
    );
    assert_eq!(
        arr(6.0).as_deref(),
        Some("0.14000 0.10000 0.14000 0.10000 0.0000020000 0.10000")
    );
    assert_eq!(arr(7.0).as_deref(), Some("0.38000 0.10000 0.14000 0.10000"));
    assert_eq!(
        arr(8.0).as_deref(),
        Some("0.38000 0.10000 0.14000 0.10000 0.14000 0.10000")
    );
    assert_eq!(arr(9.0).as_deref(), Some("0.06000 0.06000"));
    assert_eq!(arr(10.0).as_deref(), Some("0.0000020000 0.06000"));
    assert_eq!(
        arr(11.0).as_deref(),
        Some("0.06000 0.06000 0.0000020000 0.06000")
    );
    assert_eq!(
        arr(12.0).as_deref(),
        Some("0.06000 0.06000 0.0000020000 0.06000 0.0000020000 0.06000")
    );
    assert_eq!(
        arr(13.0).as_deref(),
        Some("0.06000 0.06000 0.06000 0.06000 0.0000020000 0.06000")
    );
    assert_eq!(
        arr(14.0).as_deref(),
        Some("0.18000 0.06000 0.06000 0.06000") // canonical 9/3/3
    );
    assert_eq!(
        arr(15.0).as_deref(),
        Some("0.18000 0.06000 0.06000 0.06000 0.06000 0.06000")
    );
    assert_eq!(arr(16.0).as_deref(), Some("0.30000 0.18000"));
    assert_eq!(arr(17.0).as_deref(), Some("0.0000020000 0.18000"));
    assert_eq!(
        arr(18.0).as_deref(),
        Some("0.30000 0.18000 0.0000020000 0.18000")
    );
    assert_eq!(
        arr(19.0).as_deref(),
        Some("0.30000 0.18000 0.0000020000 0.18000 0.0000020000 0.18000")
    );
    assert_eq!(
        arr(20.0).as_deref(),
        Some("0.30000 0.18000 0.30000 0.18000 0.0000020000 0.18000")
    );
    assert_eq!(
        arr(21.0).as_deref(),
        Some("0.78000 0.18000 0.30000 0.18000") // canonical 39/9/15/9
    );
    assert_eq!(
        arr(22.0).as_deref(),
        Some("0.78000 0.18000 0.30000 0.18000 0.30000 0.18000")
    );
    assert_eq!(arr(23.0).as_deref(), Some("0.02000 0.04000"));
    // Solid (1) and hidden (0, handled at the call site) render
    // without a dasharray; so do out-of-gallery values.
    assert!(line_dasharray(1.0, w).is_none());
    assert!(line_dasharray(0.0, w).is_none());
    assert!(line_dasharray(24.0, w).is_none());
}

/// #235: an explicit-zero LineWeight keeps zero — SVG paints
/// nothing at stroke-width 0, and the old `.max(0.001)` fallback
/// pen drew stray hairlines Visio never shows.
#[test]
fn explicit_zero_line_weight_paints_nothing() {
    let doc = Document::default();
    let mut s = Shape::default();
    s.sheet.set_cell("LineWeight", Cell::value("0"));
    s.sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".into(),
        ix: 0,
        rows: vec![
            w3_row(1, "MoveTo", &[("X", "0"), ("Y", "0")]),
            w3_row(2, "LineTo", &[("X", "1"), ("Y", "1")]),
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
    assert!(
        out.contains(r#"stroke-width="0.00000""#),
        "an explicit zero stays zero: {out}"
    );
    assert!(
        !out.contains(r#"stroke-width="0.001"#),
        "no fallback pen: {out}"
    );
}

/// #355: the canvas stroke floor is one device pixel quantized to
/// half-octaves — constant across a √2 zoom span (so a layer's SVG
/// changes only at a class boundary) and exactly 1 px wide at each
/// class's bottom ppi.
#[test]
fn stroke_floor_quantizes_to_half_octaves() {
    let floor_px = |ppi: f64| stroke_floor_in(ppi as f32) * ppi;
    // One device pixel at each class bottom (2^(k/2) ppi) — probed
    // just inside the boundary, where 2·log2 lands solidly on the
    // class (exactly AT an odd-k bottom it can round a hair under
    // and take the coarser class: a measure-zero ppi whose floor is
    // then 1.41 px instead of 1.0 — harmless and stable).
    for k in 8..=18 {
        let bottom = 2f64.powf(k as f64 / 2.0) * 1.0001;
        assert!(
            (floor_px(bottom) - 1.0).abs() < 1e-3,
            "2^({k}/2) ppi: {} px",
            floor_px(bottom)
        );
        // Constant in INCHES through the class interior (the SVG
        // bytes only change at a class boundary), and a fresh class
        // one half-octave up floors thinner — in pixels a floored
        // line runs 1 to 1.41 px through the class.
        assert_eq!(
            stroke_floor_in((bottom * 1.2) as f32),
            stroke_floor_in(bottom as f32),
            "the floor is class-constant"
        );
        assert!(
            stroke_floor_in((bottom * 1.5) as f32) < stroke_floor_in(bottom as f32),
            "the next class floors thinner (zooming in widens nothing)"
        );
    }
    // Degenerate densities floor nothing.
    assert_eq!(stroke_floor_in(0.0), 0.0);
    assert_eq!(stroke_floor_in(-96.0), 0.0);
    assert_eq!(stroke_floor_in(f32::NAN), 0.0);
}

/// The canvas stroke floor (#355): a layer rendered with a device
/// ppi raises a sub-pixel stroke to one device pixel (Visio keeps
/// hairlines visible on screen; tiny-skia fades them to gray
/// coverage), while an export (no ppi), an explicit zero weight
/// (#235), and a stroke already above the floor keep their authored
/// bytes.
#[test]
fn canvas_layer_floors_hairlines_to_one_device_pixel() {
    let stroke_w = |svg: &str| -> f64 {
        svg.split("stroke-width=\"")
            .nth(1)
            .and_then(|t| t.split('"').next())
            .and_then(|t| t.parse().ok())
            .unwrap()
    };
    // Thin authored weight (also the fixture default 0.0104): floored
    // on the canvas, authored in an export.
    let ppi = 96.0f32;
    let floor = stroke_floor_in(ppi);
    let thin = || {
        let mut s = shape_at(1, (4.0, 5.0), 2.0, 1.0, 0.0);
        push_geo(
            &mut s,
            vec![
                geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
                geo_row(2, "LineTo", &[("X", 2.0), ("Y", 0.0)]),
                geo_row(3, "LineTo", &[("X", 2.0), ("Y", 1.0)]),
                geo_row(4, "LineTo", &[("X", 0.0), ("Y", 1.0)]),
                geo_row(5, "LineTo", &[("X", 0.0), ("Y", 0.0)]),
            ],
        );
        s
    };
    let rect_doc = |weight: &str| {
        let mut s = thin();
        s.sheet.set_cell("LineWeight", Cell::value(weight));
        page_fixture(vec![s])
    };
    let (doc, page) = rect_doc("0.0104");
    let bounds = (3.0, 4.0, 4.0, 3.0);
    let (_, export) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, None, None).unwrap();
    assert!((stroke_w(&export) - 0.0104).abs() < 1e-5, "{export}");
    let (_, canvas) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, Some(ppi), None).unwrap();
    assert!(
        (stroke_w(&canvas) - floor).abs() < 1e-5,
        "thin stroke floored to {floor}: {canvas}"
    );
    // The render's witnesses: the floored physical width, and the
    // device-dependence flag (the cache's reuse inputs).
    assert!(
        (layer_render_min_stroke_in() - floor).abs() < 1e-9,
        "physical min sees the floored value"
    );
    assert!(layer_render_floored_a_stroke());
    // Two ppis in the SAME half-octave serialize identically (the
    // cache's reuse contract), one class apart differs.
    let (_, same_class) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, Some(ppi * 1.2), None).unwrap();
    assert_eq!(canvas, same_class, "class-constant floor");
    let (_, next_class) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, Some(ppi * 1.5), None).unwrap();
    assert_ne!(canvas, next_class, "a class crossing re-floors");
    // An explicit zero stays zero on the canvas (#235).
    let (doc, page) = rect_doc("0");
    let (_, svg) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, Some(ppi), None).unwrap();
    assert_eq!(stroke_w(&svg), 0.0, "explicit zero stays zero: {svg}");
    // A stroke above the floor keeps its authored width.
    let (doc, page) = rect_doc("0.05");
    let (_, svg) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, Some(ppi), None).unwrap();
    assert!((stroke_w(&svg) - 0.05).abs() < 1e-5, "{svg}");
    // The thick render records its authored physical width and floors
    // nothing.
    assert!((layer_render_min_stroke_in() - 0.05).abs() < 1e-9);
    assert!(!layer_render_floored_a_stroke());
    // A NoLine shape emits no stroke at all, so the witnesses stay
    // clean — a hidden default-thin line must not make fill-only
    // shapes device-dependent (CodeRabbit on the #355 wave).
    let mut nl = thin();
    if let Some(SheetChild::Section(sec)) = nl.sheet.children.last_mut() {
        sec.cells.push(("NoLine".into(), Cell::value("1")));
    }
    let (doc, page) = page_fixture(vec![nl]);
    let (_, svg) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, Some(ppi), None).unwrap();
    assert!(!svg.contains("stroke-width"), "{svg}");
    assert!(!layer_render_floored_a_stroke());
    assert_eq!(layer_render_min_stroke_in(), f64::INFINITY);
}

/// #355 follow-up: a floored dashed hairline scales its dash array by
/// the same factor as the width — dashes stay visible when zoomed out
/// instead of merging into a solid line (Visio keeps thin dashed
/// connectors dashed). The export keeps the authored scaling.
#[test]
fn canvas_layer_scales_dashes_with_the_floor() {
    let mut s = shape_at(1, (4.0, 5.0), 2.0, 1.0, 0.0);
    push_geo(
        &mut s,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(2, "LineTo", &[("X", 2.0), ("Y", 0.0)]),
        ],
    );
    s.sheet.set_cell("LineWeight", Cell::value("0.0104"));
    s.sheet.set_cell("LinePattern", Cell::value("2"));
    let (doc, page) = page_fixture(vec![s]);
    let bounds = (3.0, 4.0, 4.0, 3.0);
    let dasharray = |svg: &str| -> String {
        svg.split("stroke-dasharray=\"")
            .nth(1)
            .and_then(|t| t.split('"').next())
            .unwrap_or_default()
            .to_string()
    };
    let ppi = 96.0f32;
    let (_, export) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, None, None).unwrap();
    assert_eq!(
        dasharray(&export),
        line_dasharray(2.0, 0.0104).unwrap(),
        "export dashes scale with the authored weight"
    );
    let (_, canvas) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, Some(ppi), None).unwrap();
    assert_eq!(
        dasharray(&canvas),
        line_dasharray(2.0, stroke_floor_in(ppi)).unwrap(),
        "canvas dashes scale with the floored weight"
    );
}

/// #355: an open arrowhead's pen floors with the shaft (the head
/// outline stays a visible line zoomed out) while its geometry keeps
/// the authored `LineWeight + C[size]` unit law (#199/#185).
#[test]
fn canvas_layer_floors_arrowhead_pens() {
    let mut s = shape_at(1, (4.0, 5.0), 2.0, 1.0, 0.0);
    push_geo(
        &mut s,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(2, "LineTo", &[("X", 2.0), ("Y", 0.0)]),
        ],
    );
    s.sheet.set_cell("LineWeight", Cell::value("0.0104"));
    s.sheet.set_cell("EndArrow", Cell::value("15")); // an open, stroked head
    s.sheet.set_cell("EndArrowSize", Cell::value("2"));
    let (doc, page) = page_fixture(vec![s]);
    let bounds = (3.0, 4.0, 4.0, 3.0);
    // The head's pen inside the scaled group, times the group scale
    // (unit), is the ink width on paper.
    let head_ink = |svg: &str| -> f64 {
        let g = svg.split(r#"class="dc-ah""#).nth(1).expect("head group");
        let scale: f64 = g
            .split("scale(")
            .nth(1)
            .and_then(|t| t.split(')').next())
            .and_then(|t| t.trim().parse().ok())
            .unwrap();
        let pen: f64 = g
            .split("stroke-width=\"")
            .nth(1)
            .and_then(|t| t.split('"').next())
            .and_then(|t| t.parse().ok())
            .unwrap();
        pen * scale
    };
    let (_, export) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, None, None).unwrap();
    assert!((head_ink(&export) - 0.0104).abs() < 2e-5, "{export}");
    let (_, canvas) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, Some(96.0), None).unwrap();
    assert!(
        (head_ink(&canvas) - stroke_floor_in(96.0)).abs() < 2e-5,
        "the head pen floors with the shaft: {canvas}"
    );
}

/// #355 second case: legacy fill-pattern hatches are device-pixel
/// geometry — measured live, Visio keeps an 8-px period and 1-px
/// lines at every export dpi. On the canvas both scale by the stroke
/// floor's factor (the pen floors; the period keeps 8 device px);
/// an export keeps the authored 96-dpi values.
#[test]
fn canvas_layer_scales_hatch_pattern_to_device_pixels() {
    let mut s = shape_at(1, (4.0, 5.0), 2.0, 1.0, 0.0);
    push_geo(
        &mut s,
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(2, "LineTo", &[("X", 2.0), ("Y", 0.0)]),
            geo_row(3, "LineTo", &[("X", 2.0), ("Y", 1.0)]),
            geo_row(4, "LineTo", &[("X", 0.0), ("Y", 1.0)]),
            geo_row(5, "LineTo", &[("X", 0.0), ("Y", 0.0)]),
        ],
    );
    s.sheet.set_cell("FillPattern", Cell::value("4")); // cross-hatch
    s.sheet.set_cell("FillForegnd", Cell::value("#c0504d"));
    s.sheet.set_cell("FillBkgnd", Cell::value("#f2f2f2"));
    let (doc, page) = page_fixture(vec![s]);
    let bounds = (3.0, 4.0, 4.0, 3.0);
    let hatch_pen = |svg: &str| -> f64 {
        svg.split("stroke-width=\"")
            .nth(1)
            .and_then(|t| t.split('"').next())
            .and_then(|t| t.parse().ok())
            .unwrap()
    };
    let (_, export) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, None, None).unwrap();
    assert!((hatch_pen(&export) - 1.0 / 96.0).abs() < 1e-5, "{export}");
    let (_, canvas) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, Some(64.0), None).unwrap();
    let floor = stroke_floor_in(64.0);
    assert!(
        (hatch_pen(&canvas) - floor).abs() < 1e-5,
        "hatch pen floors: {canvas}"
    );
    // The period keeps ~8 device px: the hatch line count over the
    // 2×1 in box drops against the export's 1/12-in grid (at 64 ppi
    // the export grid would be 5.33 px — moiré; the floored one is
    // 8×(64·floor) device px ≈ 8–11).
    let lines = |svg: &str| svg.matches("L ").count();
    assert!(
        lines(&canvas) < lines(&export),
        "device-scaled period thins the grid: {} vs {}",
        lines(&canvas),
        lines(&export)
    );
    // High density scales DOWN too (CodeRabbit on the #355 wave):
    // Visio's 8-px/1-px brush holds at EVERY dpi, so at 192 ppi the
    // pen derives from the floor (class 15: ~1.06 px) instead of the
    // authored 1/96-in 2-px pen, and the render is device-dependent
    // there as well.
    let (_, hi) =
        render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, Some(192.0), None).unwrap();
    assert!(
        (hatch_pen(&hi) - stroke_floor_in(192.0)).abs() < 1e-5,
        "high density derives the pen from the floor: {hi}"
    );
    assert!(layer_render_floored_a_stroke());
    assert!(lines(&hi) > lines(&export));
}

/// A master's `LineCap` formula evaluates with the instance's size,
/// not the master's cached value (Greptile on PR #342): `Width`
/// cached as 1 (flat) on a 1 in master is 2 (extended) on a 2 in
/// instance.
#[test]
fn line_cap_formulas_use_the_instance() {
    let mut master = rect_shape(1, (1.0, 1.0));
    master.sheet.set_cell("Width", Cell::value("1"));
    master.sheet.set_cell("Height", Cell::value("1"));
    master.sheet.set_cell(
        "LineCap",
        Cell {
            v: Some("1".into()),
            f: Some("Width".into()),
            ..Cell::default()
        },
    );
    let mut inst = shape_at(1, (4.0, 5.0), 2.0, 1.0, 0.0);
    inst.master = Some(7);
    let (mut doc, page) = page_fixture(vec![inst]);
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![master],
        ..vsdx::model::Master::default()
    });
    let svg = render_page(&doc, &page).unwrap();
    assert!(svg.contains(r#"stroke-linecap="square""#), "{svg}");
    assert!(!svg.contains(r#"stroke-linecap="butt""#), "{svg}");
}

/// LineCap (Visio 2021 witness, b04): 0 round ends and corners
/// (the default), 1 flat, 2 square-extended; a walk that returns to
/// its start closes with `Z` so the start corner joins too.
#[test]
fn line_cap_and_closed_corner() {
    assert!(cap_attr(0, false).contains(r#"stroke-linecap="round""#));
    assert!(cap_attr(1, false).contains(r#"stroke-linecap="butt""#));
    assert!(cap_attr(2, false).contains(r#"stroke-linecap="square""#));
    assert!(
        !cap_attr(1, true).contains("linecap"),
        "dashes keep #235's caps"
    );
    // The join still follows LineCap when dashed (CodeRabbit on PR
    // #342).
    assert!(cap_attr(1, true).contains(r#"stroke-linejoin="miter""#));
    assert!(cap_attr(2, true).contains(r#"stroke-linejoin="miter""#));
    assert!(cap_attr(0, true).contains(r#"stroke-linejoin="round""#));
    assert!(close_returning_path("M 0 0 L 1 0 L 1 1 L 0 0").ends_with(" Z"));
    assert_eq!(
        close_returning_path("M 0 0 L 1 0 L 1 1"),
        "M 0 0 L 1 0 L 1 1"
    );
    let mut s = rect_shape(1, (2.0, 2.0));
    s.sheet.set_cell("LineCap", Cell::value("2"));
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert!(svg.contains(r#"Z" fill="none""#), "{svg}");
    assert!(svg.contains(r#"stroke-linecap="square""#), "{svg}");
}
