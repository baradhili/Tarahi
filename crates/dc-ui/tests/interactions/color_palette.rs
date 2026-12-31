//! #454 (DS-025): the colour palette — the More Colors… picker's
//! literal commit rides the palette entry (one undo step, feeds
//! Recent), and the palette's own popup flow rides its window (C10).

use super::*;

/// The More Colors… picker (C9): a hex entry commits a LITERAL cell
/// through apply_palette_pick — the `V`-only write — as ONE undo
/// step, and undo restores the picker's baseline. The placed
/// rectangle's fill is the palette index `1` (white), which is the
/// baseline the undo returns to.
#[test]
fn more_colors_commits_a_literal_through_the_entry() {
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = place_master(&mut h, 2); // Rectangle, placed selected
    h.run();
    let undo0 = h.state().debug_undo_len();
    h.state_mut().debug_open_more_colors_for_test(page, shape);
    h.run();
    h.run();

    // Type a hex into the entry; the OK button commits it.
    use egui_kittest::kittest::Queryable;
    h.get_by_label("Hex").click();
    h.run();
    h.get_by_label("Hex").type_text("#00B050");
    h.run();
    h.get_by_label("OK").click();
    h.run();
    let cell = h.state().debug_cell(page, shape, "FillForegnd");
    assert_eq!(
        cell.as_ref().map(|(v, _)| v.as_str()),
        Some("#00B050"),
        "the picker's literal lands as the V-only write"
    );
    let f = cell.map(|(_, f)| f).unwrap_or_default();
    assert!(
        f.is_empty(),
        "a literal carries no formula (the merged cell keeps the master's empty F)"
    );
    assert_eq!(h.state().debug_undo_len(), undo0 + 1, "one undo step");
    // Ctrl+Z restores the placed shape's white (index 1).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_cell(page, shape, "FillForegnd").map(|(v, _)| v),
        Some("1".to_string()),
        "undo restores the placed master's fill"
    );
}

/// The ribbon Fill button's palette flow (C10): the click opens the
/// sectioned popup below the button; a Standard pick commits the
/// V-only cell and CLOSES the popup; the theme-grid pick commits the
/// THEMEVAL formula pair; No Fill writes the pane's none cell; Esc
/// closes without committing.
#[test]
fn fill_button_palette_opens_commits_and_closes() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let (page, shape) = place_master(&mut h, 2); // Rectangle, placed selected
    h.run();
    let undo0 = h.state().debug_undo_len();

    // OPEN: the popup's Use Default row exists only while open.
    h.get_by_label("Fill").click();
    h.run();
    assert!(
        h.query_by_label("Use Default").is_some(),
        "the Fill click opens the palette popup"
    );

    // COMMIT (Standard): the V-only write, popup closed after.
    h.get_by_label("Blue").click();
    h.run();
    assert_eq!(
        h.state().debug_cell(page, shape, "FillForegnd").map(|(v, _)| v),
        Some("#0070C0".to_string()),
        "the Standard pick writes the literal"
    );
    assert!(
        h.query_by_label("Use Default").is_none(),
        "a commit closes the palette"
    );
    assert_eq!(h.state().debug_undo_len(), undo0 + 1, "one undo step");

    // COMMIT (theme grid): the THEMEVAL pair on the sheet cell.
    h.get_by_label("Fill").click();
    h.run();
    h.get_by_label("Accent 5, Darker 25%").click();
    h.run();
    let cell = h.state().debug_cell(page, shape, "FillForegnd");
    assert_eq!(
        cell.as_ref().map(|(_, f)| f.as_str()),
        Some("THEMEGUARD(TINT(THEMEVAL(\"AccentColor5\"),-24))"),
        "the theme pick commits the formula"
    );
    assert!(
        cell.map(|(v, _)| v).is_some_and(|v| v.starts_with('#')),
        "the cached V carries the resolved color"
    );

    // NO FILL: the pane's none cell.
    h.get_by_label("Fill").click();
    h.run();
    h.get_by_label("No Fill").click();
    h.run();
    assert_eq!(
        h.state().debug_cell(page, shape, "FillPattern").map(|(v, _)| v),
        Some("0".to_string()),
        "No Fill writes the pane's none cell"
    );

    // CLOSE without committing: Esc.
    h.get_by_label("Fill").click();
    h.run();
    assert!(h.query_by_label("Use Default").is_some(), "open again");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.query_by_label("Use Default").is_none(),
        "Esc closes the palette"
    );
}
