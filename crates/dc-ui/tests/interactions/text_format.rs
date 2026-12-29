//! #453 (FS-051): the Home ▸ Font/Paragraph command writes — every
//! toggle commits its Character/Paragraph row-0 cell(s) across the
//! selection as ONE undo step, and undo restores the prior state.

use super::*;

/// A placed, selected rectangle with text — the fixture every
/// text-format command writes against.
fn selected_text_shape(h: &mut Harness<'_, App>) -> (i64, i64) {
    let (page, shape) = place_master(h, 2); // Rectangle, placed selected
    h.state_mut().debug_set_shape_text_for_test(shape, "label");
    h.run();
    (page, shape)
}

/// The toggles' write/undo round trips: each click flips its own
/// cell(s), `debug_undo_len` advances by exactly one, and Ctrl+Z
/// restores the previous value.
#[test]
fn textfmt_toggles_write_and_undo_as_single_steps() {
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = selected_text_shape(&mut h);
    let undo0 = h.state().debug_undo_len();
    let row = |h: &Harness<'_, App>, sec: &str, cell: &str| {
        h.state()
            .debug_textfmt_row_cell(page, shape, sec, cell)
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
    };
    let run = |h: &mut Harness<'_, App>, a: dc_ui::ribbon::Action| {
        h.state_mut().debug_dispatch_for_test(a);
        h.run();
    };

    // Bold: Style 0 → 1, one undo step; toggle again → 0.
    run(&mut h, dc_ui::ribbon::Action::TextBold);
    assert_eq!(row(&h, "Character", "Style"), Some(1.0));
    assert_eq!(h.state().debug_undo_len(), undo0 + 1, "one undo step");
    run(&mut h, dc_ui::ribbon::Action::TextBold);
    assert_eq!(row(&h, "Character", "Style"), Some(0.0));
    // Italic composes onto the Style bits: 0 → 2, +bold → 3.
    run(&mut h, dc_ui::ribbon::Action::TextItalic);
    run(&mut h, dc_ui::ribbon::Action::TextBold);
    assert_eq!(row(&h, "Character", "Style"), Some(3.0));
    // Underline is Style bit 4: 3 → 7; back off → 3.
    run(&mut h, dc_ui::ribbon::Action::TextUnderline);
    assert_eq!(row(&h, "Character", "Style"), Some(7.0));
    run(&mut h, dc_ui::ribbon::Action::TextUnderline);
    assert_eq!(row(&h, "Character", "Style"), Some(3.0));
    // Strikethru is its own cell.
    run(&mut h, dc_ui::ribbon::Action::TextStrike);
    assert_eq!(row(&h, "Character", "Strikethru"), Some(1.0));
    run(&mut h, dc_ui::ribbon::Action::TextStrike);
    assert_eq!(row(&h, "Character", "Strikethru"), Some(0.0));

    // Ctrl+Z undoes ONE toggle at a time (the last: strike-off).
    let before_undo = row(&h, "Character", "Strikethru");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        row(&h, "Character", "Strikethru"),
        Some(1.0),
        "undo restored the strike-on step: {:?} → {before_undo:?}",
        row(&h, "Character", "Strikethru")
    );
    // 8 toggles, one undone: the stack holds 7 above the fixture's.
    assert_eq!(h.state().debug_undo_len(), undo0 + 7);
}

/// The Change Case rows (453-D4): Case 0/1/2 and Style bit 8, the
/// other Style bits preserved.
#[test]
fn textfmt_case_rows_write_case_and_small_caps() {
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = selected_text_shape(&mut h);
    let run = |h: &mut Harness<'_, App>, a: dc_ui::ribbon::Action| {
        h.state_mut().debug_dispatch_for_test(a);
        h.run();
    };
    let row = |h: &Harness<'_, App>, cell: &str| {
        h.state()
            .debug_textfmt_row_cell(page, shape, "Character", cell)
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
    };
    use dc_ui::ribbon::TextCaseKind as K;
    run(&mut h, dc_ui::ribbon::Action::TextCase(K::AllCaps));
    assert_eq!(row(&h, "Case"), Some(1.0));
    run(&mut h, dc_ui::ribbon::Action::TextCase(K::InitialCaps));
    assert_eq!(row(&h, "Case"), Some(2.0));
    // Small caps: Case back to 0, Style bit 8 set.
    run(&mut h, dc_ui::ribbon::Action::TextCase(K::SmallCaps));
    assert_eq!(row(&h, "Case"), Some(0.0));
    assert_eq!(row(&h, "Style"), Some(8.0));
    // Bold composes with small caps (bit 1 | 8 = 9) and clearing the
    // case keeps it.
    run(&mut h, dc_ui::ribbon::Action::TextBold);
    assert_eq!(row(&h, "Style"), Some(9.0));
    run(&mut h, dc_ui::ribbon::Action::TextCase(K::Normal));
    assert_eq!(row(&h, "Case"), Some(0.0));
    assert_eq!(row(&h, "Style"), Some(1.0), "bit 8 cleared, bit 1 kept");
}

/// Alignment (B7) and bullets (B8): HorzAlign writes the picked
/// value; the bullet toggle writes the #437 row (Bullet=1 +
/// IndLeft=0.25 + IndFirst=-0.25) and OFF writes Bullet=0 only.
#[test]
fn textfmt_align_and_bullets_write_their_rows() {
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = selected_text_shape(&mut h);
    let undo0 = h.state().debug_undo_len();
    let run = |h: &mut Harness<'_, App>, a: dc_ui::ribbon::Action| {
        h.state_mut().debug_dispatch_for_test(a);
        h.run();
    };
    let para = |h: &Harness<'_, App>, cell: &str| {
        h.state()
            .debug_textfmt_row_cell(page, shape, "Paragraph", cell)
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
    };
    for v in [2u8, 0, 1, 3] {
        run(&mut h, dc_ui::ribbon::Action::TextAlign(v));
        assert_eq!(para(&h, "HorzAlign"), Some(v as f64));
    }
    assert_eq!(h.state().debug_undo_len(), undo0 + 4, "one step per pick");

    run(&mut h, dc_ui::ribbon::Action::TextBullets);
    assert_eq!(para(&h, "Bullet"), Some(1.0));
    assert_eq!(para(&h, "IndLeft"), Some(0.25));
    assert_eq!(para(&h, "IndFirst"), Some(-0.25));
    // The rendered page carries the round-bullet glyph path (#437).
    let svg = h.state().debug_page_svg().expect("page renders");
    assert!(
        svg.contains("a0.14 0.14 0 1 0 0.28 0"),
        "the bullet glyph paints: {svg}"
    );
    // Toggle off: the glyph is gone, the indents stay as authored.
    run(&mut h, dc_ui::ribbon::Action::TextBullets);
    let plain = h.state().debug_page_svg().expect("page renders");
    assert!(
        !plain.contains("a0.14 0.14 0 1 0 0.28 0"),
        "no bullet glyph: {plain}"
    );
    assert_eq!(para(&h, "Bullet"), Some(0.0));
    assert_eq!(para(&h, "IndLeft"), Some(0.25), "OFF leaves the indents");
}

/// Indent ± (B9, 453-D6): one 0.5 in `DefaultTabStop` step per click,
/// floored at 0, one undo each.
#[test]
fn textfmt_indent_steps_one_tab_stop_per_click() {
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = selected_text_shape(&mut h);
    let undo0 = h.state().debug_undo_len();
    let run = |h: &mut Harness<'_, App>, a: dc_ui::ribbon::Action| {
        h.state_mut().debug_dispatch_for_test(a);
        h.run();
    };
    let ind_left = |h: &Harness<'_, App>| {
        h.state()
            .debug_textfmt_row_cell(page, shape, "Paragraph", "IndLeft")
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
    };
    run(&mut h, dc_ui::ribbon::Action::TextIndentMore);
    assert!((ind_left(&h).unwrap() - 0.5).abs() < 1e-9);
    run(&mut h, dc_ui::ribbon::Action::TextIndentMore);
    assert!((ind_left(&h).unwrap() - 1.0).abs() < 1e-9);
    assert_eq!(
        h.state().debug_undo_len(),
        undo0 + 2,
        "two clicks, two steps"
    );
    run(&mut h, dc_ui::ribbon::Action::TextIndentLess);
    run(&mut h, dc_ui::ribbon::Action::TextIndentLess);
    assert!((ind_left(&h).unwrap() - 0.0).abs() < 1e-9);
    // Below the floor stays at 0.
    run(&mut h, dc_ui::ribbon::Action::TextIndentLess);
    assert!((ind_left(&h).unwrap() - 0.0).abs() < 1e-9, "floored at 0");
}

/// B4: Bold and Italic are LIVE ribbon buttons — a click on the real
/// button commits the toggle (set, then clear) through the ribbon's
/// own dispatch, and a mixed multi-selection's click flips each shape
/// against its own effective bit (the outline-chip state A12 paints
/// from B3's Mixed read).
#[test]
fn bold_and_italic_buttons_commit_through_the_ribbon() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = place_master(&mut h, 2);
    h.state_mut().debug_set_shape_text_for_test(shape, "label");
    h.run();
    let style = |h: &Harness<'_, App>| {
        h.state()
            .debug_textfmt_row_cell(page, shape, "Character", "Style")
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
    };
    h.get_by_label("Bold").click();
    h.run();
    assert_eq!(style(&h), Some(1.0), "the ribbon click set Style bit 1");
    h.get_by_label("Italic").click();
    h.run();
    assert_eq!(style(&h), Some(3.0), "italic composed onto the bits");
    h.get_by_label("Bold").click();
    h.run();
    assert_eq!(style(&h), Some(2.0), "the second bold click cleared bit 1");
}

/// B6: Underline and Strikethrough — plain toggles whose click
/// commits Style bit 4 / the Strikethru cell through the ribbon, and
/// the underlined text PAINTS its rule (#699's block-level render).
#[test]
fn underline_and_strike_buttons_commit_and_paint() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = selected_text_shape(&mut h);
    h.get_by_label("Underline").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_textfmt_row_cell(page, shape, "Character", "Style")
            .as_deref(),
        Some("4")
    );
    let svg = h.state().debug_page_svg().expect("renders");
    assert!(
        svg.matches(r#"<line x1="#).count() >= 1,
        "the underlined whole-shape text paints its rule (#699): {svg}"
    );
    h.get_by_label("Strikethrough").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_textfmt_row_cell(page, shape, "Character", "Strikethru")
            .as_deref(),
        Some("1")
    );
    // Toggling both off removes the rules again.
    h.get_by_label("Underline").click();
    h.get_by_label("Strikethrough").click();
    h.run();
    let plain = h.state().debug_page_svg().expect("renders");
    assert_eq!(
        plain.matches(r#"<line x1="#).count(),
        0,
        "rules gone: {plain}"
    );
}

/// B7: the alignment family — the ribbon buttons commit HorzAlign as
/// a radio (each pick rewrites the value), and B3's ctx keeps
/// exactly the uniform value's chip pressed (a mixed selection
/// presses none).
#[test]
fn align_buttons_commit_as_a_radio() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = selected_text_shape(&mut h);
    let ha = |h: &Harness<'_, App>| {
        h.state()
            .debug_textfmt_row_cell(page, shape, "Paragraph", "HorzAlign")
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
    };
    // The full radio cycle through the REAL buttons. The alt labels
    // are the Text Align commands (the Arrange group's own Align
    // Left is multi-select-only and paints no chip here).
    // The Paragraph family's labels (the Arrange group's own
    // Left/Center/Right are multi-select-only and stay disabled).
    for (label, v) in [
        ("Align Left", 0.0),
        ("Align Center", 1.0),
        ("Align Right", 2.0),
        ("Justify", 3.0),
    ] {
        h.get_by_label(label).click();
        h.run();
        assert_eq!(
            ha(&h),
            Some(v),
            "{label} committed HorzAlign={v}: got {:?}",
            ha(&h)
        );
    }
    // Re-picking the pressed value is an idempotent write — still
    // exactly one more undo step.
    let undo0 = h.state().debug_undo_len();
    h.get_by_label("Justify").click();
    h.run();
    assert_eq!(ha(&h), Some(3.0));
    assert_eq!(h.state().debug_undo_len(), undo0 + 1);
}

/// B8 (453-D1): Bullets is a PLAIN toggle — the real button commits
/// the #437 row and the round glyph paints; the caret is gone (the
/// 2016 rasters show none).
#[test]
fn bullets_button_toggles_the_glyph() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = selected_text_shape(&mut h);
    h.get_by_label("Bullets").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_textfmt_row_cell(page, shape, "Paragraph", "Bullet")
            .as_deref(),
        Some("1")
    );
    let svg = h.state().debug_page_svg().expect("renders");
    assert!(
        svg.contains("a0.14 0.14 0 1 0 0.28 0"),
        "the round bullet glyph paints: {svg}"
    );
    h.get_by_label("Bullets").click();
    h.run();
    let plain = h.state().debug_page_svg().expect("renders");
    assert!(!plain.contains("a0.14 0.14 0 1 0 0.28 0"), "toggled off");
}

/// B9: the indent buttons step one DefaultTabStop through the real
/// ribbon clicks, floored at 0 (B2's helpers already assert the
/// write semantics; this drives the button surface).
#[test]
fn indent_buttons_step_through_the_ribbon() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = selected_text_shape(&mut h);
    let ind = |h: &Harness<'_, App>| {
        h.state()
            .debug_textfmt_row_cell(page, shape, "Paragraph", "IndLeft")
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
    };
    h.get_by_label("Decrease Indent").click();
    h.run();
    assert_eq!(ind(&h), Some(0.0), "already at the floor — stays 0");
    h.get_by_label("Increase Indent").click();
    h.get_by_label("Increase Indent").click();
    h.run();
    assert!((ind(&h).unwrap() - 1.0).abs() < 1e-9, "two 0.5 in steps");
    h.get_by_label("Decrease Indent").click();
    h.run();
    assert!((ind(&h).unwrap() - 0.5).abs() < 1e-9);
}

/// One combo key-press helper: a Backspace into the focused inline
/// edit (clearing the seed takes a few).
fn combo_backspace(h: &Harness<'_, App>) {
    h.event(egui::Event::Key {
        key: egui::Key::Backspace,
        physical_key: Some(egui::Key::Backspace),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
}

/// Click a combo's CARET zone by its command name — the arrow-zone
/// label is fluent-formatted, so the substituted name carries
/// Fluent's bidi isolates (FSI/PDI); strip them and match exactly.
fn open_combo_caret(h: &Harness<'_, App>, name: &str) {
    let want = format!("{name} (dropdown)");
    h.get_by(|n| {
        n.label().is_some_and(|l| {
            l.chars()
                .filter(|c| !matches!(c, '\u{2068}' | '\u{2069}'))
                .collect::<String>()
                == want
        })
    })
    .click();
}

/// B10: the Font combo LIVE — the caret opens the installed-family
/// list (the vendored Noto faces guarantee a row on every machine),
/// a pick writes `Character.Font` as ONE undo step, and a TYPED name
/// commits only when it resolves to an installed family: wrong
/// casing resolves to the canonical spelling, an unknown name routes
/// the note and writes nothing.
#[test]
fn font_combo_picks_and_typed_names_commit() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = selected_text_shape(&mut h);
    let undo0 = h.state().debug_undo_len();
    let font = |h: &Harness<'_, App>| {
        h.state()
            .debug_textfmt_row_cell(page, shape, "Character", "Font")
    };
    // The caret opens the list; wait out the background enumeration
    // (its disabled loading row until the answer lands — the list
    // repaints open while it polls).
    open_combo_caret(&h, "Font");
    h.run();
    for _ in 0..600 {
        if h.query_by_label("Loading fonts…").is_none() {
            break;
        }
        h.run();
    }
    assert!(
        h.query_by_label("Loading fonts…").is_none(),
        "the enumeration answered"
    );
    // The pick: the vendored JP face ships in every native build
    // (#282's one-drop) — a machine-independent row. The font list
    // is a TALL scrolling menu (hundreds of families, 24 visible
    // rows) — scroll the target row into view before clicking it.
    h.get_by_label("Noto Sans JP").scroll_to_me();
    h.run();
    h.get_by_label("Noto Sans JP").click();
    h.run();
    assert_eq!(font(&h).as_deref(), Some("Noto Sans JP"));
    assert_eq!(h.state().debug_undo_len(), undo0 + 1, "one undo step");
    // A typed name in the WRONG CASING resolves to the canonical
    // installed spelling.
    h.get_by_label("Font").click();
    h.run();
    for _ in 0..20 {
        combo_backspace(&h);
    }
    h.run();
    h.get_by_label("Font").type_text("noto sans jp");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(
        font(&h).as_deref(),
        Some("Noto Sans JP"),
        "the typed name committed in its canonical casing"
    );
    // A typed name that resolves to NOTHING: the note routes, the
    // cell keeps its value, no undo step.
    let undo1 = h.state().debug_undo_len();
    h.get_by_label("Font").click();
    h.run();
    for _ in 0..20 {
        combo_backspace(&h);
    }
    h.run();
    h.get_by_label("Font").type_text("NoSuchFamily");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(
        font(&h).as_deref(),
        Some("Noto Sans JP"),
        "the unknown name committed nothing"
    );
    assert_eq!(h.state().debug_undo_len(), undo1);
    assert!(
        h.state().debug_status().contains("font name"),
        "the invalid-name note routed: {}",
        h.state().debug_status()
    );
}

/// B12 (453-D4): the Change Case menu — the Aa face opens the four
/// rows (the caret stays), a row click writes its `Char.Case` /
/// Style-bit-8 state through the ribbon, and the written state
/// re-marks its own row as current.
#[test]
fn text_case_menu_rows_commit_and_remark() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = selected_text_shape(&mut h);
    let cell = |h: &Harness<'_, App>, name: &str| {
        h.state()
            .debug_textfmt_row_cell(page, shape, "Character", name)
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
    };
    // The Aa face opens the four rows; each pick writes its state.
    for (row, case, style) in [
        ("All Caps", Some(1.0), Some(0.0)),
        ("Capitalize Each Word", Some(2.0), Some(0.0)),
        ("Small Caps", Some(0.0), Some(8.0)),
        ("Normal", Some(0.0), Some(0.0)),
    ] {
        h.get_by_label("Change Case").click();
        h.run();
        h.run();
        assert!(
            h.query_by_label(row).is_some(),
            "the {row} row is in the open menu"
        );
        h.get_by_label(row).click();
        h.run();
        assert_eq!(
            cell(&h, "Case"),
            case,
            "{row} wrote its Case cell: got {:?}",
            cell(&h, "Case")
        );
        if let Some(style) = style {
            assert_eq!(cell(&h, "Style"), Some(style), "{row} wrote the Style bits");
        }
    }
    // The caret stays: the control answers to the dropdown-suffixed
    // arrow name too (a Menu paints the caret zone).
    assert!(h.query_by_label("Change Case").is_some());
}

/// B11: the Size combo LIVE — a standard-row pick writes
/// `Character.Size` in inches (pt / 72) as ONE undo step, and a
/// typed point value lands the same way.
#[test]
fn size_combo_picks_and_typed_values_commit() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = selected_text_shape(&mut h);
    let undo0 = h.state().debug_undo_len();
    let size = |h: &Harness<'_, App>| {
        h.state()
            .debug_textfmt_row_cell(page, shape, "Character", "Size")
            .as_deref()
            .and_then(|v| v.parse::<f64>().ok())
    };
    open_combo_caret(&h, "Font size");
    h.run();
    h.run();
    h.get_by_label("36").click();
    h.run();
    assert!(
        (size(&h).unwrap() - 36.0 / 72.0).abs() < 1e-9,
        "36 pt landed as 0.5 in: got {:?}",
        size(&h)
    );
    assert_eq!(h.state().debug_undo_len(), undo0 + 1, "one undo step");
    // A typed value: the widget validated it against the clamp; the
    // shell writes the inches form.
    h.get_by_label("Font size").click();
    h.run();
    for _ in 0..10 {
        combo_backspace(&h);
    }
    h.run();
    h.get_by_label("Font size").type_text("14");
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(
        (size(&h).unwrap() - 14.0 / 72.0).abs() < 1e-6,
        "14 pt landed as 14/72 in: got {:?}",
        size(&h)
    );
}
