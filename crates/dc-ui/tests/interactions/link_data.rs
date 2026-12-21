//! #604 W2.9b: Link Data to Shapes — the key-based link flow through
//! the ribbon. The dialog picks the recordset and the shape-data
//! field to match by; Link applies the W2.4/W2.5 engine's one
//! undoable batch (`RowMap` + `_VisDM_` rows, the W2.4 anatomy) and
//! reports unmatched shapes instead of guessing them.

use super::*;
use egui_kittest::kittest::Queryable;

/// Open a file into the harness and wait out the load (the W2.8
/// suite's own discipline).
fn open_file(h: &mut Harness<'_, App>, path: std::path::PathBuf) {
    h.state_mut().open_file_for_test(path.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while h.state().debug_doc_path() != path
        || h.state().debug_loading_for_test()
        || h.state().debug_rendering_for_test()
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the fixture never opened"
        );
        h.run();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Open the autolink fixture (2 keyable shapes + 1 unmatched).
fn open_autolink(h: &mut Harness<'_, App>, tmp: &tempfile::TempDir) -> std::path::PathBuf {
    let (package, _csv) = common::autolink_fixture(tmp.path(), 2);
    let want = package.clone();
    open_file(h, package);
    assert_eq!(
        h.state().debug_data_recordsets_for_test(),
        vec![(1, "steps".to_string())],
        "the fixture's recordset is open"
    );
    want
}

/// Show the Data tab, then open the Link dialog through its button.
fn open_link_dialog(h: &mut Harness<'_, App>) {
    h.get_by_label("Data").click();
    for _ in 0..5 {
        h.run();
        if frame_texts(h).iter().any(|t| t == "External Data Window") {
            break;
        }
    }
    h.get_by_label("Link Data to Shapes").click();
    h.run();
    assert_text(h, "Link Data to Shapes");
    assert_text(h, "Match by shape-data field:");
}

/// #604 W2.9b's gate: link a column by key → `RowMap` + `_VisDM_`
/// rows land (the W2.4 anatomy); one undo reverts the batch. The
/// unmatched shape is reported, not guessed.
#[test]
fn link_data_to_shapes_links_by_key_as_one_batch() {
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    open_autolink(&mut h, &tmp);
    assert_eq!(h.state().debug_row_maps_for_test(), 0);

    open_link_dialog(&mut h);
    // The match field defaults to the recordset's key column.
    assert_eq!(
        h.state().debug_link_data_field_for_test().as_deref(),
        Some("Step_ID")
    );
    h.get_by_label("Link").click();
    h.run();

    // The batch landed: both keyable shapes bound, the unmatched one
    // named in the report.
    assert_eq!(h.state().debug_row_maps_for_test(), 2);
    assert_eq!(
        h.state().debug_prop_value_for_test(1, "_VisDM_Owner"),
        Some("Draft".to_string()),
        "the W2.4 anatomy mints the recordset's columns"
    );
    assert!(strip_bidi(h.state().debug_status()).contains("Linked 2 of 3 shapes"));
    let note = h.state().debug_external_data_note_for_test();
    assert!(strip_bidi(&note).contains("1 shape carried no matching value"));
    assert!(
        strip_bidi(&note).contains("999"),
        "the unmatched value is named: {note}"
    );

    // One undo reverts the batch — the bindings and the minted rows.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_row_maps_for_test(), 0);
    assert_eq!(h.state().debug_prop_value_for_test(1, "_VisDM_Owner"), None);
}

/// A match field nothing carries links nothing — reported, with no
/// undo step minted for an empty batch.
#[test]
fn link_data_with_no_matching_shape_reports_and_links_nothing() {
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    open_autolink(&mut h, &tmp);
    open_link_dialog(&mut h);
    // Retarget the match field to one no shape carries.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Match by shape-data field:"),
    )
    .set_text_value_accesskit("Nope");
    h.run();
    h.get_by_label("Link").click();
    h.run();
    assert_eq!(h.state().debug_row_maps_for_test(), 0);
    assert!(strip_bidi(h.state().debug_status()).contains("No shape matched by Nope"));
    // Every unmatched shape is still listed — an empty match is the
    // fullest report of all.
    let note = h.state().debug_external_data_note_for_test();
    assert!(
        strip_bidi(&note).contains("3 shapes carried no matching value"),
        "{note}"
    );
    assert!(
        strip_bidi(&note).contains("page 0 shape 1: no Nope value"),
        "{note}"
    );
}

/// Esc on the dialog is Cancel — the draft goes with it, and the
/// shortcuts stood down behind the modal come back.
#[test]
fn link_data_dialog_escape_cancels_and_stands_shortcuts_down() {
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    open_autolink(&mut h, &tmp);
    open_link_dialog(&mut h);
    // A document shortcut behind the modal does nothing (the tier's
    // own rule — Ctrl+Z must not reach the drawing).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_text(&h, "Link Data to Shapes");
    // Esc cancels: the dialog goes, its draft with it.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_no_text(&h, "Match by shape-data field:");
    assert_eq!(h.state().debug_row_maps_for_test(), 0);
}

/// #604 W2.9c's gate: the one-shot command — rows match shapes by key
/// with NO per-row picks (one ribbon click, no dialog), unmatched
/// shapes reported, and one undo reverts the batch.
#[test]
fn automatically_link_matches_by_key_with_no_picks() {
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    open_autolink(&mut h, &tmp);
    assert_eq!(h.state().debug_row_maps_for_test(), 0);

    // One click, no dialog.
    h.get_by_label("Data").click();
    for _ in 0..5 {
        h.run();
        if frame_texts(&h).iter().any(|t| t == "External Data Window") {
            break;
        }
    }
    h.get_by_label("Automatically Link").click();
    h.run();
    assert_no_text(&h, "Match by shape-data field:");

    assert_eq!(h.state().debug_row_maps_for_test(), 2);
    assert_eq!(
        h.state().debug_prop_value_for_test(2, "_VisDM_Owner"),
        Some(String::new()),
        "row 200's Owner is the ADO null, minted empty"
    );
    assert_eq!(
        h.state().debug_prop_value_for_test(1, "_VisDM_Owner"),
        Some("Draft".to_string())
    );
    assert!(strip_bidi(h.state().debug_status())
        .contains("Automatically linked 2 rows by key: Step_ID"));
    let note = h.state().debug_external_data_note_for_test();
    // The per-recordset block: counts by THIS recordset's key, then
    // the unmatched detail (the PR #614 round's per-recordset
    // reporting contract).
    assert!(
        strip_bidi(&note).contains("steps: linked 2 of 3 shapes by Step_ID"),
        "{note}"
    );
    assert!(
        strip_bidi(&note).contains("1 shape carried no matching value"),
        "{note}"
    );
    assert!(strip_bidi(&note).contains("999"), "{note}");

    // One undo reverts the whole one-shot batch.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_row_maps_for_test(), 0);
    assert_eq!(h.state().debug_prop_value_for_test(1, "_VisDM_Owner"), None);
}

/// The one-shot with nothing matchable links nothing and mints no
/// undo step — reported, the engine's own words for an empty match.
#[test]
fn automatically_link_with_nothing_matchable_links_nothing() {
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    // A document with a recordset but no keyable shapes: the plain
    // recordset fixture's single shape carries no Step_ID row.
    let (package, _csv) = common::recordset_fixture(tmp.path(), 2);
    open_file(&mut h, package);
    h.get_by_label("Data").click();
    for _ in 0..5 {
        h.run();
        if frame_texts(&h).iter().any(|t| t == "External Data Window") {
            break;
        }
    }
    h.get_by_label("Automatically Link").click();
    h.run();
    assert_eq!(h.state().debug_row_maps_for_test(), 0);
    assert!(strip_bidi(h.state().debug_status()).contains("No shape matched by Step_ID"));
}
