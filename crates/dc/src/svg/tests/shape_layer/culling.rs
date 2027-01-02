//! Layer serialization scope: viewbox and cull-rect omission, frame negative scales, and the sample-primitives renderer agreement.

use super::*;

#[test]
fn layer_svg_scopes_the_viewbox_and_skips_hidden() {
    let (doc, page) = page_fixture(vec![shape_at(1, (4.0, 5.0), 2.0, 1.0, 0.0)]);
    let bounds = (1.0, 2.0, 3.0, 4.0);
    let svg = render_shape_layer(&doc, &page, 1, &[], bounds).unwrap();
    assert!(
        svg.contains(r#"viewBox="1.00000 2.00000 3.00000 4.00000""#),
        "viewBox must be the given bounds: {svg}"
    );
    assert!(svg.contains("<g transform"), "the shape is drawn");
    // A hidden root emits the (empty) svg only — same skip the
    // page renderer applies to hidden members.
    let mut hidden_shape = shape_at(1, (4.0, 5.0), 2.0, 1.0, 0.0);
    hidden_shape.sheet.set_cell("LayerMember", Cell::value("2"));
    let (doc, page) = page_fixture(vec![hidden_shape]);
    let svg = render_shape_layer(&doc, &page, 1, &[2], bounds).unwrap();
    assert!(
        !svg.contains("<g transform"),
        "hidden root must not draw: {svg}"
    );
}

/// #236: the culled patch serialization omits every subtree node
/// whose ink box misses the (padded) cull rect and keeps the ones
/// it covers — the serialize+parse saving is real, and a
/// regression to full serialization would re-include the far
/// shape's ink. The group node itself always stays (its subtree
/// box spans both leaves).
#[test]
fn culled_serialization_omits_shapes_outside_the_cull_rect() {
    // A group with two disjoint leaves: red left, green right.
    // Real Geometry rows, so the leaves actually paint.
    let rect_rows = |w: f64, h: f64| {
        vec![
            geo_row(1, "MoveTo", &[("X", 0.0), ("Y", 0.0)]),
            geo_row(2, "LineTo", &[("X", w), ("Y", 0.0)]),
            geo_row(3, "LineTo", &[("X", w), ("Y", h)]),
            geo_row(4, "LineTo", &[("X", 0.0), ("Y", h)]),
            geo_row(5, "LineTo", &[("X", 0.0), ("Y", 0.0)]),
        ]
    };
    let mut left = shape_at(2, (0.5, 0.5), 0.6, 0.4, 0.0);
    left.sheet.set_cell("FillForegnd", Cell::value("#ff2200"));
    push_geo(&mut left, rect_rows(0.6, 0.4));
    let mut right = shape_at(3, (2.5, 0.5), 0.6, 0.4, 0.0);
    right.sheet.set_cell("FillForegnd", Cell::value("#22cc00"));
    push_geo(&mut right, rect_rows(0.6, 0.4));
    let mut group = shape_at(1, (3.0, 5.0), 3.0, 1.0, 0.0);
    group.sub_shapes = vec![left, right];
    let (doc, page) = page_fixture(vec![group]);
    let bounds = shape_ink_bounds(&doc, &page, 1).unwrap();
    // The cull rect covers the LEFT leaf's x range only (the
    // leaves share their y range, so x does the separating).
    let cull = (bounds.0, bounds.1, 1.4, bounds.3);
    let (_, culled) =
        render_shape_layer_opts_culled(&doc, &page, 1, &[], bounds, None, None, cull, None)
            .unwrap();
    assert!(
        culled.contains("#ff2200"),
        "the covered leaf stays in the patch: {culled}"
    );
    assert!(
        !culled.contains("#22cc00"),
        "the far leaf is omitted from the patch serialization: {culled}"
    );
    // The full serialization keeps both.
    let (_, full) = render_shape_layer_opts(&doc, &page, 1, &[], bounds, None, None, None).unwrap();
    assert!(full.contains("#ff2200") && full.contains("#22cc00"));
}

/// The geometry frame keeps the sign of a negative instance size:
/// master width 2, instance width −4 → scale −2 → frame 2, so a
/// fractional vertex at 0.5 lands at −2 after `emit_pt`'s scale,
/// not at 1e12 (Greptile on PR #329).
#[test]
fn frame_dim_keeps_negative_scales() {
    assert!((frame_dim(-4.0, -2.0) - 2.0).abs() < 1e-12);
    assert!((0.5 * frame_dim(-4.0, -2.0) * -2.0 - -2.0).abs() < 1e-12);
    assert!((frame_dim(3.0, 1.5) - 2.0).abs() < 1e-12);
    assert_eq!(frame_dim(3.0, 0.0), 3.0, "a zero scale keeps the dim");
}

#[test]
fn sample_primitives_match_the_renderer() {
    // #452 A10: the public sample primitives ARE the renderer's own
    // numbers — the dash geometry is the numeric core of the emitted
    // string, the stroke is the weight (with the arrow paths'
    // zero-weight nominal), and the arrow sample scales the gallery
    // by the same size law emit_arrow_head uses.
    let w = 0.02;
    for p in [2.0, 3.0, 4.0, 14.0, 21.0] {
        let geom = dasharray_geometry(p, w).unwrap();
        let printed = line_dasharray(p, w).unwrap();
        let tokens: Vec<&str> = printed.split(' ').collect();
        assert_eq!(geom.len(), tokens.len(), "pattern {p}");
        for (g, t) in geom.iter().zip(&tokens) {
            let parsed: f64 = t.parse().unwrap();
            // The string rounds to 5 decimals (10 under the floor),
            // so the core and the print agree to the print precision.
            let tol = if *g < 1e-4 { 5e-11 } else { 5.1e-6 };
            assert!(
                (g - parsed).abs() < tol,
                "pattern {p}: geometry {g} vs printed {parsed}"
            );
        }
    }
    // Gallery edges: 0/1 solid (None), out-of-gallery too.
    assert!(dasharray_geometry(0.0, w).is_none());
    assert!(dasharray_geometry(1.0, w).is_none());
    assert!(dasharray_geometry(24.0, w).is_none());
    // Weights scale every length.
    let light: Vec<f64> = dasharray_geometry(2.0, 0.01).unwrap();
    assert!(light
        .iter()
        .all(|v| (v / 0.01 - 7.0).abs() < 1e-6 || (v / 0.01 - 5.0).abs() < 1e-6));

    // The stroke of a weight: the weight; hairline takes the nominal.
    assert_eq!(sample_stroke_in(w), w);
    assert!((sample_stroke_in(0.0) - 0.75 / 72.0).abs() < 1e-12);

    // The arrowhead sample: same unit law, same gallery, same
    // nothing-draws kinds (46–50) as the renderer.
    let (unit, parts) = arrow_sample(1, 3.0, w).unwrap();
    assert!((unit - (w + 3.24 / 72.0)).abs() < 1e-12, "weight + C[3]");
    assert!(!parts.is_empty());
    assert!(arrow_sample(47, 3.0, w).is_none(), "kind 47 draws nothing");
    // Size clamps into 0–6 like the renderer.
    let (clamped,) = (arrow_sample(2, 9.0, w).unwrap(),);
    assert!((clamped.0 - (w + 18.0 / 72.0)).abs() < 1e-12, "C[6]");
}
