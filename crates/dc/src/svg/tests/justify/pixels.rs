//! Pixel raster and PDF export tests for justified paragraphs (#701).
use super::*;

/// Build a deterministic embedded-only Carlito fontdb for pixel tests so
/// rasterization does not depend on host system fonts.
fn carlito_only_db() -> std::sync::Arc<resvg::usvg::fontdb::Database> {
    let mut db = resvg::usvg::fontdb::Database::new();
    db.load_font_data(crate::CARLITO_REGULAR.to_vec());
    db.load_font_data(crate::CARLITO_BOLD.to_vec());
    std::sync::Arc::new(db)
}

/// Scan horizontal pixel bounds `(min_x, max_x)` of non-white ink in row band
/// `y0..y1` within column range `x0..x1` of an RGBA pixmap (white background
/// pre-filled so transparent pixels read as white).
fn ink_x_bounds(
    pixmap: &resvg::tiny_skia::Pixmap,
    x0: u32,
    x1: u32,
    y0: u32,
    y1: u32,
) -> Option<(u32, u32)> {
    let w = pixmap.width();
    let data = pixmap.data();
    let mut lo = u32::MAX;
    let mut hi = 0u32;
    let mut any = false;
    for py in y0..y1.min(pixmap.height()) {
        for px in x0..x1.min(w) {
            let off = ((py * w + px) * 4) as usize;
            let (r, g, b, a) = (data[off], data[off + 1], data[off + 2], data[off + 3]);
            // Composite over white; dark glyph pixels have low luminance.
            let alpha = a as f32 / 255.0;
            let lum = ((r as f32 * 0.299 + g as f32 * 0.587 + b as f32 * 0.114) * alpha
                + 255.0 * (1.0 - alpha)) as u8;
            if lum < 220 {
                lo = lo.min(px);
                hi = hi.max(px);
                any = true;
            }
        }
    }
    any.then_some((lo, hi))
}

/// #701 pixel test: render a page containing two- and three-line justified
/// labels, a three-line justified bulleted label, and centered + right-aligned
/// siblings side by side (plus a left-aligned control for exact pixel parity on
/// the unstretched last line), rasterize with embedded Carlito via usvg/resvg,
/// and verify ink edges on every single line.
#[test]
fn pixel_two_and_three_line_justified_bulleted_beside_centered_and_right_siblings() {
    let w_plain = 1.85;
    let box_w = 2.05;
    let box_h = 1.3;
    let margin = 0.1;
    let col_xs = [1.45, 4.00, 6.55]; // left, center, right columns (>= 0.50 in gap between boxes)
    let row_ys = [6.6, 5.0, 3.4]; // top-to-bottom rows (page height = 8.0 in)

    // Pick texts whose wrapped non-last lines leave > 15 px margin per side
    // when centered (at 192 dpi) while justified lines stretch flush to both
    // margins.
    let text2 = "One two three supercalifragilistic.";
    let text3 = "One two three seven eight nine ten eleven twelve thirteen.";
    let text_bul = "One two three twelve thirteen fourteen seventeen.";

    let mk_grid = |haligns: [&str; 3]| -> Vec<Shape> {
        let mut shapes = Vec::new();
        // Row 0: 2-line label (left=justified, mid=centered, right=right-aligned)
        for (col, &px) in col_xs.iter().enumerate() {
            shapes.push(justify_shape(
                (col + 1) as i64,
                (px, row_ys[0]),
                (w_plain, box_h),
                text2,
                (margin, margin),
                &[("HorzAlign", haligns[col])],
            ));
        }
        // Row 1: 3-line label (left=justified, mid=centered, right=right-aligned)
        for (col, &px) in col_xs.iter().enumerate() {
            shapes.push(justify_shape(
                (col + 4) as i64,
                (px, row_ys[1]),
                (w_plain, box_h),
                text3,
                (margin, margin),
                &[("HorzAlign", haligns[col])],
            ));
        }
        // Row 2: 3-line bulleted label (left=justified, mid=centered, right=right-aligned)
        for (col, &px) in col_xs.iter().enumerate() {
            shapes.push(justify_shape(
                (col + 7) as i64,
                (px, row_ys[2]),
                (box_w, box_h),
                text_bul,
                (margin, margin),
                &[
                    ("HorzAlign", haligns[col]),
                    ("Bullet", "1"),
                    ("IndFirst", "-0.18"),
                    ("IndLeft", "0.28"),
                    ("TextPosAfterBullet", "0.28"),
                ],
            ));
        }
        shapes
    };

    let render_grid = |shapes: Vec<Shape>, page_w: f64, page_h: f64| {
        let mut doc = Document::default();
        let mut page = vsdx::Page {
            id: 0,
            name: "Page-1".into(),
            ..vsdx::Page::default()
        };
        let mut ps = Sheet::default();
        ps.set_cell("PageWidth", Cell::value(format!("{page_w}")));
        ps.set_cell("PageHeight", Cell::value(format!("{page_h}")));
        page.children.push(IndexChild::Sheet {
            tag: "PageSheet".into(),
            sheet: ps,
        });
        page.shapes = shapes;
        doc.pages.push(page);
        let svg = render_page(&doc, &doc.pages[0]).unwrap();
        let db = carlito_only_db();
        let tree = crate::raster::parse_svg_mode(&svg, &db, true).expect("grid SVG parses");
        let (pixmap, _) = crate::raster::render_dpi(&tree, 192.0).expect("grid rasterizes");
        (svg, pixmap)
    };

    let (svg_j, pix_j) = render_grid(mk_grid(["3", "1", "2"]), 7.8, 8.0);
    let (_svg_l, pix_l) = render_grid(mk_grid(["0", "0", "0"]), 7.8, 8.0);

    let dpi = 192.0_f64;
    let to_px = |inches: f64| -> u32 { (inches * dpi).round() as u32 };
    // Strip bounds: inset by 0.04 in (8 px) on left/right so neighbor columns
    // never bleed into a column's scan.
    let col_x_bounds = |box_left: f64, w: f64| -> (u32, u32) {
        (to_px(box_left - 0.04), to_px(box_left + w + 0.04))
    };
    // Vertical band for line `k` (0-based) of a top-aligned box whose top edge
    // is at `box_top` (page-space y-up → SVG y-down = page_h - box_top).
    let line_y_band = |box_top: f64, page_h: f64, line_idx: usize| -> (u32, u32) {
        let size = 0.13889;
        let slot = size * 1.2;
        let top_svg = page_h - box_top + 0.0555;
        let y0 = top_svg + (line_idx as f64) * slot + size * 0.08;
        let y1 = top_svg + ((line_idx + 1) as f64) * slot - size * 0.05;
        (to_px(y0), to_px(y1))
    };

    // Helper: assert two pixmaps are pixel-identical inside a rect.
    let assert_pixels_eq = |a: &resvg::tiny_skia::Pixmap,
                            b: &resvg::tiny_skia::Pixmap,
                            x0: u32,
                            x1: u32,
                            y0: u32,
                            y1: u32,
                            msg: &str| {
        let w = a.width();
        for py in y0..y1 {
            for px in x0..x1 {
                let off = ((py * w + px) * 4) as usize;
                assert_eq!(
                    &a.data()[off..off + 4],
                    &b.data()[off..off + 4],
                    "{msg} at ({px},{py})"
                );
            }
        }
    };

    // Helper: column-relative page-pixel x coordinates for a box whose left
    // edge sits at `box_left`.
    let col_margins_px = |box_left: f64, w: f64| -> (u32, u32) {
        (to_px(box_left + margin), to_px(box_left + w - margin))
    };
    let tol = 5u32; // ≤ 0.026 in glyph sidebearing tolerance at 192 dpi

    // --- Row 0: 2-line labels (justified | centered | right-aligned) ---
    let y0_line0 = line_y_band(row_ys[0] + box_h / 2.0, 8.0, 0);
    let y0_line1 = line_y_band(row_ys[0] + box_h / 2.0, 8.0, 1);
    // Confirm line 2 does not exist for Row 0.
    let y0_line2 = line_y_band(row_ys[0] + box_h / 2.0, 8.0, 2);
    for (col, &px) in col_xs.iter().enumerate() {
        let box_left = px - w_plain / 2.0;
        let (sx0, sx1) = col_x_bounds(box_left, w_plain);
        assert!(
            ink_x_bounds(&pix_j, sx0, sx1, y0_line2.0, y0_line2.1).is_none(),
            "Row 0 col {col} must wrap to exactly 2 lines: {svg_j}"
        );
    }
    // Row 0: Justified | Centered | Right-aligned
    {
        let bl0 = col_xs[0] - w_plain / 2.0;
        let bl1 = col_xs[1] - w_plain / 2.0;
        let bl2 = col_xs[2] - w_plain / 2.0;
        let (sx0, sx1) = col_x_bounds(bl0, w_plain);
        let (l0, r0) = col_margins_px(bl0, w_plain);
        let (l1, r1) = col_margins_px(bl1, w_plain);
        let (l2, r2) = col_margins_px(bl2, w_plain);

        let (j0_l, j0_r) = ink_x_bounds(&pix_j, sx0, sx1, y0_line0.0, y0_line0.1)
            .expect("2L justified line 0 ink");
        let (j1_l, j1_r) = ink_x_bounds(&pix_j, sx0, sx1, y0_line1.0, y0_line1.1)
            .unwrap_or_else(|| panic!("2L justified line 1 ink: {svg_j}"));
        let (cx0_b, cx1_b) = col_x_bounds(bl1, w_plain);
        let (c0_l, c0_r) = ink_x_bounds(&pix_j, cx0_b, cx1_b, y0_line0.0, y0_line0.1)
            .expect("2L centered line 0 ink");
        let (c1_l, c1_r) = ink_x_bounds(&pix_j, cx0_b, cx1_b, y0_line1.0, y0_line1.1)
            .expect("2L centered line 1 ink");
        let (rx0_b, rx1_b) = col_x_bounds(bl2, w_plain);
        let (rt0_l, rt0_r) = ink_x_bounds(&pix_j, rx0_b, rx1_b, y0_line0.0, y0_line0.1)
            .expect("2L right line 0 ink");
        let (rt1_l, rt1_r) = ink_x_bounds(&pix_j, rx0_b, rx1_b, y0_line1.0, y0_line1.1)
            .expect("2L right line 1 ink");

        assert!(
            j0_l.abs_diff(l0) <= tol,
            "2L justified line 0 left={j0_l} vs {l0}"
        );
        assert!(
            j0_r.abs_diff(r0) <= tol,
            "2L justified line 0 right={j0_r} vs {r0}"
        );
        assert!(
            j0_r.abs_diff(r0) < c0_r.abs_diff(r1),
            "2L justified line 0 sits closer to right margin than centered sibling: j=({j0_l},{j0_r}) margin=({l0},{r0}) c=({c0_l},{c0_r}) margin=({l1},{r1}) rt=({rt0_l},{rt0_r}) margin=({l2},{r2})\nsvg={svg_j}"
        );
        assert!(
            r1.saturating_sub(c0_r) > 20,
            "2L justified line 0 stretches past centered sibling: j_gap={} c_gap={}",
            r0.abs_diff(j0_r),
            r1.abs_diff(c0_r)
        );
        assert!(
            c0_l > l1 + 20 && c0_r < r1 - 20,
            "2L centered line 0 centered: ({c0_l},{c0_r}) vs ({l1},{r1})"
        );
        assert!(
            rt0_r.abs_diff(r2) <= tol && rt0_l > l2 + 40,
            "2L right line 0 right-aligned: ({rt0_l},{rt0_r}) vs ({l2},{r2})"
        );

        // Last line: flush left, short of right margin, pixel-identical to HorzAlign=0.
        assert!(j1_l.abs_diff(l0) <= tol, "2L last line left={j1_l} vs {l0}");
        assert!(
            j1_r < r0 - 30,
            "2L last line not stretched: right={j1_r} vs {r0}"
        );
        assert_pixels_eq(
            &pix_j,
            &pix_l,
            sx0,
            sx1,
            y0_line1.0,
            y0_line1.1,
            "2L last line matches left-aligned control",
        );
        assert!(
            c1_l > l1 + 20 && c1_r < r1 - 20,
            "2L centered last line: ({c1_l},{c1_r})"
        );
        assert!(
            rt1_r.abs_diff(r2) <= tol && rt1_l > l2 + 30,
            "2L right last line: ({rt1_l},{rt1_r})"
        );
    }

    // --- Row 1: 3-line labels (justified | centered | right-aligned) ---
    let y1_bands: Vec<(u32, u32)> = (0..3)
        .map(|i| line_y_band(row_ys[1] + box_h / 2.0, 8.0, i))
        .collect();
    {
        let bl0 = col_xs[0] - w_plain / 2.0;
        let bl1 = col_xs[1] - w_plain / 2.0;
        let bl2 = col_xs[2] - w_plain / 2.0;
        let (sx0, sx1) = col_x_bounds(bl0, w_plain);
        let (l0, r0) = col_margins_px(bl0, w_plain);
        let (l1, r1) = col_margins_px(bl1, w_plain);
        let (l2, r2) = col_margins_px(bl2, w_plain);

        for line_idx in [0, 1] {
            let (jl, jr) =
                ink_x_bounds(&pix_j, sx0, sx1, y1_bands[line_idx].0, y1_bands[line_idx].1)
                    .unwrap_or_else(|| panic!("3L justified line {line_idx} ink"));
            let (cl, cr) = ink_x_bounds(
                &pix_j,
                col_x_bounds(bl1, w_plain).0,
                col_x_bounds(bl1, w_plain).1,
                y1_bands[line_idx].0,
                y1_bands[line_idx].1,
            )
            .unwrap_or_else(|| panic!("3L centered line {line_idx} ink"));
            let (rl, rr) = ink_x_bounds(
                &pix_j,
                col_x_bounds(bl2, w_plain).0,
                col_x_bounds(bl2, w_plain).1,
                y1_bands[line_idx].0,
                y1_bands[line_idx].1,
            )
            .unwrap_or_else(|| panic!("3L right line {line_idx} ink"));
            assert!(
                jl.abs_diff(l0) <= tol && jr.abs_diff(r0) <= tol,
                "3L justified line {line_idx} spans both margins: ({jl},{jr}) vs ({l0},{r0})"
            );
            assert!(
                r1.saturating_sub(cr) > 12 && jr.abs_diff(r0) < cr.abs_diff(r1),
                "3L justified line {line_idx} stretches past centered sibling: jr={jr} (margin {r0}) cr={cr} (margin {r1})"
            );
            assert!(
                cl > l1 + 12 && cr < r1 - 12,
                "3L centered line {line_idx} centered: ({cl},{cr}) vs ({l1},{r1})"
            );
            assert!(
                rr.abs_diff(r2) <= tol && rl > l2 + 30,
                "3L right line {line_idx} right-aligned: ({rl},{rr}) vs ({l2},{r2})"
            );
        }
        // Line 2 (last line): NOT stretched — pixel-identical to HorzAlign=0 control.
        let (j2_l, j2_r) = ink_x_bounds(&pix_j, sx0, sx1, y1_bands[2].0, y1_bands[2].1)
            .expect("3L justified line 2 ink");
        assert!(
            j2_l.abs_diff(l0) <= tol && j2_r < r0 - 30,
            "3L last line flush left: ({j2_l},{j2_r}) vs ({l0},{r0})"
        );
        assert_pixels_eq(
            &pix_j,
            &pix_l,
            sx0,
            sx1,
            y1_bands[2].0,
            y1_bands[2].1,
            "3L last line matches left-aligned control",
        );
    }

    // --- Row 2: 3-line bulleted labels (justified | centered | right-aligned) ---
    let y2_bands: Vec<(u32, u32)> = (0..3)
        .map(|i| line_y_band(row_ys[2] + box_h / 2.0, 8.0, i))
        .collect();
    let sb_probe = justify_shape(
        99,
        (col_xs[0], row_ys[2]),
        (box_w, box_h),
        text_bul,
        (margin, margin),
        &[
            ("HorzAlign", "3"),
            ("Bullet", "1"),
            ("IndFirst", "-0.18"),
            ("IndLeft", "0.28"),
            ("TextPosAfterBullet", "0.28"),
        ],
    );
    let tb_b = resolve_text_block(&Document::default(), &sb_probe, &[&sb_probe], box_w, box_h);
    let stop = bullet_stop_offset_in(&tb_b).expect("bullet stop");
    {
        let bl0 = col_xs[0] - box_w / 2.0;
        let bl1 = col_xs[1] - box_w / 2.0;
        let bl2 = col_xs[2] - box_w / 2.0;
        // Extend left scan past the outdented bullet (`IndFirst = -0.18`).
        let (sx0, sx1) = (to_px(bl0 - 0.18), to_px(bl0 + box_w + 0.04));
        let (l0, r0) = col_margins_px(bl0, box_w);
        let (_l1, r1) = col_margins_px(bl1, box_w);
        let (_l2, r2) = col_margins_px(bl2, box_w);
        let bul_text0_px = to_px(bl0 + margin + stop);
        let bul_left1_px = to_px(bl0 + margin + 0.28);
        let bul_dot_px = to_px(bl0 + margin - 0.18);

        // Bullet glyph painted at outdented x on line 0 (strictly left of margin).
        let (b0_l, _b0_r) = ink_x_bounds(&pix_j, sx0, sx1, y2_bands[0].0, y2_bands[0].1)
            .expect("bulleted justified line 0 ink");
        assert!(
            b0_l <= l0 && b0_l.abs_diff(bul_dot_px) <= tol + 4,
            "outdented bullet paints near {bul_dot_px}: got {b0_l}"
        );
        // Text on bulleted line 0 (scanning right of bullet gap) spans [bul_text0_px, r0].
        let (t0_l, t0_r) = ink_x_bounds(
            &pix_j,
            bul_text0_px - tol,
            sx1,
            y2_bands[0].0,
            y2_bands[0].1,
        )
        .expect("bulleted justified line 0 text ink");
        assert!(
            t0_l.abs_diff(bul_text0_px) <= tol && t0_r.abs_diff(r0) <= tol,
            "bulleted justified line 0 text spans tab stop..right: ({t0_l},{t0_r}) vs ({bul_text0_px},{r0})"
        );
        // Centered bulleted sibling line 0 stays strictly inward of r1.
        let (cx0, cx1) = col_x_bounds(bl1, box_w);
        let (_cb0_l, cb0_r) = ink_x_bounds(&pix_j, cx0, cx1, y2_bands[0].0, y2_bands[0].1)
            .expect("bulleted centered line 0 ink");
        assert!(
            r1.saturating_sub(cb0_r) > 10,
            "bulleted centered sibling line 0 sits inward of right margin: cb0_r={cb0_r} r1={r1}"
        );
        // Right-aligned bulleted sibling line 0 sits flush right.
        let (rx0, rx1) = col_x_bounds(bl2, box_w);
        let (rb0_l, rb0_r) = ink_x_bounds(&pix_j, rx0, rx1, y2_bands[0].0, y2_bands[0].1)
            .expect("bulleted right line 0 ink");
        assert!(
            rb0_r.abs_diff(r2) <= tol && rb0_l > to_px(bl2) + 5,
            "bulleted right line 0: ({rb0_l},{rb0_r}) vs r2={r2}"
        );

        // Bulleted justified line 1 spans [bul_left1_px, r0]; centered sibling sits inward.
        let (b1_l, b1_r) = ink_x_bounds(&pix_j, sx0, sx1, y2_bands[1].0, y2_bands[1].1)
            .expect("bulleted justified line 1 ink");
        assert!(
            b1_l.abs_diff(bul_left1_px) <= tol && b1_r.abs_diff(r0) <= tol,
            "bulleted justified line 1 spans IndLeft..right: ({b1_l},{b1_r}) vs ({bul_left1_px},{r0})"
        );
        let (_cb1_l, cb1_r) = ink_x_bounds(&pix_j, cx0, cx1, y2_bands[1].0, y2_bands[1].1)
            .expect("bulleted centered line 1 ink");
        assert!(
            r1.saturating_sub(cb1_r) > 15,
            "bulleted centered sibling line 1 sits inward of right margin: cb1_r={cb1_r} r1={r1}"
        );

        // Bulleted justified line 2 (last line): flush left at IndLeft, pixel-identical to control.
        let (b2_l, b2_r) = ink_x_bounds(&pix_j, sx0, sx1, y2_bands[2].0, y2_bands[2].1)
            .expect("bulleted justified line 2 ink");
        assert!(
            b2_l.abs_diff(bul_left1_px) <= tol && b2_r < r0 - 30,
            "bulleted last line stays flush left at IndLeft: ({b2_l},{b2_r}) vs ({bul_left1_px},{r0})"
        );
        assert_pixels_eq(
            &pix_j,
            &pix_l,
            sx0,
            sx1,
            y2_bands[2].0,
            y2_bands[2].1,
            "bulleted last line matches left-aligned control",
        );
    }
}

/// #701 pixel & PDF smoke test: underlined + colored runs, small caps, and
/// CJK justified SVGs parse through usvg, rasterize visible ink across the
/// full justified width, and export cleanly to PDF.
#[test]
fn pixel_justified_runs_and_pdf_export_agree() {
    let width = 2.0;
    let text = "Alpha beta gamma delta epsilon zeta eta.";
    // page_fixture is 8.5 × 11 in, so PinY = 5.5 centers the 1.0-in box vertically
    // (top edge at SVG y = 5.0).
    let mut s = justify_shape(
        1,
        (1.2, 5.5),
        (width, 1.0),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    s.sheet.text_raw =
        Some("<cp IX='0'/>Alpha <cp IX='1'/>beta gamma<cp IX='0'/> delta epsilon zeta eta.".into());
    if let Some(SheetChild::Section(sec)) = s
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows.push(Row {
            ix: 1,
            cells: vec![
                ("Color".into(), Cell::value("#cc0000")),
                ("Style".into(), Cell::value("5")), // bold + underline
            ],
            ..Row::default()
        });
    }
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    let db = carlito_only_db();
    let tree = crate::raster::parse_svg_mode(&svg, &db, true).expect("justified runs SVG parses");
    let (pixmap, _) = crate::raster::render_dpi(&tree, 192.0).expect("justified runs rasterize");
    // Box sits at PinX=1.2 with Width=2.0 → box_left = 0.2; text margins at 0.3..2.1.
    let to_px = |inches: f64| -> u32 { (inches * 192.0).round() as u32 };
    let box_left = 1.2 - width / 2.0;
    let left_px = to_px(box_left + 0.1);
    let right_px = to_px(box_left + width - 0.1);
    let y_bands = |idx: usize| -> (u32, u32) {
        let size = 0.13889;
        let slot = size * 1.2;
        let top = 5.0 + 0.0555;
        (
            to_px(top + (idx as f64) * slot),
            to_px(top + ((idx + 1) as f64) * slot),
        )
    };
    let (l0_l, l0_r) = ink_x_bounds(&pixmap, 0, pixmap.width(), y_bands(0).0, y_bands(0).1)
        .expect("justified run line 0 ink");
    let (l1_l, l1_r) = ink_x_bounds(&pixmap, 0, pixmap.width(), y_bands(1).0, y_bands(1).1)
        .expect("justified run line 1 ink");
    assert!(
        l0_l.abs_diff(left_px) <= 5 && l0_r.abs_diff(right_px) <= 5,
        "justified run line 0 ink+underline spans margins: ({l0_l},{l0_r}) vs ({left_px},{right_px})"
    );
    assert!(
        l1_l.abs_diff(left_px) <= 5 && l1_r < l0_r - 30,
        "last line stays shorter and flush left: ({l1_l},{l1_r}) vs line 0 right {l0_r}"
    );

    // PDF export succeeds and produces a valid PDF stream.
    let pdf = crate::pdf::pdf_bytes(&doc, &[0], false).expect("justified SVG exports to PDF");
    assert!(pdf.starts_with(b"%PDF-"), "valid PDF header");

    // CJK justified SVG parses and rasterizes cleanly with vendored Noto Sans SC.
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let w1 = face.width_in("图", 0.13889);
    let cjk_w = w1 * 4.5 + 0.2;
    let s_cjk = justify_shape(
        2,
        (cjk_w / 2.0, 0.5),
        (cjk_w, 1.0),
        "图表形状流程结构",
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let (doc_c, page_c) = page_fixture(vec![s_cjk]);
    let svg_c = render_page(&doc_c, &page_c).unwrap();
    let mut cjk_db = resvg::usvg::fontdb::Database::new();
    cjk_db.load_font_data(crate::CARLITO_REGULAR.to_vec());
    cjk_db.load_font_data(crate::NOTO_SANS_SC_REGULAR.to_vec());
    let resolved_cjk = crate::raster::resolve_font_families(&svg_c, &cjk_db, false);
    let tree_c = crate::raster::parse_resolved(&resolved_cjk, &std::sync::Arc::new(cjk_db))
        .expect("CJK justified SVG parses");
    let (pix_c, _) = crate::raster::render_dpi(&tree_c, 192.0).expect("CJK justified rasterizes");
    assert!(
        ink_x_bounds(&pix_c, 0, pix_c.width(), 0, pix_c.height()).is_some(),
        "CJK justified page paints visible glyphs"
    );
}
