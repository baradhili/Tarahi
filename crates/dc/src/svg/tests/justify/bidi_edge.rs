//! Regression tests for UAX #9 isolate nesting, split separator gaps across
//! PDI boundaries, and decorated hanging NBSP bridging in LTR+RTL mixed lines (#701).
use super::*;

/// CodeRabbit findings (minor):
/// 1. Mixed isolate nesting (`LRI FSI א LRO 12 34 PDF PDI a PDI` after 61 RLEs)
///    must track all isolate types on one ordered stack so the first PDI closes
///    the FSI (resolved RTL from `א` → level 123) rather than decrementing LRI
///    and letting the outer `a` flip the FSI to LTR (which would push LRO to
///    overflow level 126).
/// 2. Nested FSI strong characters must NOT leak into enclosing FSIs (UAX #9
///    Rule X5c), and nested FSI+LRM sequences must resolve in O(n) time.
#[test]
fn mixed_isolate_nesting_resolves_inner_fsi_only_from_own_scope() {
    // 1. 60 RLE (level 121) + LRI (level 122) + FSI (`א 12 34`, resolves RTL
    // level 123) + PDI + `a` + PDI. An ordered isolate stack closes FSI on the
    // first PDI so `12 34` stay at RTL level 123 (`34` left of `12`) and the
    // outer `a` (inside LRI, level 122) cannot flip FSI to LTR.
    let mut mixed = String::from("\u{05D0} ");
    for _ in 0..60 {
        mixed.push('\u{202B}');
    }
    mixed.push('\u{2066}'); // LRI (level 122)
    mixed.push('\u{2068}'); // FSI (א → RTL level 123)
    mixed.push('\u{05D0}');
    mixed.push_str(" 12 34\u{2069} a\u{2069} supercalifragilistic.");
    let width = 1.6;
    let s = justify_shape(
        1,
        (width / 2.0, 1.0),
        (width, 1.2),
        &mixed,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let (doc, page) = page_fixture(vec![s]);
    let svg = render_page(&doc, &page).unwrap();
    assert_valid_svg(&svg);
    let lines = lines_by_y(&svg);
    assert!(lines.len() >= 2, "expected >=2 wrapped lines: {svg}");
    let l0 = &lines[0];
    let x_12 = l0
        .iter()
        .find(|(_, t)| strip_bidi_controls(t).trim() == "12")
        .unwrap_or_else(|| panic!("missing 12 on line 0: {l0:?}"))
        .0;
    let x_34 = l0
        .iter()
        .find(|(_, t)| strip_bidi_controls(t).trim() == "34")
        .unwrap_or_else(|| panic!("missing 34 on line 0: {l0:?}"))
        .0;
    assert!(
        x_34 < x_12,
        "ordered isolate stack must close FSI on first PDI so FSI stays RTL (level 123) and reverses 34 left of 12: {l0:?}"
    );

    // 2. Nested FSI exclusion (UAX #9 Rule X5c): outer FSI must ignore `א`
    // inside inner FSI and resolve LTR from `b` / `c` after inner PDI.
    let nested = "\u{2068}\u{2068}\u{05D0} 12\u{2069} b c\u{2069} supercalifragilistic.";
    let s_nest = justify_shape(
        2,
        (width / 2.0, 1.0),
        (width, 1.2),
        nested,
        (0.1, 0.1),
        &[("HorzAlign", "3")],
    );
    let (doc_n, page_n) = page_fixture(vec![s_nest]);
    let svg_n = render_page(&doc_n, &page_n).unwrap();
    assert_valid_svg(&svg_n);
    let nlines = lines_by_y(&svg_n);
    assert!(nlines.len() >= 2, "expected >=2 lines: {svg_n}");
    // Inner FSI is RTL (reversing א 12 to 12 א), outer FSI is LTR (so b and c
    // stay left-to-right to the right of the inner isolate).
    let x_inner = nlines[0]
        .iter()
        .find(|(_, t)| t.contains('\u{05D0}'))
        .unwrap_or_else(|| panic!("missing inner FSI chunk: {:?}", nlines[0]))
        .0;
    let x_b = nlines[0]
        .iter()
        .find(|(_, t)| t.starts_with("b"))
        .unwrap_or_else(|| panic!("missing outer b chunk: {:?}", nlines[0]))
        .0;
    let x_c = nlines[0]
        .iter()
        .find(|(_, t)| t.starts_with("c"))
        .unwrap_or_else(|| panic!("missing outer c chunk: {:?}", nlines[0]))
        .0;
    assert!(
        x_inner < x_b && x_b < x_c,
        "outer FSI must stay LTR despite Hebrew inside nested FSI: {:?}",
        nlines[0]
    );
}

/// CodeRabbit finding (minor): in an underlined LTR line containing an RTL
/// phrase with a terminal hanging NBSP (`"A אב\u{00A0}גד B ..."`), the RTL
/// branch inside `layout_runs_ltr` must also run the blank-sub-chunk bridging
/// pass so a bold-only NBSP preserves one continuous underline while an
/// undecorated NBSP breaks cleanly.
#[test]
fn ltr_line_with_rtl_phrase_and_decorated_hanging_nbsp_bridges() {
    let width = 1.8;
    let left_x = 0.1;
    let right_x = width - 0.1;
    let text = "A \u{05D0}\u{05D1}\u{00A0}\u{05D2}\u{05D3} B supercalifragilistic.";
    let render_case = |nbsp_style: &str| -> String {
        let mut s = justify_shape(
            1,
            (width / 2.0, 1.0),
            (width, 1.2),
            text,
            (0.1, 0.1),
            &[("HorzAlign", "3")],
        );
        let split = text.find('\u{00A0}').unwrap();
        let after = split + '\u{00A0}'.len_utf8();
        s.sheet.text_raw = Some(format!(
            "<cp IX='0'/>{}<cp IX='{nbsp_style}'/>\u{00A0}<cp IX='0'/>{}",
            &text[..split],
            &text[after..]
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

    let svg_bridged = render_case("1");
    let bridged = y0_lines(&svg_bridged);
    assert_eq!(
        bridged.len(),
        1,
        "RTL hanging NBSP with bold-only style change must keep 1 bridged underline: {svg_bridged}"
    );
    assert!(
        (bridged[0].0 - left_x).abs() < 2e-3 && (bridged[0].1 - right_x).abs() < 2e-3,
        "bridged underline spans full [{left_x}, {right_x}]: {bridged:?}"
    );

    let svg_broken = render_case("2");
    let broken = y0_lines(&svg_broken);
    assert_eq!(
        broken.len(),
        2,
        "undecorated RTL hanging NBSP must break underline into 2 segments: {svg_broken}"
    );
}

/// CodeRabbit finding (minor): when a non-empty separator gap crosses a PDI
/// boundary (`"A \u{2067}אב \u{2069} B ..."`), splitting the gap at its
/// resolved level change keeps the inner RTL space to the visual LEFT of `אב`
/// and the outer LTR space + single stretch allocation to the visual RIGHT of
/// `אב` before `B`, with exactly one `extra` per original logical gap.
#[test]
fn split_gap_across_pdi_preserves_one_stretch_per_logical_gap() {
    let width = 1.6;
    let left_x = 0.1;
    let right_x = width - 0.1;
    let text = "A \u{2067}\u{05D0}\u{05D1} \u{2069} B supercalifragilistic.";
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
    assert_eq!(lines.len(), 2, "expected 2 wrapped lines: {svg}");
    let l0 = &lines[0];
    let pos_a = l0
        .iter()
        .position(|(_, t)| t.starts_with("A"))
        .unwrap_or_else(|| panic!("missing A in {l0:?}"));
    let pos_inner_sp = l0
        .iter()
        .position(|(_, t)| t == "\u{2067} \u{200F}\u{2069}")
        .unwrap_or_else(|| panic!("missing isolated inner RTL space left of אב in {l0:?}"));
    let pos_ab = l0
        .iter()
        .position(|(_, t)| t == "\u{2067}\u{05D0}\u{05D1}\u{2069}")
        .unwrap_or_else(|| panic!("missing אב in {l0:?}"));
    let pos_outer_sp = l0
        .iter()
        .position(|(_, t)| *t == "\u{2069} ")
        .unwrap_or_else(|| panic!("missing outer LTR space after PDI right of אב in {l0:?}"));
    let pos_b = l0
        .iter()
        .position(|(_, t)| t.trim_end() == "B")
        .unwrap_or_else(|| panic!("missing B in {l0:?}"));
    assert!(
        pos_a < pos_inner_sp && pos_inner_sp < pos_ab && pos_ab < pos_outer_sp && pos_outer_sp < pos_b,
        "split PDI gap must place inner RTL space left of אב and outer space right of אב before B: {l0:?}"
    );
    let face = crate::textmetrics::resolve(Some("Carlito"), false, false);
    let size = 0.13889;
    let end_b = l0[pos_b].0 + face.width_in("B", size);
    assert!(
        (end_b - right_x).abs() < 2e-3,
        "B must land flush at right_x {right_x} with exactly 2 stretch allocations: got {end_b} ({l0:?})"
    );
    // Confirm the inner RTL space received NO independent stretch allocation
    // (only gap 0 and gap 1's final outer-space segment received `extra`):
    // natural width of gap 0 + gap 1 = 3 spaces, total slack = 1.4 - natural_w,
    // so gap 1's outer segment advance + extra must equal sp_w + (target_w - natural_w)/2.
    let natural_w = face.width_in("A", size)
        + face.width_in(" ", size)
        + face.width_in("\u{05D0}\u{05D1}", size)
        + face.width_in(" ", size)
        + face.width_in(" ", size)
        + face.width_in("B", size);
    let expected_extra = ((right_x - left_x) - natural_w) / 2.0;
    let sp_w = face.width_in(" ", size);
    let outer_gap_advance = l0[pos_b].0 - l0[pos_outer_sp].0;
    assert!(
        (outer_gap_advance - (sp_w + expected_extra)).abs() < 2e-3,
        "outer split-gap segment must carry exactly one logical gap stretch ({expected_extra}): got {} ({l0:?})",
        outer_gap_advance - sp_w
    );
    let _ = pos_ab;
    let x_ab = l0[pos_ab].0;
    assert!(
        x_ab > left_x && (x_ab + face.width_in("\u{05D0}\u{05D1}", size)) < l0[pos_outer_sp].0,
        "אב sits cleanly between inner RTL space and outer LTR space: {l0:?}"
    );
}
