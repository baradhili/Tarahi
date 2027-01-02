//! Tests for justified paragraph layout and emission (`Para.HorzAlign = 3`, #701).
use super::*;
use crate::svg::justify::{justify_pieces, line_justifiable};

mod bidi;
mod bidi_edge;
mod edge;
mod pixels;

/// Helper: build a borderless top-aligned text shape with Carlito 10 pt
/// (`0.13889 in`), explicit margins, and Paragraph section cells.
fn justify_shape(
    id: i64,
    pin: (f64, f64),
    size: (f64, f64),
    text: &str,
    margins: (f64, f64),
    para_cells: &[(&str, &str)],
) -> Shape {
    let mut s = Shape {
        id,
        ..Shape::default()
    };
    for (n, v) in [
        ("PinX", pin.0),
        ("PinY", pin.1),
        ("Width", size.0),
        ("Height", size.1),
        ("LocPinX", size.0 / 2.0),
        ("LocPinY", size.1 / 2.0),
        ("TxtPinX", size.0 / 2.0),
        ("TxtPinY", size.1 / 2.0),
        ("TxtWidth", size.0),
        ("TxtHeight", size.1),
        ("TxtLocPinX", size.0 / 2.0),
        ("TxtLocPinY", size.1 / 2.0),
        ("LeftMargin", margins.0),
        ("RightMargin", margins.1),
        ("TopMargin", 0.0555),
        ("BottomMargin", 0.0555),
        ("VerticalAlign", 0.0), // top
    ] {
        s.sheet.set_cell(n, Cell::value(format!("{v}")));
    }
    s.sheet.children.push(SheetChild::Section(Section {
        name: "Character".into(),
        rows: vec![Row {
            ix: 0,
            cells: vec![
                ("Font".into(), Cell::value("Carlito")),
                ("Size".into(), Cell::value("0.13889")),
                ("Color".into(), Cell::value("#000000")),
            ],
            ..Row::default()
        }],
        ..Section::default()
    }));
    s.sheet.children.push(SheetChild::Section(Section {
        name: "Paragraph".into(),
        rows: vec![Row {
            ix: 0,
            cells: para_cells
                .iter()
                .map(|(n, v)| (n.to_string(), Cell::value(*v)))
                .collect(),
            ..Row::default()
        }],
        ..Section::default()
    }));
    s.sheet.text = Some(text.into());
    s
}

/// Extract `(x, y, text_content)` for every `<tspan>` in an emitted SVG.
fn tspans_of(svg: &str) -> Vec<(f64, f64, String)> {
    svg.split("<tspan ")
        .skip(1)
        .filter_map(|chunk| {
            let body = chunk.split("</tspan>").next()?;
            let get = |k: &str| -> Option<f64> {
                body.split(&format!(" {k}=\""))
                    .nth(1)
                    .or_else(|| body.strip_prefix(&format!("{k}=\"")))?
                    .split('"')
                    .next()?
                    .parse::<f64>()
                    .ok()
            };
            let text = body.split_once('>')?.1.to_string();
            Some((get("x")?, get("y")?, text))
        })
        .collect()
}

/// Group emitted `<tspan>` entries by distinct baseline `y` (within 1e-3 in),
/// sorted top-to-bottom (SVG y increases downward).
fn lines_by_y(svg: &str) -> Vec<Vec<(f64, String)>> {
    let mut groups: Vec<(f64, Vec<(f64, String)>)> = Vec::new();
    for (x, y, text) in tspans_of(svg) {
        if let Some((_, items)) = groups.iter_mut().find(|(gy, _)| (*gy - y).abs() < 1e-3) {
            items.push((x, text));
        } else {
            groups.push((y, vec![(x, text)]));
        }
    }
    groups.sort_by(|a, b| a.0.total_cmp(&b.0));
    groups.into_iter().map(|(_, items)| items).collect()
}

/// Verify an SVG fragment wrapped in a minimal `<svg>` root parses cleanly
/// through `usvg` (catching malformed attributes or XML errors).
fn assert_valid_svg(svg: &str) {
    let full = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 0 10 10">{svg}</svg>"#
    );
    let mut db = resvg::usvg::fontdb::Database::new();
    db.load_font_data(crate::CARLITO_REGULAR.to_vec());
    db.load_font_data(crate::VAZIRMATN_REGULAR.to_vec());
    crate::raster::parse_resolved(&full, &std::sync::Arc::new(db))
        .unwrap_or_else(|e| panic!("emitted SVG must parse cleanly: {e}\n{full}"));
}

/// Strip leading/trailing RLI/PDI/RLM isolates for readable word matching in
/// mixed-direction assertions.
fn strip_bidi_controls(s: &str) -> &str {
    s.trim_matches([
        '\u{2067}', '\u{2069}', '\u{200F}', '\u{200E}', '\u{202A}', '\u{202B}', '\u{202C}',
    ])
}

/// #701: `justify_pieces` splits Latin inter-word spaces, CJK break classes
/// (honoring kinsoku closers, Japanese small kana/prolonged marks, combining
/// marks, and NBSP/WJ glue), keeps Latin words and Hangul intact, attaches
/// leading spaces to piece 0, and ignores trailing spaces.
#[test]
fn justify_pieces_splits_words_cjk_and_respects_kinsoku_and_glue() {
    fn slices(s: &str) -> Vec<(&str, &str)> {
        justify_pieces(s)
            .into_iter()
            .map(|p| (&s[p.start..p.end], &s[p.end..p.gap_end]))
            .collect()
    }

    // Plain Latin: inter-word spaces become gaps.
    assert_eq!(
        slices("the quick brown fox"),
        vec![("the", " "), ("quick", " "), ("brown", " "), ("fox", ""),]
    );
    assert!(line_justifiable("the quick brown fox"));

    // Single-word, trailing-space, leading-space-only, and empty lines never stretch.
    for non_just in [
        "",
        "   ",
        "singleword",
        "singleword ",
        "singleword   ",
        "  singleword",
        "foo-bar",
        "2026-11-25",
        "foo\u{00A0}bar",
        "图\u{00A0}表",
        "图，",
        "A\u{0301}中",
    ] {
        assert!(
            !line_justifiable(non_just),
            "must not justify single-unit line {non_just:?}: {:?}",
            slices(non_just)
        );
    }

    // Leading spaces attach to piece 0; interior space runs collapse to one gap;
    // trailing spaces are dropped.
    assert_eq!(
        slices("  alpha   beta  gamma  "),
        vec![("  alpha", "   "), ("beta", "  "), ("gamma", "")]
    );

    // Hyphenated words stay intact when another space gap exists.
    assert_eq!(
        slices("alpha foo-bar"),
        vec![("alpha", " "), ("foo-bar", "")]
    );

    // NBSP glue stays intact; ASCII space stretches.
    assert_eq!(
        slices("foo\u{00A0}bar baz"),
        vec![("foo\u{00A0}bar", " "), ("baz", "")]
    );

    // Pure CJK without spaces distributes between ideographs.
    assert_eq!(
        slices("图表形状"),
        vec![("图", ""), ("表", ""), ("形", ""), ("状", "")]
    );

    // CJK kinsoku: closing punct stays glued to its predecessor and grants a
    // break after itself; opening punct stays glued to its successor.
    assert_eq!(
        slices("画图，上色。"),
        vec![("画", ""), ("图，", ""), ("上", ""), ("色。", "")]
    );
    assert_eq!(slices("（中）表"), vec![("（中）", ""), ("表", "")]);

    // Japanese kinsoku & decomposed combining marks: ー stays glued to ロ,
    // middle dot stays glued to ン, combining dakuten stays glued to カ.
    assert_eq!(slices("ハロー"), vec![("ハ", ""), ("ロー", "")]);
    assert_eq!(
        slices("サン・ハイツ"),
        vec![("サ", ""), ("ン・", ""), ("ハ", ""), ("イ", ""), ("ツ", ""),]
    );
    assert_eq!(slices("カ\u{3099}ク"), vec![("カ\u{3099}", ""), ("ク", "")]);

    // Ideographic space U+3000 separates CJK words.
    assert_eq!(slices("图\u{3000}表"), vec![("图", "\u{3000}"), ("表", "")]);

    // Mixed CJK + Latin: Latin word stays whole; spaces and CJK breaks both stretch.
    assert_eq!(
        slices("使用 Visio 绘制图表"),
        vec![
            ("使", ""),
            ("用", " "),
            ("Visio", " "),
            ("绘", ""),
            ("制", ""),
            ("图", ""),
            ("表", ""),
        ]
    );

    // Korean Hangul uses spaces only (never splits intra-word).
    assert_eq!(
        slices("한글 문서 테스트"),
        vec![("한글", " "), ("문서", " "), ("테스트", "")]
    );
}

/// #701: a two-line justified paragraph stretches line 0 to span
/// `TxtWidth - LeftMargin - RightMargin` with equal inter-word gaps and leaves
/// the last line flush left (single tspan).
#[test]
fn justified_two_line_paragraph_stretches_first_and_leaves_last_flush_left() {
    let doc = Document::default();
    // Asymmetric margins verify both LeftMargin and RightMargin are respected.
    let margins = (0.15, 0.25);
    let width = 2.4;
    let text = "Alpha beta gamma delta epsilon zeta eta.";
    let s_just = justify_shape(
        1,
        (1.2, 1.0),
        (width, 1.0),
        text,
        margins,
        &[("HorzAlign", "3")],
    );
    let s_left = justify_shape(
        1,
        (1.2, 1.0),
        (width, 1.0),
        text,
        margins,
        &[("HorzAlign", "0")],
    );

    let emit_one = |s: &Shape| {
        let chain = [s];
        let mut out = String::new();
        emit_text(
            &doc, None, s, &chain, width, 1.0, 1.0, 1.0, false, None, None, &mut out,
        );
        out
    };
    let svg_just = emit_one(&s_just);
    let svg_left = emit_one(&s_left);
    assert_valid_svg(&svg_just);

    // left_x = tx - loc_pin_x + LeftMargin = 1.2 - 1.2 + 0.15 = 0.15
    // right_x = left_x + (TxtWidth - LeftMargin - RightMargin) = 0.15 + 2.0 = 2.15
    let left_x = margins.0;
    let right_x = left_x + (width - margins.0 - margins.1);

    let jlines = lines_by_y(&svg_just);
    let llines = lines_by_y(&svg_left);
    assert_eq!(jlines.len(), 2, "expected 2 wrapped lines: {svg_just}");
    assert_eq!(llines.len(), 2, "control has 2 wrapped lines: {svg_left}");

    // Line 0: multiple positioned words spanning [left_x, right_x] evenly.
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;
    let line0 = &jlines[0];
    assert!(
        line0.len() >= 3,
        "line 0 must split into per-word tspans: {line0:?}"
    );
    assert!(
        (line0[0].0 - left_x).abs() < 1e-3,
        "line 0 starts at left margin {left_x}: got {}",
        line0[0].0
    );
    let gaps: Vec<f64> = line0
        .windows(2)
        .map(|pair| {
            let prev_text = pair[0].1.trim_end_matches(' ');
            let prev_w = face.width_in(prev_text, size);
            pair[1].0 - (pair[0].0 + prev_w)
        })
        .collect();
    let first_gap = gaps[0];
    assert!(
        first_gap > face.width_in(" ", size) + 0.02,
        "inter-word gap must stretch beyond natural space: {gaps:?}"
    );
    for &g in &gaps {
        assert!(
            (g - first_gap).abs() < 2e-3,
            "all inter-word gaps on line 0 must be equal: {gaps:?}"
        );
    }
    let last_text = &line0.last().unwrap().1;
    let last_end = line0.last().unwrap().0 + face.width_in(last_text, size);
    assert!(
        (last_end - right_x).abs() < 2e-3,
        "line 0 right edge must reach right margin {right_x}: got {last_end} ({svg_just})"
    );

    // Line 1 (last line of paragraph): NOT stretched — identical single tspan
    // at left_x matching HorzAlign = 0.
    assert_eq!(
        jlines[1].len(),
        1,
        "last line must stay a single unstretched tspan: {:?}",
        jlines[1]
    );
    assert!(
        (jlines[1][0].0 - left_x).abs() < 1e-3,
        "last line stays flush left: {:?}",
        jlines[1]
    );
    assert_eq!(
        jlines[1], llines[1],
        "last line matches left-aligned control"
    );
}

/// #701: three-line wrapped paragraphs justify lines 0 and 1 and leave line 2
/// flush left; multi-paragraph text justifies wrapped lines of EACH paragraph
/// while leaving each paragraph's final line flush left; single-word overflow
/// lines (hard-split) are never stretched.
#[test]
fn justified_three_line_multi_paragraph_and_single_word_rules() {
    let doc = Document::default();
    let margins = (0.1, 0.1);
    let left_x = margins.0;

    // 3-line wrapped paragraph.
    let w3 = 1.65;
    let right_x3 = w3 - margins.1;
    let text3 = "One two three four five six seven eight nine ten eleven twelve.";
    let s3 = justify_shape(
        1,
        (w3 / 2.0, 1.0),
        (w3, 1.5),
        text3,
        margins,
        &[("HorzAlign", "3")],
    );
    let chain = [&s3];
    let mut out3 = String::new();
    emit_text(
        &doc, None, &s3, &chain, w3, 1.5, 1.0, 1.0, false, None, None, &mut out3,
    );
    assert_valid_svg(&out3);
    let lines3 = lines_by_y(&out3);
    assert_eq!(lines3.len(), 3, "expected 3 wrapped lines: {out3}");
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;
    for idx in [0, 1] {
        assert!(
            lines3[idx].len() >= 2,
            "line {idx} must stretch: {:?}",
            lines3[idx]
        );
        assert!((lines3[idx][0].0 - left_x).abs() < 1e-3);
        let last = lines3[idx].last().unwrap();
        let end = last.0 + face.width_in(&last.1, size);
        assert!(
            (end - right_x3).abs() < 2e-3,
            "line {idx} must reach right_x {right_x3}: got {end}"
        );
    }
    assert_eq!(
        lines3[2].len(),
        1,
        "line 2 (last) must not stretch: {:?}",
        lines3[2]
    );
    assert!((lines3[2][0].0 - left_x).abs() < 1e-3);

    // Multi-paragraph: para 0 wraps into 2 lines, para 1 wraps into 2 lines.
    let multi = "Alpha beta gamma delta epsilon\nEpsilon zeta eta theta iota";
    let sm = justify_shape(
        2,
        (w3 / 2.0, 1.0),
        (w3, 2.0),
        multi,
        margins,
        &[("HorzAlign", "3")],
    );
    let chain = [&sm];
    let mut outm = String::new();
    emit_text(
        &doc, None, &sm, &chain, w3, 2.0, 1.0, 1.0, false, None, None, &mut outm,
    );
    assert_valid_svg(&outm);
    let linesm = lines_by_y(&outm);
    assert_eq!(linesm.len(), 4, "expected 2+2 wrapped lines: {outm}");
    assert!(
        linesm[0].len() >= 2,
        "para 0 line 0 justified: {:?}",
        linesm[0]
    );
    assert_eq!(
        linesm[1].len(),
        1,
        "para 0 last line flush left: {:?}",
        linesm[1]
    );
    assert!(
        linesm[2].len() >= 2,
        "para 1 line 0 justified: {:?}",
        linesm[2]
    );
    assert_eq!(
        linesm[3].len(),
        1,
        "para 1 last line flush left: {:?}",
        linesm[3]
    );

    // Single overlong word hard-split across lines: 0 inter-word gaps → NOT stretched.
    let w1 = 1.2;
    let s1 = justify_shape(
        3,
        (w1 / 2.0, 1.0),
        (w1, 1.5),
        "supercalifragilisticexpialidocious",
        margins,
        &[("HorzAlign", "3")],
    );
    let chain = [&s1];
    let mut out1 = String::new();
    emit_text(
        &doc, None, &s1, &chain, w1, 1.5, 1.0, 1.0, false, None, None, &mut out1,
    );
    let lines1 = lines_by_y(&out1);
    assert!(lines1.len() >= 2, "overlong word hard-split: {out1}");
    for (idx, line) in lines1.iter().enumerate() {
        assert_eq!(
            line.len(),
            1,
            "hard-split single-word line {idx} must stay one unstretched tspan: {line:?}"
        );
        assert!((line[0].0 - left_x).abs() < 1e-3);
    }
}

/// #701: bulleted and indented justified paragraphs preserve the bullet
/// placement and tab-stop / indent offsets while stretching wrapped lines to
/// the right margin.
#[test]
fn justified_bulleted_and_indented_paragraph_keeps_bullet_and_stops() {
    let doc = Document::default();
    let width = 1.75;
    let margins = (0.1, 0.1);
    let left_x = margins.0;
    let right_x = width - margins.1;
    let text = "One two three four five six seven eight nine ten eleven twelve.";

    // Bulleted hanging-indent 3-line paragraph.
    let sb = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.5),
        text,
        margins,
        &[
            ("HorzAlign", "3"),
            ("Bullet", "1"),
            ("IndFirst", "-0.18"),
            ("IndLeft", "0.22"),
        ],
    );
    let chain = [&sb];
    let mut outb = String::new();
    emit_text(
        &doc, None, &sb, &chain, width, 1.5, 1.0, 1.0, false, None, None, &mut outb,
    );
    assert_valid_svg(&outb);

    // Bullet path stays outdented at left_x + IndFirst = -0.08.
    assert!(
        outb.contains(r#"<path transform="translate(-0.0800,"#),
        "bullet stays at left_x + IndFirst: {outb}"
    );

    let tb = resolve_text_block(&doc, &sb, &chain, width, 1.5);
    let stop = bullet_stop_offset_in(&tb).expect("bullet stop");
    let line0_x = left_x + stop;
    let line1_x = left_x + 0.22;

    let lines = lines_by_y(&outb);
    assert_eq!(lines.len(), 3, "expected 3 bulleted lines: {outb}");
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;

    // Line 0 starts at bullet tab stop and stretches flush to right_x.
    assert!(
        (lines[0][0].0 - line0_x).abs() < 1e-3,
        "bulleted line 0 starts at tab stop {line0_x}: got {}",
        lines[0][0].0
    );
    let last0 = lines[0].last().unwrap();
    let end0 = last0.0 + face.width_in(&last0.1, size);
    assert!(
        (end0 - right_x).abs() < 2e-3,
        "bulleted line 0 stretches to right_x {right_x}: got {end0}"
    );

    // Line 1 starts at IndLeft and stretches flush to right_x.
    assert!(
        (lines[1][0].0 - line1_x).abs() < 1e-3,
        "bulleted line 1 starts at IndLeft {line1_x}: got {}",
        lines[1][0].0
    );
    let last1 = lines[1].last().unwrap();
    let end1 = last1.0 + face.width_in(&last1.1, size);
    assert!(
        (end1 - right_x).abs() < 2e-3,
        "bulleted line 1 stretches to right_x {right_x}: got {end1}"
    );

    // Line 2 (last line) stays flush left at IndLeft.
    assert_eq!(
        lines[2].len(),
        1,
        "bulleted last line not stretched: {:?}",
        lines[2]
    );
    assert!((lines[2][0].0 - line1_x).abs() < 1e-3);

    // Unbulleted indented paragraph: IndFirst + IndLeft on line 0, IndLeft on lines 1..2.
    let wi = 1.9;
    let right_xi = wi - margins.1;
    let si = justify_shape(
        2,
        (wi / 2.0, 1.0),
        (wi, 1.5),
        text,
        margins,
        &[
            ("HorzAlign", "3"),
            ("IndFirst", "0.20"),
            ("IndLeft", "0.15"),
        ],
    );
    let chain = [&si];
    let mut outi = String::new();
    emit_text(
        &doc, None, &si, &chain, wi, 1.5, 1.0, 1.0, false, None, None, &mut outi,
    );
    let ilines = lines_by_y(&outi);
    assert_eq!(ilines.len(), 3, "expected 3 indented lines: {outi}");
    assert!((ilines[0][0].0 - (left_x + 0.35)).abs() < 1e-3);
    assert!((ilines[1][0].0 - (left_x + 0.15)).abs() < 1e-3);
    let last_i1 = ilines[1].last().unwrap();
    let end_i1 = last_i1.0 + face.width_in(&last_i1.1, size);
    assert!((end_i1 - right_xi).abs() < 2e-3);
    assert_eq!(ilines[2].len(), 1);
    assert!((ilines[2][0].0 - (left_x + 0.15)).abs() < 1e-3);
}

/// #701: character runs (`<cp>`), whole-shape underline/strikethrough, small
/// caps, TextBkgnd, and `textfunc::painted_extent` all agree on justified lines.
#[test]
fn justified_runs_underline_small_caps_text_bkgnd_and_ink_bounds() {
    let width = 2.2;
    let left_x = 0.1;
    let right_x = width - 0.1;
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;
    let text = "Alpha beta gamma delta epsilon zeta eta.";

    // 1. Mixed <cp> runs (bold red word + size change) on a justified paragraph.
    let mut s_cp = justify_shape(
        1,
        (1.1, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    s_cp.sheet.text_raw = Some(
        "<cp IX='0'/>Alpha <cp IX='1'/>beta<cp IX='0'/> <cp IX='2'/>gamma<cp IX='0'/> delta epsilon zeta eta."
            .into(),
    );
    if let Some(SheetChild::Section(sec)) = s_cp
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows.push(Row {
            ix: 1,
            cells: vec![
                ("Color".into(), Cell::value("#ff0000")),
                ("Style".into(), Cell::value("1")), // bold
            ],
            ..Row::default()
        });
        sec.rows.push(Row {
            ix: 2,
            cells: vec![
                ("Color".into(), Cell::value("#0000ff")),
                ("Size".into(), Cell::value("0.11112")), // 8 pt
            ],
            ..Row::default()
        });
    }
    let (doc, page) = page_fixture(vec![s_cp]);
    let svg_cp = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg_cp);
    assert!(
        svg_cp.contains(r##"fill="#ff0000" font-weight="bold">beta"##),
        "{svg_cp}"
    );
    assert!(
        svg_cp.contains(r##"fill="#0000ff" font-size="0.1111">gamma"##),
        "{svg_cp}"
    );
    let cp_lines = lines_by_y(&svg_cp);
    assert!(cp_lines.len() >= 2, "cp runs wrap into >=2 lines: {svg_cp}");
    let last0 = cp_lines[0].last().unwrap();
    let bold_face = crate::textmetrics::resolve(Some("Carlito"), true, false);
    let last_w = if last0.1 == "beta" {
        bold_face.width_in(&last0.1, size)
    } else if last0.1 == "gamma" {
        face.width_in(&last0.1, 0.11112)
    } else {
        face.width_in(&last0.1, size)
    };
    assert!(
        (last0.0 + last_w - right_x).abs() < 2e-3,
        "mixed-run line 0 reaches right_x {right_x}: last={last0:?} last_w={last_w} end={} svg={svg_cp}",
        last0.0 + last_w,
    );

    // 2. Whole-shape underline + strikethrough (#699): bridges continuously
    // from left_x to right_x on justified line 0, and stays natural width on
    // the last line.
    let mut s_u = justify_shape(
        2,
        (1.1, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    if let Some(SheetChild::Section(sec)) = s_u
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows[0].cells.push(("Style".into(), Cell::value("4")));
        sec.rows[0]
            .cells
            .push(("Strikethru".into(), Cell::value("1")));
    }
    let (doc, page) = page_fixture(vec![s_u]);
    let svg_u = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg_u);
    let line_ys: Vec<f64> = svg_u
        .match_indices(r#"<line x1=""#)
        .filter_map(|(at, _)| {
            svg_u[at..]
                .split(r#"y1=""#)
                .nth(1)?
                .split('"')
                .next()?
                .parse::<f64>()
                .ok()
        })
        .collect();
    let unique_ys: Vec<f64> = {
        let mut v = Vec::new();
        for y in line_ys {
            if !v.iter().any(|&p: &f64| (p - y).abs() < 1e-3) {
                v.push(y);
            }
        }
        v
    };
    assert!(unique_ys.len() >= 2, "underline + strike lines: {svg_u}");
    // Exactly one bridged underline + one bridged strike per line (4 distinct
    // y coordinates across 2 lines → 4 `<line>` elements total, never one
    // fragmented dash per word).
    let total_lines = svg_u.matches("<line ").count();
    assert_eq!(
        total_lines, 4,
        "expected 4 deco lines (underline + strike on each of 2 lines): {svg_u}"
    );
    assert_eq!(unique_ys.len(), 4, "4 distinct rule baselines: {svg_u}");
    // First line's underline runs flush from left_x to right_x.
    assert!(
        svg_u.contains(&format!(r#"<line x1="{left_x:.4}""#)),
        "bridged underline starts at left_x: {svg_u}"
    );
    assert!(
        svg_u.contains(&format!(r#"x2="{right_x:.4}""#)),
        "bridged underline reaches right_x: {svg_u}"
    );

    // 3. Underlined <cp> phrase separated by an un-underlined space does NOT bridge.
    let mut s_gap = justify_shape(
        3,
        (1.1, 1.0),
        (width, 1.2),
        "Alpha beta gamma delta epsilon zeta.",
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    s_gap.sheet.text_raw = Some(
        "<cp IX='1'/>Alpha<cp IX='0'/> <cp IX='1'/>beta gamma<cp IX='0'/> delta epsilon zeta."
            .into(),
    );
    if let Some(SheetChild::Section(sec)) = s_gap
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows.push(Row {
            ix: 1,
            cells: vec![("Style".into(), Cell::value("4"))],
            ..Row::default()
        });
    }
    let (doc, page) = page_fixture(vec![s_gap]);
    let svg_gap = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg_gap);
    let y0 = tspans_of(&svg_gap)[0].1;
    let y0_lines: Vec<(f64, f64)> = svg_gap
        .match_indices(r#"<line x1=""#)
        .filter_map(|(at, _)| {
            let s = &svg_gap[at..];
            let x1: f64 = s.split(r#"x1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let y1: f64 = s.split(r#"y1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let x2: f64 = s.split(r#"x2=""#).nth(1)?.split('"').next()?.parse().ok()?;
            ((y1 - y0).abs() < 0.05).then_some((x1, x2))
        })
        .collect();
    assert_eq!(
        y0_lines.len(),
        2,
        "Alpha and 'beta gamma' must get separate underlines across the plain space: {svg_gap}"
    );
    assert!(
        y0_lines[1].1 - y0_lines[1].0 > face.width_in("beta gamma", size) + 0.02,
        "'beta gamma' internal space bridges continuously: {y0_lines:?}"
    );

    // 4. Small caps (Style=8) on justified paragraph preserves full/reduced chunks
    // and spans left_x..right_x.
    let mut s_sc = justify_shape(
        4,
        (1.1, 1.0),
        (width, 1.2),
        "Mixed case words wrap nicely across lines here.",
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    if let Some(SheetChild::Section(sec)) = s_sc
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows[0].cells.push(("Style".into(), Cell::value("8")));
    }
    let (doc, page) = page_fixture(vec![s_sc]);
    let svg_sc = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg_sc);
    assert!(
        svg_sc.contains(r#"font-size="0.1111""#),
        "small caps reduced size: {svg_sc}"
    );
    let sc_lines = lines_by_y(&svg_sc);
    assert!(sc_lines.len() >= 2);
    let sc_last0 = sc_lines[0].last().unwrap();
    let sc_face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    // Reduced small-caps chunks carry font-size="0.1111" (0.8×); originally
    // uppercase letters inherit the block's full size.
    let sc_last_size = if sc_last0.1.chars().all(|c| !c.is_lowercase())
        && svg_sc.contains(&format!(r#"font-size="0.1111">{}"#, sc_last0.1))
    {
        size * 0.8
    } else {
        size
    };
    let sc_end = sc_last0.0 + sc_face.width_in(&sc_last0.1, sc_last_size);
    assert!(
        (sc_end - right_x).abs() < 2e-3,
        "small-caps line 0 reaches right_x {right_x}: got {sc_end} ({svg_sc})"
    );

    // 5. TextBkgnd covers full justified width (TxtWidth - LeftMargin - RightMargin)
    // and painted_extent right edge reaches right_x + RightMargin.
    let mut s_bg = justify_shape(
        5,
        (1.1, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    s_bg.sheet.set_cell("TextBkgnd", Cell::value("1"));
    let (doc, page) = page_fixture(vec![s_bg]);
    let svg_bg = render_page(&doc, &page).unwrap();
    let rect_w: f64 = svg_bg
        .split("<rect ")
        .find(|r| r.contains("fill-opacity="))
        .and_then(|r| r.split(r#"width=""#).nth(1))
        .and_then(|r| r.split('"').next())
        .and_then(|v| v.parse().ok())
        .expect("TextBkgnd rect width");
    assert!(
        (rect_w - (right_x - left_x)).abs() < 2e-3,
        "TextBkgnd spans full justified width {}: got {rect_w} ({svg_bg})",
        right_x - left_x
    );

    // 6. painted_extent: justified wrapped multi-word lines extend ink bounds
    // to the right margin (`width`), while left-aligned stops at natural width
    // and a single-word wrapped line is NOT stretched.
    let ext_w = 2.4;
    let ext_text = "First line wraps cleanly supercalifragilistic.";
    let s_j = justify_shape(
        6,
        (1.2, 1.0),
        (ext_w, 1.2),
        ext_text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let s_l = justify_shape(
        7,
        (1.2, 1.0),
        (ext_w, 1.2),
        ext_text,
        (0.1, 0.1),
        &[("HorzAlign", "0")],
    );
    let extent_of = |s: &Shape| {
        let d = Document::default();
        let chain = [s];
        crate::textfunc::SheetTextMeasure::painted(&d, s, &chain, ext_text)
            .painted_extent(ext_w)
            .unwrap()
    };
    let (_, jlo, jhi) = extent_of(&s_j);
    let (_, llo, lhi) = extent_of(&s_l);
    assert!(
        (jlo - 0.1).abs() < 1e-6 && (jhi - (ext_w - 0.1)).abs() < 1e-6 && jhi > lhi + 0.5,
        "justified painted_extent must reach right text margin {}: just=({jlo},{jhi}) left=({llo},{lhi})",
        ext_w - 0.1
    );
    // Single-word wrapped line: NOT stretched in painted_extent either.
    let solo_text = "supercalifragilistic expialidocious.";
    let s_solo_j = justify_shape(
        8,
        (1.0, 1.0),
        (2.0, 1.2),
        solo_text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let s_solo_l = justify_shape(
        9,
        (1.0, 1.0),
        (2.0, 1.2),
        solo_text,
        (0.1, 0.1),
        &[("HorzAlign", "0")],
    );
    let solo_ext = |s: &Shape| {
        let d = Document::default();
        let chain = [s];
        crate::textfunc::SheetTextMeasure::painted(&d, s, &chain, solo_text)
            .painted_extent(2.0)
            .unwrap()
    };
    let (_, _, sj_hi) = solo_ext(&s_solo_j);
    let (_, _, sl_hi) = solo_ext(&s_solo_l);
    assert!(
        (sj_hi - sl_hi).abs() < 1e-9,
        "single-word wrapped line must not stretch ink bounds: just={sj_hi} left={sl_hi}"
    );
}

/// #701: CJK lines without spaces distribute space evenly between ideographs
/// while respecting kinsoku punctuation and combining marks; RTL justified
/// paragraphs distribute inter-word gaps right-to-left across `[left_x, right_x]`
/// and keep the final line flush right.
#[test]
fn justified_cjk_and_rtl_lines() {
    let doc = Document::default();
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;

    // 1. Pure CJK without spaces: 8 ideographs wrap 4 + 4 at usable = 4.5 * w1.
    let w1 = face.width_in("图", size);
    let usable = w1 * 4.5;
    let margins = (0.1, 0.1);
    let width = usable + margins.0 + margins.1;
    let left_x = margins.0;
    let right_x = width - margins.1;

    let s_cjk = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.0),
        "图表形状流程结构",
        margins,
        &[("HorzAlign", "3")],
    );
    let chain = [&s_cjk];
    let mut out_cjk = String::new();
    emit_text(
        &doc,
        None,
        &s_cjk,
        &chain,
        width,
        1.0,
        1.0,
        1.0,
        false,
        None,
        None,
        &mut out_cjk,
    );
    assert_valid_svg(&out_cjk);
    let cjk_lines = lines_by_y(&out_cjk);
    assert_eq!(cjk_lines.len(), 2, "8 ideographs wrap 4+4: {out_cjk}");
    assert_eq!(
        cjk_lines[0]
            .iter()
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>(),
        vec!["图", "表", "形", "状"]
    );
    assert!((cjk_lines[0][0].0 - left_x).abs() < 1e-3);
    let cjk_extra = (usable - 4.0 * w1) / 3.0;
    for (i, (x, _)) in cjk_lines[0].iter().enumerate() {
        let expect_x = left_x + (i as f64) * (w1 + cjk_extra);
        assert!(
            (*x - expect_x).abs() < 2e-3,
            "ideograph {i} at {expect_x}: got {x}"
        );
    }
    assert!((cjk_lines[0][3].0 + w1 - right_x).abs() < 2e-3);
    // Last line stays packed flush left as one tspan.
    assert_eq!(cjk_lines[1], vec![(left_x, "流程结构".to_string())]);

    // 2. CJK with kinsoku punctuation: "画图，上色。" wraps from a 2-line
    // paragraph so line 0 is justified into 4 kinsoku-glued units while line 1
    // stays flush left.
    let kin_w: f64 = ["画", "图，", "上", "色。"]
        .iter()
        .map(|s| face.width_in(s, size))
        .sum();
    let next_unit_w = face.width_in("下", size);
    let kin_extra = (next_unit_w * 0.8) / 3.0;
    let usable_kin = kin_w + 3.0 * kin_extra;
    let width_kin = usable_kin + margins.0 + margins.1;
    let right_x_kin = width_kin - margins.1;
    let s_kin = justify_shape(
        2,
        (width_kin / 2.0, 1.0),
        (width_kin, 1.0),
        "画图，上色。下一行文字",
        margins,
        &[("HorzAlign", "3")],
    );
    let chain = [&s_kin];
    let mut out_kin = String::new();
    emit_text(
        &doc,
        None,
        &s_kin,
        &chain,
        width_kin,
        1.0,
        1.0,
        1.0,
        false,
        None,
        None,
        &mut out_kin,
    );
    assert_valid_svg(&out_kin);
    let kin_lines = lines_by_y(&out_kin);
    assert_eq!(kin_lines.len(), 2, "expected 2 wrapped lines: {out_kin}");
    assert_eq!(
        kin_lines[0]
            .iter()
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>(),
        vec!["画", "图，", "上", "色。"],
        "kinsoku closers stay attached to their characters: {:?}",
        kin_lines[0]
    );
    let last_kin0 = kin_lines[0].last().unwrap();
    let kin_end = last_kin0.0 + face.width_in(&last_kin0.1, size);
    assert!(
        (kin_end - right_x_kin).abs() < 2e-3,
        "kinsoku line 0 reaches right margin {right_x_kin}: got {kin_end}"
    );
    assert_eq!(kin_lines[1].len(), 1, "last wrapped line stays flush left");

    // 3. CJK + whole-shape underline bridges continuously across inter-ideograph gaps.
    let mut s_cjk_u = s_cjk.clone();
    if let Some(SheetChild::Section(sec)) = s_cjk_u
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows[0].cells.push(("Style".into(), Cell::value("4")));
    }
    let (doc_u, page_u) = page_fixture(vec![s_cjk_u]);
    let out_cjk_u = render_page(&doc_u, &page_u).unwrap();
    assert_valid_svg(&out_cjk_u);
    assert_eq!(
        out_cjk_u.matches("<line ").count(),
        2,
        "one bridged underline per CJK line: {out_cjk_u}"
    );

    // 4. RTL Arabic/Persian justified paragraph (plain and with <cp> runs + underline).
    let rtl_text = "\u{0633}\u{0644}\u{0627}\u{0645} \u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645} \u{062F}\u{0631} \u{0627}\u{06CC}\u{0646} \u{0645}\u{062A}\u{0646} \u{06A9}\u{0648}\u{062A}\u{0627}\u{0647} \u{0627}\u{0633}\u{062A}.";
    let s_rtl = justify_shape(
        3,
        (0.9, 1.0),
        (1.8, 1.2),
        rtl_text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let chain = [&s_rtl];
    let mut out_rtl = String::new();
    emit_text(
        &doc,
        None,
        &s_rtl,
        &chain,
        1.8,
        1.2,
        1.0,
        1.0,
        false,
        None,
        None,
        &mut out_rtl,
    );
    assert_valid_svg(&out_rtl);
    assert!(out_rtl.contains('\u{2067}') && out_rtl.contains('\u{2069}'));
    let rtl_lines = lines_by_y(&out_rtl);
    assert!(
        rtl_lines.len() >= 2,
        "RTL text wraps into >=2 lines: {out_rtl}"
    );
    // Line 0 emits visual left-to-right chunks: first word (logical start =
    // `سلام`) sits flush right, last word (logical end = `متن`) sits flush left at 0.1.
    assert!(
        rtl_lines[0].len() >= 2,
        "RTL line 0 stretched: {:?}",
        rtl_lines[0]
    );
    let word_x = |line: &[(f64, String)], needle: &str| -> f64 {
        line.iter()
            .find(|(_, t)| strip_bidi_controls(t).trim() == needle)
            .unwrap_or_else(|| panic!("missing {needle:?} in {line:?}"))
            .0
    };
    let x_salam = word_x(&rtl_lines[0], "\u{0633}\u{0644}\u{0627}\u{0645}");
    let x_matn = word_x(&rtl_lines[0], "\u{0645}\u{062A}\u{0646}");
    let rtl_face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let salam_right = x_salam + rtl_face.width_in("\u{0633}\u{0644}\u{0627}\u{0645}", 0.13889);
    assert!(
        (x_matn - 0.1).abs() < 5e-3
            && (salam_right - 1.7).abs() < 5e-3
            && x_salam > x_matn + 1.0,
        "RTL visual order places logical-start سلام flush right (1.7) and logical-end متن flush left (0.1): salam_right={salam_right} ({:?})",
        rtl_lines[0]
    );
    // Last RTL line stays unstretched (single chunk, flush right > 0.1).
    let last_rtl = rtl_lines.last().unwrap();
    assert_eq!(
        last_rtl.len(),
        1,
        "RTL last line stays unstretched: {last_rtl:?}"
    );
    assert!(
        last_rtl[0].0 > 0.2,
        "RTL last line stays flush right: {last_rtl:?}"
    );

    // RTL with <cp> run + underline.
    let mut s_rtl_r = s_rtl.clone();
    let plain_rtl = rtl_text;
    let split_at = plain_rtl.find(' ').unwrap();
    s_rtl_r.sheet.text_raw = Some(format!(
        "<cp IX='0'/><cp IX='1'/>{}<cp IX='0'/>{}",
        &plain_rtl[..split_at],
        &plain_rtl[split_at..]
    ));
    if let Some(SheetChild::Section(sec)) = s_rtl_r
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows.push(Row {
            ix: 1,
            cells: vec![
                ("Color".into(), Cell::value("#ff0000")),
                ("Style".into(), Cell::value("4")),
            ],
            ..Row::default()
        });
    }
    let (doc_r, page_r) = page_fixture(vec![s_rtl_r]);
    let out_rtl_r = render_page(&doc_r, &page_r).unwrap();
    assert_valid_svg(&out_rtl_r);
    assert!(out_rtl_r.contains(r##"fill="#ff0000""##), "{out_rtl_r}");
    assert!(
        out_rtl_r.contains("<line "),
        "RTL underlined run draws deco: {out_rtl_r}"
    );
}

fn doc_default() -> Document {
    Document::default()
}
