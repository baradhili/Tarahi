//! Bidi-control edge, multi-run separator, nested embedding, and terminal
//! hanging NBSP regression tests for justified paragraphs (#701).
use super::*;

/// CodeRabbit finding (minor): a leading paragraph-direction mark followed by
/// a space (`"\u{202A} alpha beta ..."`) must fold the control mark and
/// leading space into piece 0 so the leading space is preserved, the gap count
/// matches `pieces.len() - 1`, and the line reaches `right_x`.
#[test]
fn leading_direction_mark_with_leading_space_preserves_space_and_margin() {
    let width = 1.5;
    let left_x = 0.1;
    let right_x = width - 0.1;
    let text = "\u{202A} alpha beta supercalifragilistic.";
    let pieces = justify_pieces("\u{202A} alpha beta");
    assert_eq!(
        pieces.len(),
        2,
        "leading LRE + space folds into piece 0 (2 pieces, 1 gap): {pieces:?}"
    );
    assert_eq!(
        &"\u{202A} alpha beta"[pieces[0].start..pieces[0].end],
        "\u{202A} alpha"
    );
    assert_eq!(
        &"\u{202A} alpha beta"[pieces[1].start..pieces[1].end],
        "beta"
    );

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
    assert!(
        lines[0][0].1.starts_with(" alpha"),
        "leading space must survive on piece 0: {:?}",
        lines[0]
    );
    assert!((lines[0][0].0 - left_x).abs() < 1e-3);
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let last = lines[0].last().unwrap();
    let end = last.0 + face.width_in(&last.1, 0.13889);
    assert!(
        (end - right_x).abs() < 2e-3,
        "line 0 must reach right_x {right_x}: got {end} ({out})"
    );

    // Leading LRM + space (`"\u{200E} alpha beta ..."`) must fold LRM + space
    // into piece 0 rather than creating a bidi-only piece 0 with a stretchable
    // gap after LRM; trailing space + PDF (`"\u{202A}alpha beta \u{202C}"`)
    // must not create a trailing bidi-only piece; bidi-only lines return empty.
    let lrm_line = "\u{200E} alpha beta";
    let lrm_pieces = justify_pieces(lrm_line);
    assert_eq!(
        lrm_pieces.len(),
        2,
        "LRM + space folds into piece 0: {lrm_pieces:?}"
    );
    assert_eq!(
        &lrm_line[lrm_pieces[0].start..lrm_pieces[0].end],
        "\u{200E} alpha"
    );
    assert_eq!(&lrm_line[lrm_pieces[1].start..lrm_pieces[1].end], "beta");

    let pdf_line = "\u{202A}alpha beta \u{202C}";
    let pdf_pieces = justify_pieces(pdf_line);
    assert_eq!(
        pdf_pieces.len(),
        2,
        "trailing space + PDF is excluded: {pdf_pieces:?}"
    );
    assert_eq!(
        &pdf_line[pdf_pieces[0].start..pdf_pieces[0].end],
        "\u{202A}alpha"
    );
    assert_eq!(&pdf_line[pdf_pieces[1].start..pdf_pieces[1].end], "beta");

    assert!(
        justify_pieces("\u{200E} \u{202A} \u{202C}").is_empty(),
        "bidi-only + space line is not justifiable"
    );
    assert!(
        !line_justifiable("\u{202A}alpha \u{202C}"),
        "single visible word wrapped in LRE..PDF is not justifiable"
    );

    // End-to-end SVG verification for both leading LRM + space and a wrapped
    // non-last line ending with trailing space + PDF (`"\u{202A}alpha beta \u{202C}"`).
    let s_lrm = justify_shape(
        2,
        (width / 2.0, 1.0),
        (width, 1.2),
        "\u{200E} alpha beta supercalifragilistic.",
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let chain_lrm = [&s_lrm];
    let mut out_lrm = String::new();
    emit_text(
        &doc,
        None,
        &s_lrm,
        &chain_lrm,
        width,
        1.2,
        1.0,
        1.0,
        false,
        None,
        None,
        &mut out_lrm,
    );
    assert_valid_svg(&out_lrm);
    let lrm_lines = lines_by_y(&out_lrm);
    assert_eq!(lrm_lines.len(), 2, "expected 2 wrapped lines: {out_lrm}");
    assert!(
        lrm_lines[0][0].1.starts_with("\u{200E} alpha"),
        "leading LRM + space must survive on piece 0: {:?}",
        lrm_lines[0]
    );
    assert!((lrm_lines[0][0].0 - left_x).abs() < 1e-3);
    let (x_lrm_last, t_lrm_last) = lrm_lines[0].last().unwrap();
    assert_eq!(t_lrm_last, "beta", "line0={:?}", lrm_lines[0]);
    let end_lrm = x_lrm_last + face.width_in("beta", 0.13889);
    assert!(
        (end_lrm - right_x).abs() < 2e-3,
        "leading LRM + space line must reach right_x {right_x}: got {end_lrm} ({out_lrm})"
    );

    let s_pdf = justify_shape(
        3,
        (width / 2.0, 1.0),
        (width, 1.2),
        "\u{202A}alpha beta \u{202C} supercalifragilistic.",
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let chain_pdf = [&s_pdf];
    let mut out_pdf = String::new();
    emit_text(
        &doc,
        None,
        &s_pdf,
        &chain_pdf,
        width,
        1.2,
        1.0,
        1.0,
        false,
        None,
        None,
        &mut out_pdf,
    );
    assert_valid_svg(&out_pdf);
    let pdf_lines = lines_by_y(&out_pdf);
    assert_eq!(pdf_lines.len(), 2, "expected 2 lines: {out_pdf}");
    let (x_pdf_last, t_pdf_last) = pdf_lines[0].last().unwrap();
    assert_eq!(t_pdf_last, "beta", "line0={:?}", pdf_lines[0]);
    let end_pdf = x_pdf_last + face.width_in("beta", 0.13889);
    assert!(
        (end_pdf - right_x).abs() < 2e-3,
        "last visible word before trailing space+PDF must reach right_x {right_x}: got {end_pdf} ({out_pdf})"
    );
}

/// CodeRabbit finding (minor): when a separator consists of multiple style runs
/// (`g_runs.len() > 1`, e.g., two spaces with a bold-only `<cp>` transition
/// inside the separator) that share effective underline properties, EVERY
/// separator chunk must carry the computed bridge flags so the underline stays
/// one continuous bridged `<line>` instead of flushing on the first blank chunk.
#[test]
fn multi_run_separator_preserves_decoration_bridging() {
    let width = 1.6;
    let left_x = 0.1;
    let right_x = width - 0.1;
    // Two spaces between Alpha and beta: space 1 has style 0 (regular +
    // underline), space 2 has style 1 (bold + underline), forcing `g_runs.len() == 2`.
    let text = "Alpha  beta supercalifragilistic.";
    let mut s = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    s.sheet.text_raw =
        Some("<cp IX='0'/>Alpha <cp IX='1'/> beta<cp IX='0'/> supercalifragilistic.".into());
    if let Some(SheetChild::Section(sec)) = s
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
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg);
    let lines = lines_by_y(&svg);
    assert_eq!(lines.len(), 2, "expected 2 wrapped lines: {svg}");
    let y0 = tspans_of(&svg)[0].1;
    let underlines: Vec<(f64, f64)> = svg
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
        underlines.len(),
        1,
        "multi-run separator with matching deco props must bridge into 1 underline: {svg}"
    );
    assert!(
        (underlines[0].0 - left_x).abs() < 2e-3 && (underlines[0].1 - right_x).abs() < 2e-3,
        "bridged underline spans full [{left_x}, {right_x}]: {underlines:?}"
    );
}

/// CodeRabbit finding (minor): stripping the single outer paragraph-direction
/// mark (`\u{202A}` in LTR, `\u{202B}` in RTL) must preserve subsequent nested
/// embeddings (`"\u{202A}\u{202B}אב cd\u{202C} ef"` keeps its inner RLE so `cd`
/// orders left of `אב`, and `"\u{202B}\u{202A}ab cd\u{202C} ef ..."` keeps its
/// inner LRE so `ab` orders left of `cd`).
#[test]
fn nested_leading_embeddings_preserve_inner_direction_order() {
    let width = 1.6;
    let text_ltr = "\u{202A}\u{202B}\u{05D0}\u{05D1} cd\u{202C} ef supercalifragilistic.";
    let s = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        text_ltr,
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
    let x_cd = word_x("cd");
    let x_ab = word_x("\u{05D0}\u{05D1}");
    let x_ef = word_x("ef");
    assert!(
        x_cd < x_ab && x_ab < x_ef,
        "nested RLE inside outer LRE must keep cd left of אב, both left of ef: cd={x_cd} אב={x_ab} ef={x_ef} ({line0:?})"
    );
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let end_ef = x_ef + face.width_in("ef", 0.13889);
    assert!(
        (end_ef - (width - 0.1)).abs() < 2e-3,
        "line 0 must reach right_x {}: got {end_ef} ({line0:?})",
        width - 0.1
    );

    // Run-styled variant of the same nested embedding line.
    let mut sr = justify_shape(
        2,
        (width / 2.0, 1.0),
        (width, 1.2),
        text_ltr,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    sr.sheet.text_raw = Some(format!("<cp IX='0'/><cp IX='1'/>{text_ltr}"));
    if let Some(SheetChild::Section(sec)) = sr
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
    let (doc_r, page_r) = page_fixture(vec![sr]);
    let out_r = render_page(&doc_r, &page_r).unwrap();
    assert_valid_svg(&out_r);
    let rlines = lines_by_y(&out_r);
    assert_eq!(rlines.len(), 2, "expected 2 run-styled lines: {out_r}");
    let rword_x = |needle: &str| -> f64 {
        rlines[0]
            .iter()
            .find(|(_, t)| strip_bidi_controls(t).trim() == needle)
            .unwrap_or_else(|| panic!("missing {needle:?} in {:?}", rlines[0]))
            .0
    };
    assert!(
        rword_x("cd") < rword_x("\u{05D0}\u{05D1}") && rword_x("\u{05D0}\u{05D1}") < rword_x("ef"),
        "run-styled nested RLE must keep cd left of אב: {:?}",
        rlines[0]
    );
}

/// CodeRabbit finding (minor): a wrapped non-last line ending with a terminal
/// hanging NBSP (`U+00A0`, #235) must exclude the hanging NBSP from the
/// justification fit width (matching `wrap_block_text_scaled`'s `hang_trim`),
/// preserve its emitted advance past the margin, and include it in `TextBkgnd`
/// and `painted_extent` across plain LTR, run-styled LTR, and RTL paths.
#[test]
fn terminal_hanging_nbsp_excluded_from_fit_width_and_covered_by_extents() {
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;
    let nbsp_w = face.width_in("\u{00A0}", size);

    // 1. Plain LTR: choose width strictly between fit_w("Alpha beta gamma delta")
    // and fit_w + nbsp_w so justification would fail if NBSP were included in
    // fit width, while line 1 ("next.") fits cleanly without hard-splitting.
    let line0_vis = "Alpha beta gamma delta";
    let fit_ltr = face.width_in(line0_vis, size);
    let width_ltr = fit_ltr + nbsp_w * 0.5 + 0.2; // usable = target_w = fit_ltr + 0.5 * nbsp_w
    let left_x = 0.1;
    let right_x = width_ltr - 0.1;
    let text_ltr = "Alpha beta gamma delta\u{00A0} next.";
    let mut s_ltr = justify_shape(
        1,
        (width_ltr / 2.0, 1.0),
        (width_ltr, 1.2),
        text_ltr,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    s_ltr.sheet.set_cell("TextBkgnd", Cell::value("#ffff00"));
    let (doc, page) = page_fixture(vec![s_ltr.clone()]);
    let svg_ltr = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg_ltr);
    let ltr_lines = lines_by_y(&svg_ltr);
    assert_eq!(ltr_lines.len(), 2, "expected 2 LTR lines: {svg_ltr}");
    let (x_delta, t_delta) = ltr_lines[0].last().unwrap();
    assert!(
        t_delta.ends_with('\u{00A0}') && t_delta.trim_end_matches('\u{00A0}') == "delta",
        "terminal NBSP must remain on last chunk: {ltr_lines:?}"
    );
    let delta_end = x_delta + face.width_in("delta", size);
    assert!(
        (delta_end - right_x).abs() < 2e-3,
        "visible word delta must land flush at right_x {right_x} (NBSP excluded from fit): got {delta_end} ({ltr_lines:?})"
    );
    // TextBkgnd rect covers the hanging NBSP past right_x.
    let bkgnd_ltr = svg_ltr
        .split(r##"<rect x=""##)
        .find(|c| c.contains(r##"fill="#ffff00""##))
        .expect("yellow TextBkgnd rect");
    let bx: f64 = bkgnd_ltr.split('"').next().unwrap().parse().unwrap();
    let bw: f64 = bkgnd_ltr
        .split(r#"width=""#)
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        ((bx + bw) - (right_x + nbsp_w)).abs() < 2e-3,
        "LTR TextBkgnd must cover hanging NBSP to {}: got {} ({svg_ltr})",
        right_x + nbsp_w,
        bx + bw
    );
    let chain = [&s_ltr];
    let measure = crate::textfunc::SheetTextMeasure::painted(&doc, &s_ltr, &chain, text_ltr);
    let (_, _, ext_right_ltr) = measure.painted_extent(width_ltr).unwrap();
    assert!(
        (ext_right_ltr - (right_x + nbsp_w)).abs() < 2e-3,
        "LTR painted_extent must cover hanging NBSP to {}: got {ext_right_ltr}",
        right_x + nbsp_w
    );

    // 2. Run-styled LTR with underline under the same tight slack.
    let mut s_run = s_ltr.clone();
    s_run.id = 2;
    s_run.sheet.text_raw =
        Some("<cp IX='0'/>Alpha beta gamma delta\u{00A0}<cp IX='1'/> next.".into());
    if let Some(SheetChild::Section(sec)) = s_run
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
    let (doc_r, page_r) = page_fixture(vec![s_run]);
    let svg_run = render_page(&doc_r, &page_r).unwrap();
    assert_valid_svg(&svg_run);
    let run_lines = lines_by_y(&svg_run);
    assert_eq!(run_lines.len(), 2, "expected 2 run-styled lines: {svg_run}");
    let (rx_delta, rt_delta) = run_lines[0].last().unwrap();
    assert!(
        rt_delta.ends_with('\u{00A0}') && rt_delta.trim_end_matches('\u{00A0}') == "delta",
        "run-styled LTR preserves NBSP on last chunk: {:?} svg={svg_run}",
        run_lines[0]
    );
    let rdelta_end = rx_delta + face.width_in("delta", size);
    assert!(
        (rdelta_end - right_x).abs() < 2e-3,
        "run-styled visible word delta lands flush at right_x {right_x}: got {rdelta_end} ({:?})",
        run_lines[0]
    );
    let y0 = tspans_of(&svg_run)[0].1;
    let u_lines: Vec<(f64, f64)> = svg_run
        .match_indices(r#"<line x1=""#)
        .filter_map(|(at, _)| {
            let c = &svg_run[at..];
            let x1: f64 = c.split(r#"x1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let y1: f64 = c.split(r#"y1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let x2: f64 = c.split(r#"x2=""#).nth(1)?.split('"').next()?.parse().ok()?;
            ((y1 - y0).abs() < 0.05).then_some((x1, x2))
        })
        .collect();
    assert_eq!(
        u_lines.len(),
        1,
        "one bridged underline on line 0: {svg_run}"
    );
    assert!(
        (u_lines[0].0 - left_x).abs() < 2e-3 && (u_lines[0].1 - right_x).abs() < 2e-3,
        "bridged underline ends flush at right_x {right_x}: {u_lines:?}"
    );

    // 3. RTL plain + underlined with terminal hanging NBSP under tight slack.
    let rtl_line0 = "\u{0633}\u{0644}\u{0627}\u{0645} \u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645}";
    let rtl_text = format!(
        "{rtl_line0}\u{00A0} \u{06A9}\u{0648}\u{062A}\u{0627}\u{0647} \u{0627}\u{0633}\u{062A}."
    );
    let fit_rtl = face.width_in(rtl_line0, size);
    let width_rtl = fit_rtl + nbsp_w * 0.5 + 0.2;
    let rtl_right = width_rtl - 0.1;
    let mut s_rtl = justify_shape(
        3,
        (width_rtl / 2.0, 1.0),
        (width_rtl, 1.2),
        &rtl_text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    s_rtl.sheet.set_cell("TextBkgnd", Cell::value("#ffff00"));
    let (doc_rtl, page_rtl) = page_fixture(vec![s_rtl.clone()]);
    let svg_rtl = render_page(&doc_rtl, &page_rtl).unwrap();
    assert_valid_svg(&svg_rtl);
    let rtl_lines = lines_by_y(&svg_rtl);
    assert!(rtl_lines.len() >= 2, "expected >=2 RTL lines: {svg_rtl}");
    let first_vis = rtl_lines[0]
        .iter()
        .find(|(_, t)| {
            strip_bidi_controls(t).contains('\u{0627}')
                || strip_bidi_controls(t).contains('\u{0645}')
        })
        .expect("visible RTL chunk on line 0");
    assert!(
        (first_vis.0 - left_x).abs() < 2e-3,
        "RTL leftmost visible word must start flush at left_x {left_x} (NBSP hangs left): {:?}",
        rtl_lines[0]
    );
    let hang_chunk = rtl_lines[0]
        .iter()
        .find(|(_, t)| strip_bidi_controls(t) == "\u{00A0}")
        .expect("hanging NBSP chunk emitted in RTL");
    assert!(
        (hang_chunk.0 - (left_x - nbsp_w)).abs() < 2e-3,
        "RTL hanging NBSP must sit at left_x - nbsp_w ({}): got {} ({:?})",
        left_x - nbsp_w,
        hang_chunk.0,
        rtl_lines[0]
    );
    let (x_salam, _) = rtl_lines[0]
        .iter()
        .find(|(_, t)| strip_bidi_controls(t).trim() == "\u{0633}\u{0644}\u{0627}\u{0645}")
        .expect("سلام on RTL line 0");
    assert!(
        ((x_salam + face.width_in("\u{0633}\u{0644}\u{0627}\u{0645}", size)) - rtl_right).abs()
            < 2e-3,
        "RTL logical-start سلام must land flush at right_x {rtl_right}: {:?}",
        rtl_lines[0]
    );
    let bkgnd_rtl = svg_rtl
        .split(r##"<rect x=""##)
        .find(|c| c.contains(r##"fill="#ffff00""##))
        .expect("yellow RTL TextBkgnd rect");
    let rbx: f64 = bkgnd_rtl.split('"').next().unwrap().parse().unwrap();
    let rbw: f64 = bkgnd_rtl
        .split(r#"width=""#)
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        (rbx - (left_x - nbsp_w)).abs() < 2e-3 && ((rbx + rbw) - rtl_right).abs() < 2e-3,
        "RTL TextBkgnd must span [{}, {rtl_right}]: got [{rbx}, {}] ({svg_rtl})",
        left_x - nbsp_w,
        rbx + rbw
    );

    // Run-styled underlined RTL with terminal hanging NBSP.
    let mut s_rtl_r = s_rtl;
    s_rtl_r.id = 4;
    let split_at = rtl_text.find(' ').unwrap();
    s_rtl_r.sheet.text_raw = Some(format!(
        "<cp IX='0'/>{}<cp IX='1'/>{}",
        &rtl_text[..split_at],
        &rtl_text[split_at..]
    ));
    if let Some(SheetChild::Section(sec)) = s_rtl_r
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
    let (doc_rr, page_rr) = page_fixture(vec![s_rtl_r]);
    let svg_rr = render_page(&doc_rr, &page_rr).unwrap();
    assert_valid_svg(&svg_rr);
    let rr_lines = lines_by_y(&svg_rr);
    assert!(
        rr_lines.len() >= 2,
        "expected >=2 run-styled RTL lines: {svg_rr}"
    );
    let rr_hang = rr_lines[0]
        .iter()
        .find(|(_, t)| strip_bidi_controls(t) == "\u{00A0}")
        .expect("run-styled RTL hanging NBSP chunk");
    assert!(
        (rr_hang.0 - (left_x - nbsp_w)).abs() < 2e-3,
        "run-styled RTL hanging NBSP must sit at {}: {:?}",
        left_x - nbsp_w,
        rr_lines[0]
    );
}

/// CodeRabbit finding (minor): an interior bidi format control surrounded by
/// spaces (`"alpha \u{200E} beta gamma ..."`) must stay inside the single
/// separator gap rather than creating a standalone control-only piece, so
/// justification slack is distributed equally across the two visible
/// inter-word gaps (`alpha`–`beta` and `beta`–`gamma`) while preserving the
/// control and its character offset.
#[test]
fn interior_bidi_control_stays_in_single_separator() {
    let line = "alpha \u{200E} beta gamma";
    let pieces = justify_pieces(line);
    assert_eq!(
        pieces.len(),
        3,
        "interior LRM must not create a 4th piece: {pieces:?}"
    );
    assert_eq!(&line[pieces[0].start..pieces[0].end], "alpha");
    assert_eq!(&line[pieces[0].end..pieces[0].gap_end], " \u{200E} ");
    assert_eq!(&line[pieces[1].start..pieces[1].end], "beta");
    assert_eq!(&line[pieces[1].end..pieces[1].gap_end], " ");
    assert_eq!(&line[pieces[2].start..pieces[2].end], "gamma");

    // End-to-end SVG check: `alpha`–`beta` and `beta`–`gamma` receive equal
    // added slack beyond their authored spaces.
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;
    let fit_w = face.width_in(line, size);
    let width = fit_w + 0.5;
    let s = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        "alpha \u{200E} beta gamma supercalifragilistic.",
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg);
    let lines = lines_by_y(&svg);
    assert_eq!(lines.len(), 2, "expected 2 lines: {svg}");
    let l0 = &lines[0];
    let find_x = |prefix: &str| {
        l0.iter()
            .find(|(_, t)| t.starts_with(prefix))
            .unwrap_or_else(|| panic!("missing {prefix:?} in {l0:?}"))
            .0
    };
    let x_alpha = find_x("alpha");
    let x_beta = find_x("beta");
    let x_gamma = find_x("gamma");
    // `alpha` chunk includes `"alpha"` + `" \u{200E} "` + extra; `beta` chunk
    // includes `"beta"` + `" "` + extra. Both gaps must get identical `extra`.
    let added_ab =
        (x_beta - x_alpha) - (face.width_in("alpha", size) + face.width_in(" \u{200E} ", size));
    let added_bg = (x_gamma - x_beta) - (face.width_in("beta", size) + face.width_in(" ", size));
    assert!(
        added_ab > 0.1 && (added_ab - added_bg).abs() < 1e-3 && (added_ab - 0.15).abs() < 2e-3,
        "interior LRM must split slack equally across 2 gaps: added_ab={added_ab} added_bg={added_bg} ({l0:?})"
    );
}

/// CodeRabbit finding (minor): explicit directional overrides (`RLO` U+202E /
/// `LRO` U+202D) must be carried across split pieces so a word that does not
/// contain the opening override control (e.g. `def` in `A \u{202E}abc def\u{202C} Z`)
/// retains RLO/LRO wrapping in both plain and run-styled emission.
#[test]
fn directional_override_preserved_across_split_pieces() {
    let width = 1.6;
    let text = "A \u{202E}abc def\u{202C} Z supercalifragilistic.";
    let expected_def = "\u{2067}\u{202E}def\u{202C}\u{2069}";
    let expected_abc = "\u{2067}\u{202E}abc\u{202C}\u{2069}";

    // 1. Plain LTR with embedded RLO override.
    let s = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg);
    let lines = lines_by_y(&svg);
    assert_eq!(lines.len(), 2, "expected 2 lines: {svg}");
    let l0 = &lines[0];
    let pos_def = l0
        .iter()
        .position(|(_, t)| t == expected_def)
        .unwrap_or_else(|| panic!("expected RLO-wrapped {expected_def:?} in {l0:?}"));
    let pos_abc = l0
        .iter()
        .position(|(_, t)| t == expected_abc)
        .unwrap_or_else(|| panic!("expected RLO-wrapped {expected_abc:?} in {l0:?}"));
    let pos_a = l0
        .iter()
        .position(|(_, t)| t.trim_end() == "A")
        .unwrap_or_else(|| panic!("missing A in {l0:?}"));
    let pos_z = l0
        .iter()
        .position(|(_, t)| t.trim_end() == "Z")
        .unwrap_or_else(|| panic!("missing Z in {l0:?}"));
    assert!(
        pos_a < pos_def && pos_def < pos_abc && pos_abc < pos_z,
        "visual order must be A, RLO(def), RLO(abc), Z: {l0:?}"
    );

    // 2. Run-styled LTR with underline under the same RLO override.
    let mut sr = justify_shape(
        2,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    sr.sheet.text_raw = Some(format!("<cp IX='0'/><cp IX='1'/>{text}"));
    if let Some(SheetChild::Section(sec)) = sr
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
    let (doc_r, page_r) = page_fixture(vec![sr]);
    let svg_r = render_page(&doc_r, &page_r).unwrap();
    assert_valid_svg(&svg_r);
    let rlines = lines_by_y(&svg_r);
    assert_eq!(rlines.len(), 2, "expected 2 run-styled lines: {svg_r}");
    let rl0 = &rlines[0];
    assert!(
        rl0.iter().any(|(_, t)| t == expected_def) && rl0.iter().any(|(_, t)| t == expected_abc),
        "run-styled emission must preserve RLO on split pieces def and abc: {rl0:?}"
    );

    // 3. RTL paragraph with embedded LRO override (`LRO` U+202D preserved on
    // split pieces `abc` and `def`).
    let rtl_lro_text = "\u{0633}\u{0644}\u{0627}\u{0645} \u{202D}abc def\u{202C} \u{0639}\u{0644}\u{06CC}\u{06A9}\u{0645} \u{06A9}\u{0648}\u{062A}\u{0627}\u{0647} \u{0627}\u{0633}\u{062A}.";
    let width_rtl = 1.6;
    let s_rtl = justify_shape(
        3,
        (width_rtl / 2.0, 1.0),
        (width_rtl, 1.2),
        rtl_lro_text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let (doc_rtl, page_rtl) = page_fixture(vec![s_rtl]);
    let svg_rtl = render_page(&doc_rtl, &page_rtl).unwrap();
    assert_valid_svg(&svg_rtl);
    assert!(
        svg_rtl.contains("\u{2066}\u{202D}abc\u{202C}\u{2069}")
            || svg_rtl.contains("\u{2066}\u{202D}def\u{202C}\u{2069}"),
        "RTL emission must preserve LRO on split Latin pieces: {svg_rtl}"
    );

    // 4. Leading paragraph mark + RLO (`"\u{202A} A \u{202E}abc def\u{202C} Z ..."`):
    // override table must use original-line coordinates so `def` at the tail
    // still receives `DirOverride::Rtl`.
    let lead_rlo_text = "\u{202A} A \u{202E}abc def\u{202C} Z supercalifragilistic.";
    let s_lead = justify_shape(
        4,
        (width / 2.0, 1.0),
        (width, 1.2),
        lead_rlo_text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let (doc_l, page_l) = page_fixture(vec![s_lead]);
    let svg_l = render_page(&doc_l, &page_l).unwrap();
    assert_valid_svg(&svg_l);
    assert!(
        svg_l.contains(expected_def) && svg_l.contains(expected_abc),
        "leading paragraph mark + RLO must preserve RLO on tail word def: {svg_l}"
    );

    // 5. Isolate inside RLO (`"A \u{202E}abc \u{2066}def ghi\u{2069} jkl\u{202C} Z ..."`):
    // `def`/`ghi` inside LRI..PDI must NOT inherit outer RLO, while `jkl` after
    // PDI must regain outer RLO.
    let iso_text = "A \u{202E}abc \u{2066}def ghi\u{2069} jkl\u{202C} Z supercalifragilistic.";
    let width_iso = 2.0;
    let s_iso = justify_shape(
        5,
        (width_iso / 2.0, 1.0),
        (width_iso, 1.2),
        iso_text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let (doc_i, page_i) = page_fixture(vec![s_iso]);
    let svg_i = render_page(&doc_i, &page_i).unwrap();
    assert_valid_svg(&svg_i);
    assert!(
        svg_i.contains("\u{2067}\u{202E}jkl\u{202C}\u{2069}"),
        "outer RLO must resume on jkl after PDI: {svg_i}"
    );
    assert!(
        !svg_i.contains("\u{2067}\u{202E}def") && !svg_i.contains("\u{2067}\u{202E}ghi"),
        "isolate LRI..PDI must suspend outer RLO on def/ghi: {svg_i}"
    );

    // 6. Overflow embeddings (62 RLE + RLO reaches level 125, extra RLE
    // overflows, PDF consumes overflow without popping valid RLO).
    let mut overflow_text = String::from("A ");
    for _ in 0..62 {
        overflow_text.push('\u{202B}');
    }
    overflow_text.push('\u{202E}');
    overflow_text.push('\u{202B}');
    overflow_text.push('\u{202C}');
    overflow_text.push_str("abc def\u{202C} Z supercalifragilistic.");
    let width_ov = 1.7;
    let s_ov = justify_shape(
        6,
        (width_ov / 2.0, 1.0),
        (width_ov, 1.2),
        &overflow_text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let (doc_o, page_o) = page_fixture(vec![s_ov]);
    let svg_o = render_page(&doc_o, &page_o).unwrap();
    assert_valid_svg(&svg_o);
    assert!(
        svg_o.contains(expected_def) && svg_o.contains(expected_abc),
        "overflow PDF must be consumed without popping valid level-125 RLO: {svg_o}"
    );

    // 7. Run-styled RLO split across styles inside one word (`d` regular, `ef`
    // bold): `ef` must be ordered visually LEFT of `d` (displaying `fed`, not
    // `dfe`).
    let mut s_split = justify_shape(
        7,
        (width / 2.0, 1.0),
        (width, 1.2),
        text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    s_split.sheet.text_raw = Some(
        "<cp IX='0'/>A \u{202E}abc d<cp IX='1'/>ef\u{202C}<cp IX='0'/> Z supercalifragilistic."
            .into(),
    );
    if let Some(SheetChild::Section(sec)) = s_split
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows.push(Row {
            ix: 1,
            cells: vec![("Style".into(), Cell::value("1"))], // bold
            ..Row::default()
        });
    }
    let (doc_sp, page_sp) = page_fixture(vec![s_split]);
    let svg_sp = render_page(&doc_sp, &page_sp).unwrap();
    assert_valid_svg(&svg_sp);
    let sp_lines = lines_by_y(&svg_sp);
    assert_eq!(sp_lines.len(), 2, "expected 2 lines: {svg_sp}");
    let sp0 = &sp_lines[0];
    let x_ef = sp0
        .iter()
        .find(|(_, t)| t == "\u{2067}\u{202E}ef\u{202C}\u{2069}")
        .unwrap_or_else(|| panic!("missing RLO bold chunk ef in {sp0:?}"))
        .0;
    let x_d = sp0
        .iter()
        .find(|(_, t)| t == "\u{2067}\u{202E}d\u{202C}\u{2069}")
        .unwrap_or_else(|| panic!("missing RLO regular chunk d in {sp0:?}"))
        .0;
    assert!(
        x_ef < x_d,
        "RLO split across styles must place ef left of d (fed, not dfe): x_ef={x_ef} x_d={x_d} ({sp0:?})"
    );

    // 8. RTL run-styled line with mixed LTR word + standalone terminal NBSP
    // (`"אב abc\u{00A0} ..."`) where stripping NBSP leaves an empty RTL item:
    // must still justify instead of rejecting on `rtl_visual_stretches("")`.
    let rtl_nbsp_mix = "\u{05D0}\u{05D1} abc\u{00A0} \u{05D2}\u{05D3} \u{05D4}\u{05D5}.";
    let width_rn = 0.9;
    let mut s_rn = justify_shape(
        8,
        (width_rn / 2.0, 1.0),
        (width_rn, 1.2),
        rtl_nbsp_mix,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let cut = rtl_nbsp_mix.find("abc").unwrap();
    s_rn.sheet.text_raw = Some(format!(
        "<cp IX='0'/>{}<cp IX='1'/>{}",
        &rtl_nbsp_mix[..cut],
        &rtl_nbsp_mix[cut..]
    ));
    if let Some(SheetChild::Section(sec)) = s_rn
        .sheet
        .children
        .iter_mut()
        .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Character"))
    {
        sec.rows.push(Row {
            ix: 1,
            cells: vec![("Color".into(), Cell::value("#cc0000"))],
            ..Row::default()
        });
    }
    let (doc_rn, page_rn) = page_fixture(vec![s_rn]);
    let svg_rn = render_page(&doc_rn, &page_rn).unwrap();
    assert_valid_svg(&svg_rn);
    let rn_lines = lines_by_y(&svg_rn);
    assert!(rn_lines.len() >= 2, "expected >=2 lines: {svg_rn}");
    let (x_ab, _) = rn_lines[0]
        .iter()
        .find(|(_, t)| strip_bidi_controls(t).trim() == "\u{05D0}\u{05D1}")
        .unwrap_or_else(|| panic!("missing אב on line 0: {:?}", rn_lines[0]));
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;
    let end_ab = x_ab + face.width_in("\u{05D0}\u{05D1}", size);
    assert!(
        (end_ab - (width_rn - 0.1)).abs() < 2e-3,
        "RTL mixed line with standalone hanging NBSP must justify flush to right_x {}: {:?}",
        width_rn - 0.1,
        rn_lines[0]
    );
}

/// CodeRabbit findings (minor): an FSI (`U+2068`) without a strong character
/// defaults to LTR per UAX #9 Rule X5c (even inside a deep RTL embedding, so
/// 61 RLE + FSI enters level 124 and RLO inside it reaches valid level 125),
/// and deeply nested FSI overflow runs resolve in linear time without
/// quadratic rescanning.
#[test]
fn fsi_without_strong_char_defaults_to_ltr_and_overflow_fsi_is_linear() {
    // 1. RTL line: 61 RLE (level 123) + FSI (no strong char before RLO ->
    // defaults to LTR level 124) + RLO (reaches valid level 125) + `12 34` +
    // PDF + PDI. Both `12` and `34` must keep RLO wrapping.
    let mut fsi_text = String::from("\u{05D0} ");
    for _ in 0..61 {
        fsi_text.push('\u{202B}');
    }
    fsi_text.push('\u{2068}');
    fsi_text.push('\u{202E}');
    fsi_text.push_str("12 34\u{202C}\u{2069} supercalifragilistic.");
    let width = 1.6;
    let s = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        &fsi_text,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg);
    assert!(
        svg.contains("\u{2067}\u{202E}34\u{202C}\u{2069}")
            && svg.contains("\u{2067}\u{202E}12\u{202C}\u{2069}"),
        "FSI without strong char must default to LTR (level 124) so inner RLO at 125 applies to 12 and 34: {svg}"
    );

    // 2. Deeply nested overflowing FSIs must finish cleanly without quadratic
    // rescanning.
    let n = 120usize;
    let mut deep = String::from("A ");
    for _ in 0..n {
        deep.push('\u{2068}');
    }
    deep.push_str("b c");
    for _ in 0..n {
        deep.push('\u{2069}');
    }
    deep.push_str(" supercalifragilistic.");
    let width_deep = 1.1;
    let s_deep = justify_shape(
        2,
        (width_deep / 2.0, 1.0),
        (width_deep, 1.2),
        &deep,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let (doc_d, page_d) = page_fixture(vec![s_deep]);
    let svg_d = render_page(&doc_d, &page_d).unwrap();
    assert_valid_svg(&svg_d);
    assert!(
        lines_by_y(&svg_d).len() >= 2,
        "deeply nested FSI line wraps and justifies: {svg_d}"
    );
}

/// CodeRabbit finding (minor): an interior blank sub-chunk (such as an
/// underlined `foo\u{00A0}bar` with a bold-only style change on the NBSP) must
/// preserve underline/strikethrough continuity when effective decoration
/// properties match on both sides, and still break when the NBSP is
/// undecorated — in both LTR and RTL run-styled layout.
#[test]
fn decorated_nbsp_subchunk_preserves_decoration_continuity() {
    let width = 1.6;

    // 1. LTR justified line (`"Alpha foo\u{00A0}bar"`, 2 pieces so it enters
    // `layout_runs_ltr`) with a bold-only style change on the interior NBSP
    // (style 0 = regular+underline, style 1 = bold+underline, style 2 = bold
    // without underline).
    let text_ltr = "Alpha foo\u{00A0}bar supercalifragilistic.";
    let render_ltr = |nbsp_style: &str| -> String {
        let mut s = justify_shape(
            1,
            (width / 2.0, 1.0),
            (width, 1.2),
            text_ltr,
            (0.1, 0.1),
            &[("HorzAlign", "3")],
        );
        s.sheet.text_raw = Some(format!(
            "<cp IX='0'/>Alpha foo<cp IX='{nbsp_style}'/>\u{00A0}<cp IX='0'/>bar<cp IX='2'/> supercalifragilistic."
        ));
        if let Some(SheetChild::Section(sec)) = s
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
            sec.rows.push(Row {
                ix: 2,
                cells: vec![("Style".into(), Cell::value("1"))],
                ..Row::default()
            });
        }
        let (doc, page) = page_fixture(vec![s]);
        let svg = render_page(&doc, &page).unwrap();
        assert_valid_svg(&svg);
        svg
    };
    let y0_lines = |svg: &str| -> Vec<(f64, f64)> {
        let y0 = tspans_of(svg)[0].1;
        svg.match_indices(r#"<line x1=""#)
            .filter_map(|(at, _)| {
                let c = &svg[at..];
                let x1: f64 = c.split(r#"x1=""#).nth(1)?.split('"').next()?.parse().ok()?;
                let y1: f64 = c.split(r#"y1=""#).nth(1)?.split('"').next()?.parse().ok()?;
                let x2: f64 = c.split(r#"x2=""#).nth(1)?.split('"').next()?.parse().ok()?;
                ((y1 - y0).abs() < 0.05).then_some((x1, x2))
            })
            .collect()
    };

    let svg_ltr_bridged = render_ltr("1");
    let ltr_bridged = y0_lines(&svg_ltr_bridged);
    assert_eq!(
        ltr_bridged.len(),
        1,
        "LTR bold-only NBSP inside underlined word must bridge into 1 line: {svg_ltr_bridged}"
    );
    assert!(
        (ltr_bridged[0].0 - 0.1).abs() < 2e-3 && (ltr_bridged[0].1 - (width - 0.1)).abs() < 2e-3,
        "LTR bridged underline spans full [0.1, {}]: {ltr_bridged:?}",
        width - 0.1
    );

    let svg_ltr_broken = render_ltr("2");
    let ltr_broken = y0_lines(&svg_ltr_broken);
    assert_eq!(
        ltr_broken.len(),
        2,
        "LTR undecorated NBSP inside underlined word must break underline into 2 segments: {svg_ltr_broken}"
    );

    // 2. RTL run-styled underlined line containing LTR `foo\u{00A0}bar` with
    // bold-only vs undecorated style on NBSP.
    let text_rtl = "\u{05D0}\u{05D1} foo\u{00A0}bar \u{05D2}\u{05D3} \u{05D4}\u{05D5}.";
    let width_rtl = 1.15;
    let render_rtl = |nbsp_style: &str| -> String {
        let mut s = justify_shape(
            2,
            (width_rtl / 2.0, 1.0),
            (width_rtl, 1.2),
            text_rtl,
            (0.1, 0.1),
            &[("HorzAlign", "3")],
        );
        let start = text_rtl.find("foo").unwrap();
        let end = start + "foo\u{00A0}bar".len();
        s.sheet.text_raw = Some(format!(
            "<cp IX='0'/>{}<cp IX='0'/>foo<cp IX='{nbsp_style}'/>\u{00A0}<cp IX='0'/>bar<cp IX='0'/>{}",
            &text_rtl[..start],
            &text_rtl[end..]
        ));
        if let Some(SheetChild::Section(sec)) = s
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
            sec.rows.push(Row {
                ix: 2,
                cells: vec![("Style".into(), Cell::value("1"))],
                ..Row::default()
            });
        }
        let (doc, page) = page_fixture(vec![s]);
        let svg = render_page(&doc, &page).unwrap();
        assert_valid_svg(&svg);
        svg
    };

    let svg_rtl_bridged = render_rtl("1");
    let rtl_y0 = tspans_of(&svg_rtl_bridged)[0].1;
    let rtl_bridged: Vec<(f64, f64)> = svg_rtl_bridged
        .match_indices(r#"<line x1=""#)
        .filter_map(|(at, _)| {
            let c = &svg_rtl_bridged[at..];
            let x1: f64 = c.split(r#"x1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let y1: f64 = c.split(r#"y1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let x2: f64 = c.split(r#"x2=""#).nth(1)?.split('"').next()?.parse().ok()?;
            ((y1 - rtl_y0).abs() < 0.05).then_some((x1, x2))
        })
        .collect();
    assert_eq!(
        rtl_bridged.len(),
        1,
        "RTL bold-only NBSP inside underlined piece must bridge into 1 line: {svg_rtl_bridged}"
    );

    let svg_rtl_broken = render_rtl("2");
    let rtl_broken: Vec<(f64, f64)> = svg_rtl_broken
        .match_indices(r#"<line x1=""#)
        .filter_map(|(at, _)| {
            let c = &svg_rtl_broken[at..];
            let x1: f64 = c.split(r#"x1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let y1: f64 = c.split(r#"y1=""#).nth(1)?.split('"').next()?.parse().ok()?;
            let x2: f64 = c.split(r#"x2=""#).nth(1)?.split('"').next()?.parse().ok()?;
            ((y1 - rtl_y0).abs() < 0.05).then_some((x1, x2))
        })
        .collect();
    assert_eq!(
        rtl_broken.len(),
        2,
        "RTL undecorated NBSP inside underlined piece must break underline into 2 segments: {svg_rtl_broken}"
    );
}
