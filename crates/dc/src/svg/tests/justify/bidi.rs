//! Mixed-direction UAX #9, RTL/CJK boundary, and fallback tests for justified paragraphs (#701).
use super::*;

/// CodeRabbit finding (major): an LTR justified line containing a multi-word
/// embedded RTL phrase (`A سلام علیکم B ...`) must resolve full-line visual
/// order so `علیکم` sits visually to the LEFT of `سلام` (reading `سلام علیکم`
/// right-to-left) in both plain and `<cp>` run-styled layout, with positive
/// slack stretching the line flush to `right_x`.
#[test]
fn mixed_direction_ltr_line_preserves_embedded_rtl_word_order() {
    let width = 1.6;
    let left_x = 0.1;
    let right_x = width - 0.1;
    let text = "A \u{0633}\u{0644}\u{0627}\u{0645} \u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645} B supercalifragilistic.";
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;

    let word_x = |line: &[(f64, String)], needle: &str| -> f64 {
        line.iter()
            .find(|(_, t)| strip_bidi_controls(t).trim() == needle)
            .unwrap_or_else(|| panic!("missing word {needle:?} in {line:?}"))
            .0
    };

    // 1. Plain mixed-direction LTR line.
    let s = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let chain = [&s];
    let mut out = String::new();
    emit_text(
        &doc_default(),
        None,
        &s,
        &chain,
        width,
        1.2,
        1.0,
        1.0,
        false,
        None,
        None,
        &mut out,
    );
    assert_valid_svg(&out);
    let lines = lines_by_y(&out);
    assert_eq!(lines.len(), 2, "expected 2 wrapped lines: {out}");
    let line0 = &lines[0];
    let xa = word_x(line0, "A");
    let xal = word_x(line0, "\u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645}");
    let xsl = word_x(line0, "\u{0633}\u{0644}\u{0627}\u{0645}");
    let xb = word_x(line0, "B");
    assert!(
        (xa - left_x).abs() < 1e-3,
        "A sits flush left at {left_x}: {xa} ({line0:?})"
    );
    assert!(
        xa < xal && xal < xsl && xsl < xb,
        "RTL phrase must keep RTL visual order (علیکم left of سلام): A={xa} علیکم={xal} سلام={xsl} B={xb}"
    );
    // Confirm positive slack actually stretched the line.
    let natural_end = face.width_in("A ", size)
        + face.width_in("\u{0633}\u{0644}\u{0627}\u{0645}", size)
        + face.width_in(" ", size)
        + face.width_in("\u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645}", size)
        + face.width_in(" B", size);
    let end_b = xb + face.width_in("B", size);
    assert!(
        (end_b - right_x).abs() < 2e-3 && end_b - (left_x + natural_end) > 0.1,
        "line must stretch with positive slack to right_x {right_x}: end_b={end_b} natural={natural_end}"
    );

    // 2. Run-styled mixed-direction LTR line with underlined Arabic phrase
    // `<cp IX='1'/>سلام علیکم<cp IX='0'/>` — must keep visual order AND bridge
    // underline continuously from علیکم to سلام.
    let mut sr = justify_shape(
        2,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    sr.sheet.text_raw = Some(
        "<cp IX='0'/>A <cp IX='1'/>\u{0633}\u{0644}\u{0627}\u{0645} \u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645}<cp IX='0'/> B supercalifragilistic."
            .into(),
    );
    if let Some(SheetChild::Section(sec)) = sr
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows.push(Row {
            ix: 1,
            cells: vec![
                ("Color".into(), Cell::value("#cc0000")),
                ("Style".into(), Cell::value("4")),
            ],
            ..Row::default()
        });
    }
    let (doc, page) = page_fixture(vec![sr]);
    let out_r = render_page(&doc, &page).unwrap();
    assert_valid_svg(&out_r);
    let rlines = lines_by_y(&out_r);
    assert_eq!(
        rlines.len(),
        2,
        "run-styled mixed LTR wraps 2 lines: {out_r}"
    );
    let r0 = &rlines[0];
    let r_xal = word_x(r0, "\u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645}");
    let r_xsl = word_x(r0, "\u{0633}\u{0644}\u{0627}\u{0645}");
    assert!(
        r_xal < r_xsl,
        "run-styled mixed LTR keeps علیکم left of سلام: علیکم={r_xal} سلام={r_xsl} ({r0:?})"
    );
    let y0 = tspans_of(&out_r)[0].1;
    let underlines: Vec<(f64, f64)> = out_r
        .match_indices(r#"<line x1=""#)
        .filter_map(|(at, _)| {
            let chunk = &out_r[at..];
            let x1: f64 = chunk
                .split(r#"x1=""#)
                .nth(1)?
                .split('"')
                .next()?
                .parse()
                .ok()?;
            let y1: f64 = chunk
                .split(r#"y1=""#)
                .nth(1)?
                .split('"')
                .next()?
                .parse()
                .ok()?;
            let x2: f64 = chunk
                .split(r#"x2=""#)
                .nth(1)?
                .split('"')
                .next()?
                .parse()
                .ok()?;
            ((y1 - y0).abs() < 0.05).then_some((x1, x2))
        })
        .collect();
    assert_eq!(
        underlines.len(),
        1,
        "one bridged underline across the underlined RTL phrase: {out_r}"
    );
    let salam_w = face.width_in("\u{0633}\u{0644}\u{0627}\u{0645}", size);
    assert!(
        (underlines[0].0 - r_xal).abs() < 2e-3
            && (underlines[0].1 - (r_xsl + salam_w)).abs() < 2e-3,
        "bridged underline covers both words [{r_xal}, {}]: {underlines:?}",
        r_xsl + salam_w
    );
}

/// CodeRabbit findings (major + minor): an RTL justified line containing a
/// multi-word embedded LTR phrase (`سلام New York امروز ...`) must resolve
/// full-line visual order so `New` sits visually to the LEFT of `York` (reading
/// `New York` left-to-right) in both plain and `<cp>` run-styled layout, with
/// positive slack and `سلام` flush at `right_x`.
#[test]
fn mixed_direction_rtl_line_preserves_embedded_ltr_phrase_order() {
    let width = 2.2;
    let left_x = 0.1;
    let right_x = width - 0.1;
    let text = "\u{0633}\u{0644}\u{0627}\u{0645} New York \u{0627}\u{0645}\u{0631}\u{0648}\u{0632} supercalifragilistic.";
    let size = 0.13889;

    let word_x = |line: &[(f64, String)], needle: &str| -> f64 {
        line.iter()
            .find(|(_, t)| strip_bidi_controls(t).trim() == needle)
            .unwrap_or_else(|| panic!("missing word {needle:?} in {line:?}"))
            .0
    };

    // 1. Plain mixed-direction RTL line.
    let s = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let chain = [&s];
    let mut out = String::new();
    emit_text(
        &doc_default(),
        None,
        &s,
        &chain,
        width,
        1.2,
        1.0,
        1.0,
        false,
        None,
        None,
        &mut out,
    );
    assert_valid_svg(&out);
    let lines = lines_by_y(&out);
    assert_eq!(lines.len(), 2, "expected 2 wrapped lines: {out}");
    let line0 = &lines[0];
    let x_amr = word_x(line0, "\u{0627}\u{0645}\u{0631}\u{0648}\u{0632}");
    let x_new = word_x(line0, "New");
    let x_york = word_x(line0, "York");
    let x_slm = word_x(line0, "\u{0633}\u{0644}\u{0627}\u{0645}");
    assert!(
        (x_amr - left_x).abs() < 2e-3,
        "امروز sits flush at visual left margin {left_x}: got {x_amr} ({line0:?})"
    );
    assert!(
        x_amr < x_new && x_new < x_york && x_york < x_slm,
        "embedded LTR phrase must keep LTR order (New left of York) inside RTL: امروز={x_amr} New={x_new} York={x_york} سلام={x_slm}"
    );
    // Confirm positive slack stretched the line (New..York gap > natural space)
    // and سلام reaches right_x with zero right-margin inset.
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    assert!(
        x_york - (x_new + face.width_in("New", size)) > face.width_in(" ", size) + 0.05,
        "gap between New and York must stretch with positive slack: {line0:?}"
    );
    let salam_end = x_slm + face.width_in("\u{0633}\u{0644}\u{0627}\u{0645}", size);
    assert!(
        (salam_end - right_x).abs() < 2e-3,
        "سلام right edge must reach right_x {right_x}: got {salam_end} ({line0:?})"
    );

    // 2. Run-styled mixed-direction RTL line (underlined `New York`).
    let mut sr = justify_shape(
        2,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    sr.sheet.text_raw = Some(
        "<cp IX='0'/>\u{0633}\u{0644}\u{0627}\u{0645} <cp IX='1'/>New York<cp IX='0'/> \u{0627}\u{0645}\u{0631}\u{0648}\u{0632} supercalifragilistic."
            .into(),
    );
    if let Some(SheetChild::Section(sec)) = sr
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows.push(Row {
            ix: 1,
            cells: vec![
                ("Color".into(), Cell::value("#0055cc")),
                ("Style".into(), Cell::value("4")),
            ],
            ..Row::default()
        });
    }
    let (doc, page) = page_fixture(vec![sr]);
    let out_r = render_page(&doc, &page).unwrap();
    assert_valid_svg(&out_r);
    let rlines = lines_by_y(&out_r);
    assert_eq!(
        rlines.len(),
        2,
        "run-styled mixed RTL wraps 2 lines: {out_r}"
    );
    let r0 = &rlines[0];
    let r_new = word_x(r0, "New");
    let r_york = word_x(r0, "York");
    let r_slm = word_x(r0, "\u{0633}\u{0644}\u{0627}\u{0645}");
    assert!(
        r_new < r_york && r_york < r_slm,
        "run-styled mixed RTL keeps New left of York: New={r_new} York={r_york} سلام={r_slm} ({r0:?})"
    );
    let y0 = tspans_of(&out_r)[0].1;
    let underlines: Vec<(f64, f64)> = out_r
        .match_indices(r#"<line x1=""#)
        .filter_map(|(at, _)| {
            let chunk = &out_r[at..];
            let x1: f64 = chunk
                .split(r#"x1=""#)
                .nth(1)?
                .split('"')
                .next()?
                .parse()
                .ok()?;
            let y1: f64 = chunk
                .split(r#"y1=""#)
                .nth(1)?
                .split('"')
                .next()?
                .parse()
                .ok()?;
            let x2: f64 = chunk
                .split(r#"x2=""#)
                .nth(1)?
                .split('"')
                .next()?
                .parse()
                .ok()?;
            ((y1 - y0).abs() < 0.05).then_some((x1, x2))
        })
        .collect();
    assert_eq!(
        underlines.len(),
        1,
        "one bridged underline under New York: {out_r}"
    );
    assert!(
        (underlines[0].0 - r_new).abs() < 2e-3
            && (underlines[0].1 - (r_york + face.width_in("York", size))).abs() < 2e-3,
        "underline covers New York cleanly: {underlines:?} vs New={r_new} York={r_york}"
    );
}

/// CodeRabbit finding (minor): in a uniform-underlined RTL justified line
/// (which enters the run-styled RTL path even without `<cp>` markers), the
/// first word must land flush at `right_x` with ZERO space-width inset, its
/// separator must sit to the word's visual LEFT, and the bridged underline must
/// reach `right_x`.
#[test]
fn underlined_rtl_justified_line_flush_at_right_margin_without_gap_inset() {
    let width = 1.8;
    let left_x = 0.1;
    let right_x = width - 0.1;
    let text = "\u{0633}\u{0644}\u{0627}\u{0645} \u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645} \u{062F}\u{0631} \u{0627}\u{06CC}\u{0646} \u{0645}\u{062A}\u{0646} \u{06A9}\u{0648}\u{062A}\u{0627}\u{0647} \u{0627}\u{0633}\u{062A}.";
    let mut s = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    if let Some(SheetChild::Section(sec)) = s
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows[0].cells.push(("Style".into(), Cell::value("4")));
    }
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg);
    let lines = lines_by_y(&svg);
    assert!(lines.len() >= 2, "expected >=2 wrapped RTL lines: {svg}");
    let line0 = &lines[0];
    // First word (logical start = visual rightmost) is سلام.
    let (x_salam, t_salam) = line0
        .iter()
        .find(|(_, t)| strip_bidi_controls(t).trim() == "\u{0633}\u{0644}\u{0627}\u{0645}")
        .unwrap_or_else(|| panic!("missing سلام on line 0: {line0:?}"));
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;
    let salam_w = face.width_in("\u{0633}\u{0644}\u{0627}\u{0645}", size);
    let salam_right = x_salam + salam_w;
    assert!(
        (salam_right - right_x).abs() < 2e-3,
        "first RTL word سلام must land flush at right_x {right_x} (no gap inset): got {salam_right} ({line0:?})"
    );
    // Separator space sits strictly to the visual LEFT of سلام.
    let space_x = line0
        .iter()
        .find(|(_, t)| strip_bidi_controls(t).trim().is_empty())
        .map(|(x, _)| *x)
        .expect("separator space chunk");
    assert!(
        space_x < *x_salam,
        "RTL separator space must sit to the visual left of سلام: space_x={space_x} salam_x={x_salam}"
    );
    // Bridged underline runs flush from left_x to right_x with no right-margin inset.
    let y0 = tspans_of(&svg)[0].1;
    let line0_deco: Vec<(f64, f64)> = svg
        .match_indices(r#"<line x1=""#)
        .filter_map(|(at, _)| {
            let chunk = &svg[at..];
            let x1: f64 = chunk
                .split(r#"x1=""#)
                .nth(1)?
                .split('"')
                .next()?
                .parse()
                .ok()?;
            let y1: f64 = chunk
                .split(r#"y1=""#)
                .nth(1)?
                .split('"')
                .next()?
                .parse()
                .ok()?;
            let x2: f64 = chunk
                .split(r#"x2=""#)
                .nth(1)?
                .split('"')
                .next()?
                .parse()
                .ok()?;
            ((y1 - y0).abs() < 0.05).then_some((x1, x2))
        })
        .collect();
    assert_eq!(
        line0_deco.len(),
        1,
        "one continuous bridged underline: {svg}"
    );
    assert!(
        (line0_deco[0].0 - left_x).abs() < 2e-3 && (line0_deco[0].1 - right_x).abs() < 2e-3,
        "underlined RTL line spans full [{left_x}, {right_x}] without inset: {line0_deco:?} ({t_salam})"
    );
}

/// CodeRabbit finding (minor): `HorzAlign = 4` (Visio distributed value, which
/// currently falls through to the `_` centered branch) must still measure
/// `line_w` so bulleted centering and `TextBkgnd` stay identical to `HorzAlign = 1`.
#[test]
fn horz_align_4_centered_fallback_still_measures_line_width() {
    let width = 3.0;
    let text = "One two three four five six seven eight.";
    let emit_ha = |halign: &str, bulleted: bool, with_bg: bool| {
        let mut cells = vec![("HorzAlign", halign)];
        if bulleted {
            cells.push(("Bullet", "1"));
            cells.push(("IndFirst", "-0.18"));
            cells.push(("IndLeft", "0.22"));
        }
        let mut s = justify_shape(1, (1.5, 5.5), (width, 1.2), text, (0.1, 0.1), &cells);
        if with_bg {
            s.sheet.set_cell("TextBkgnd", Cell::value("1"));
        }
        let (doc, page) = page_fixture(vec![s]);
        render_page(&doc, &page).unwrap()
    };

    // Unbulleted + TextBkgnd: HorzAlign=4 must match HorzAlign=1 identically.
    let svg_h1 = emit_ha("1", false, true);
    let svg_h4 = emit_ha("4", false, true);
    assert_eq!(
        tspans_of(&svg_h4),
        tspans_of(&svg_h1),
        "HorzAlign=4 fallback must match centered tspans"
    );
    fn bg_rect(svg: &str) -> &str {
        svg.split("<rect ")
            .find(|r| r.contains("fill-opacity="))
            .expect("TextBkgnd rect")
    }
    assert_eq!(
        bg_rect(&svg_h4),
        bg_rect(&svg_h1),
        "HorzAlign=4 TextBkgnd must span centered line width, not 0"
    );

    // Bulleted: HorzAlign=4 must center [bullet .. text] identically to HorzAlign=1.
    let svg_bh1 = emit_ha("1", true, false);
    let svg_bh4 = emit_ha("4", true, false);
    assert_eq!(
        tspans_of(&svg_bh4),
        tspans_of(&svg_bh1),
        "bulleted HorzAlign=4 fallback must match centered bullet unit placement"
    );
    assert_eq!(
        svg_bh4.matches("<path ").count(),
        1,
        "bullet path emitted: {svg_bh4}"
    );
    assert_eq!(
        svg_bh4.split("<path ").nth(1),
        svg_bh1.split("<path ").nth(1),
        "bullet path position must match centered sibling: h4={svg_bh4} h1={svg_bh1}"
    );
}

/// CodeRabbit finding (minor): UAX #9 Rule L2 must sweep down through the
/// MINIMUM odd level, not the first odd level encountered. When a level-3
/// explicit LRE embedding (`\u{202A}אב גד\u{202C}`) precedes a natural level-1
/// RTL phrase (`הו זח`) inside an LTR paragraph, BOTH phrases must keep
/// right-to-left word order (`גד` left of `אב`, and `זח` left of `הו`).
#[test]
fn mixed_direction_ltr_line_handles_level3_before_level1_rtl() {
    let width = 2.7;
    let left_x = 0.1;
    let right_x = width - 0.1;
    let text = "A \u{202A}\u{05D0}\u{05D1} \u{05D2}\u{05D3}\u{202C} B \u{05D4}\u{05D5} \u{05D6}\u{05D7} supercalifragilisticexpialidocious end.";
    let s = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let doc = Document::default();
    let chain = [&s];
    let mut out = String::new();
    emit_text(
        &doc, None, &s, &chain, width, 1.2, 1.0, 1.0, false, None, None, &mut out,
    );
    assert_valid_svg(&out);
    let lines = lines_by_y(&out);
    assert_eq!(lines.len(), 2, "expected 2 wrapped lines: {out}");
    let line0 = &lines[0];
    let word_x = |needle: &str| -> f64 {
        line0
            .iter()
            .find(|(_, t)| strip_bidi_controls(t).trim() == needle)
            .unwrap_or_else(|| panic!("missing {needle:?} in {line0:?}"))
            .0
    };
    let xa = word_x("A");
    let x_ab = word_x("\u{05D0}\u{05D1}");
    let x_gd = word_x("\u{05D2}\u{05D3}");
    let xb = word_x("B");
    let x_ho = word_x("\u{05D4}\u{05D5}");
    let x_zh = word_x("\u{05D6}\u{05D7}");
    assert!(
        (xa - left_x).abs() < 1e-3
            && xa < x_gd
            && x_gd < x_ab
            && x_ab < xb
            && xb < x_zh
            && x_zh < x_ho,
        "both level-3 LRE and level-1 trailing RTL phrases must reverse cleanly: A={xa} גד={x_gd} אב={x_ab} B={xb} זח={x_zh} הו={x_ho}"
    );
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let end_ho = x_ho + face.width_in("\u{05D4}\u{05D5}", 0.13889);
    assert!(
        (end_ho - right_x).abs() < 2e-3,
        "line 0 reaches right_x {right_x}: got {end_ho} ({line0:?})"
    );
}

/// CodeRabbit finding (minor): embedded RTL runs inside a run-styled LTR line
/// must measure with `tb.font` (the Latin `<text>` face the `<tspan>` paints
/// with), NOT `ComplexScriptFont`, so differing Font vs ComplexScriptFont
/// advances never misplace the right edge.
#[test]
fn embedded_rtl_run_in_ltr_line_measures_with_paragraph_font() {
    let width = 1.6;
    let right_x = width - 0.1;
    let text = "A \u{0633}\u{0644}\u{0627}\u{0645} \u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645} B supercalifragilistic.";
    let mut s = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    s.sheet.text_raw = Some(
        "<cp IX='0'/>A <cp IX='1'/>\u{0633}\u{0644}\u{0627}\u{0645} \u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645}<cp IX='0'/> B supercalifragilistic."
            .into(),
    );
    if let Some(SheetChild::Section(sec)) = s
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        // Set ComplexScriptFont to Liberation Mono while Font stays Carlito:
        // an LTR `<tspan>` inherits Carlito, so measuring with ComplexScriptFont
        // would shift B away from right_x.
        sec.rows[0]
            .cells
            .push(("ComplexScriptFont".into(), Cell::value("Liberation Mono")));
        sec.rows.push(Row {
            ix: 1,
            cells: vec![("Color".into(), Cell::value("#cc0000"))],
            ..Row::default()
        });
    }
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg);
    let lines = lines_by_y(&svg);
    assert_eq!(lines.len(), 2, "expected 2 lines: {svg}");
    let line0 = &lines[0];
    let (xb, _) = line0
        .iter()
        .find(|(_, t)| t.trim() == "B")
        .expect("word B on line 0");
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let end_b = xb + face.width_in("B", 0.13889);
    assert!(
        (end_b - right_x).abs() < 2e-3,
        "B must land flush at right_x {right_x} using paragraph font metrics: got {end_b} ({line0:?})"
    );
}

/// CodeRabbit finding (minor): on a mixed RTL/CJK line with a leading RLE mark
/// (`\u{202B}中文אב ...`), empty CJK gaps must stay between their visual CJK
/// neighbors — never drifting past the last visible glyph after Rule L2 — so
/// the last visible character reaches `right_x` in BOTH plain and run-styled
/// RTL layout.
#[test]
fn mixed_rtl_cjk_line_keeps_empty_cjk_gap_interior_and_reaches_right_margin() {
    let width = 1.5;
    let left_x = 0.1;
    let right_x = width - 0.1;
    let text = "\u{202B}\u{4E2D}\u{6587}\u{05D0}\u{05D1} supercalifragilistic.";
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;

    let verify = |svg: &str, label: &str| {
        assert_valid_svg(svg);
        let lines = lines_by_y(svg);
        assert_eq!(lines.len(), 2, "{label}: expected 2 wrapped lines: {svg}");
        let line0 = &lines[0];
        let word_x = |needle: &str| -> f64 {
            line0
                .iter()
                .find(|(_, t)| strip_bidi_controls(t).trim() == needle)
                .unwrap_or_else(|| panic!("{label}: missing {needle:?} in {line0:?}"))
                .0
        };
        let x_ab = word_x("\u{05D0}\u{05D1}");
        let x_zh = word_x("\u{4E2D}");
        let x_wen = word_x("\u{6587}");
        assert!(
            (x_ab - left_x).abs() < 2e-3,
            "{label}: אב sits flush left at {left_x}: got {x_ab} ({line0:?})"
        );
        assert!(
            x_ab < x_zh && x_zh < x_wen,
            "{label}: visual order must be אב < 中 < 文: אב={x_ab} 中={x_zh} 文={x_wen} ({line0:?})"
        );
        // The empty CJK gap stretches between 中 and 文 (well beyond raw width(中)),
        // and 文 is the LAST visible item reaching right_x with zero trailing gap.
        assert!(
            x_wen - (x_zh + face.width_in("\u{4E2D}", size)) > 0.2,
            "{label}: empty CJK gap between 中 and 文 must stretch: {line0:?}"
        );
        let end_wen = x_wen + face.width_in("\u{6587}", size);
        assert!(
            (end_wen - right_x).abs() < 2e-3,
            "{label}: last visible glyph 文 must reach right_x {right_x} (no trailing gap): got {end_wen} ({line0:?})"
        );
        assert!(
            line0
                .last()
                .is_some_and(|(_, t)| strip_bidi_controls(t).trim() == "\u{6587}"),
            "{label}: 文 must be the final visible chunk on line 0: {line0:?}"
        );
    };

    // 1. Plain RTL layout.
    let s_plain = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let chain = [&s_plain];
    let mut out_plain = String::new();
    emit_text(
        &Document::default(),
        None,
        &s_plain,
        &chain,
        width,
        1.2,
        1.0,
        1.0,
        false,
        None,
        None,
        &mut out_plain,
    );
    verify(&out_plain, "plain RTL+CJK");

    // 2. Run-styled RTL layout (whole-shape underline).
    let mut s_run = s_plain.clone();
    if let Some(SheetChild::Section(sec)) = s_run
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows[0].cells.push(("Style".into(), Cell::value("4")));
    }
    let (doc, page) = page_fixture(vec![s_run]);
    let out_run = render_page(&doc, &page).unwrap();
    verify(&out_run, "run-styled RTL+CJK");
    // Line 0 underline reaches flush from left_x to right_x.
    assert!(
        out_run.contains(&format!(r#"<line x1="{left_x:.4}""#))
            && out_run.contains(&format!(r#"x2="{right_x:.4}""#)),
        "run-styled RTL+CJK underline spans full [{left_x}, {right_x}]: {out_run}"
    );
}

/// CodeRabbit finding (major): in an RTL justified line containing
/// space-separated numbers (`א 12 34 ב ...`), the spaces resolve to level 1
/// (RTL base) and MUST remain boundaries during Rule L2 so `12` and `34`
/// reverse into visual order `ב 34 12 א` (not `ב 12 34 א`), in both plain and
/// run-styled RTL layout.
#[test]
fn rtl_space_separated_numbers_preserve_rtl_run_order() {
    let width = 1.6;
    let left_x = 0.1;
    let right_x = width - 0.1;
    let text = "\u{05D0} 12 34 \u{05D1} supercalifragilistic.";

    let verify = |svg: &str, label: &str| {
        assert_valid_svg(svg);
        let lines = lines_by_y(svg);
        assert_eq!(lines.len(), 2, "{label}: expected 2 lines: {svg}");
        let line0 = &lines[0];
        let word_x = |needle: &str| -> f64 {
            line0
                .iter()
                .find(|(_, t)| strip_bidi_controls(t).trim() == needle)
                .unwrap_or_else(|| panic!("{label}: missing {needle:?} in {line0:?}"))
                .0
        };
        let x_bet = word_x("\u{05D1}");
        let x_34 = word_x("34");
        let x_12 = word_x("12");
        let x_alef = word_x("\u{05D0}");
        assert!(
            (x_bet - left_x).abs() < 2e-3 && x_bet < x_34 && x_34 < x_12 && x_12 < x_alef,
            "{label}: visual order must be ב < 34 < 12 < א: ב={x_bet} 34={x_34} 12={x_12} א={x_alef} ({line0:?})"
        );
        let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
        let end_alef = x_alef + face.width_in("\u{05D0}", 0.13889);
        assert!(
            (end_alef - right_x).abs() < 2e-3,
            "{label}: א must reach right_x {right_x}: got {end_alef} ({line0:?})"
        );
    };

    // 1. Plain RTL layout.
    let s_plain = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let chain = [&s_plain];
    let mut out_plain = String::new();
    emit_text(
        &Document::default(),
        None,
        &s_plain,
        &chain,
        width,
        1.2,
        1.0,
        1.0,
        false,
        None,
        None,
        &mut out_plain,
    );
    verify(&out_plain, "plain RTL numbers");

    // 2. Run-styled RTL layout (whole-shape underline).
    let mut s_run = s_plain.clone();
    if let Some(SheetChild::Section(sec)) = s_run
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows[0].cells.push(("Style".into(), Cell::value("4")));
    }
    let (doc, page) = page_fixture(vec![s_run]);
    let out_run = render_page(&doc, &page).unwrap();
    verify(&out_run, "run-styled RTL numbers");
}

/// CodeRabbit finding (minor): underline/strikethrough bridging across a gap
/// must compare effective decoration properties (underline/strike, ink, font
/// size) rather than style indices — a bold-only transition on an underlined
/// phrase keeps one continuous bridged rule in BOTH LTR and RTL layout, while
/// an undecorated separator still breaks the rule.
#[test]
fn bold_only_style_change_still_bridges_underline_in_ltr_and_rtl() {
    let width_ltr = 2.0;
    let width_rtl = 1.9;

    // 1. LTR: style 0 = regular underlined, style 1 = bold underlined (same
    // color and size), separator space carries style 1.
    let text_ltr = "Alpha beta gamma supercalifragilistic.";
    let mut s_ltr = justify_shape(
        1,
        (width_ltr / 2.0, 1.0),
        (width_ltr, 1.2),
        text_ltr,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    s_ltr.sheet.text_raw =
        Some("<cp IX='0'/>Alpha <cp IX='1'/>beta gamma<cp IX='0'/> supercalifragilistic.".into());
    if let Some(SheetChild::Section(sec)) = s_ltr
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows[0].cells.push(("Style".into(), Cell::value("4"))); // underline
        sec.rows.push(Row {
            ix: 1,
            cells: vec![("Style".into(), Cell::value("5"))], // bold + underline
            ..Row::default()
        });
    }
    let (doc, page) = page_fixture(vec![s_ltr]);
    let svg_ltr = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg_ltr);
    let y0_ltr = tspans_of(&svg_ltr)[0].1;
    let ltr_lines: Vec<(f64, f64)> = svg_ltr
        .match_indices(r#"<line x1=""#)
        .filter_map(|(at, _)| {
            let c = &svg_ltr[at..];
            let x1: f64 = c.split(r#"x1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let y1: f64 = c.split(r#"y1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let x2: f64 = c.split(r#"x2=""#).nth(1)?.split('"').next()?.parse().ok()?;
            ((y1 - y0_ltr).abs() < 0.05).then_some((x1, x2))
        })
        .collect();
    assert_eq!(
        ltr_lines.len(),
        1,
        "LTR bold-only change must keep one bridged underline: {svg_ltr}"
    );
    assert!(
        (ltr_lines[0].1 - (width_ltr - 0.1)).abs() < 2e-3,
        "LTR bridged underline reaches right_x {}: {ltr_lines:?}",
        width_ltr - 0.1
    );

    // 2. RTL: same bold-only change on an underlined RTL line.
    let right_x = width_rtl - 0.1;
    let text_rtl = "\u{0633}\u{0644}\u{0627}\u{0645} \u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645} \u{062F}\u{0631} \u{0627}\u{06CC}\u{0646} \u{0645}\u{062A}\u{0646} \u{06A9}\u{0648}\u{062A}\u{0627}\u{0647} \u{0627}\u{0633}\u{062A}.";
    let mut s_rtl = justify_shape(
        2,
        (width_rtl / 2.0, 1.0),
        (width_rtl, 1.2),
        text_rtl,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let split_at = text_rtl.find(' ').unwrap();
    s_rtl.sheet.text_raw = Some(format!(
        "<cp IX='0'/>{}<cp IX='1'/>{}",
        &text_rtl[..split_at],
        &text_rtl[split_at..]
    ));
    if let Some(SheetChild::Section(sec)) = s_rtl
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows[0].cells.push(("Style".into(), Cell::value("4")));
        sec.rows.push(Row {
            ix: 1,
            cells: vec![("Style".into(), Cell::value("5"))],
            ..Row::default()
        });
    }
    let (doc, page) = page_fixture(vec![s_rtl]);
    let svg_rtl = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg_rtl);
    let y0_rtl = tspans_of(&svg_rtl)[0].1;
    let rtl_lines: Vec<(f64, f64)> = svg_rtl
        .match_indices(r#"<line x1=""#)
        .filter_map(|(at, _)| {
            let c = &svg_rtl[at..];
            let x1: f64 = c.split(r#"x1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let y1: f64 = c.split(r#"y1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let x2: f64 = c.split(r#"x2=""#).nth(1)?.split('"').next()?.parse().ok()?;
            ((y1 - y0_rtl).abs() < 0.05).then_some((x1, x2))
        })
        .collect();
    assert_eq!(
        rtl_lines.len(),
        1,
        "RTL bold-only change must keep one bridged underline: {svg_rtl}"
    );
    assert!(
        (rtl_lines[0].0 - 0.1).abs() < 2e-3 && (rtl_lines[0].1 - right_x).abs() < 2e-3,
        "RTL bridged underline spans full [0.1, {right_x}]: {rtl_lines:?}"
    );
}
