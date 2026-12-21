//! #32 W2.8: the Data Selector — Quick Import's page, the Custom
//! Import wizard's six pages and two sub-dialogs, and the processing
//! dialog — built to the reference, with every control that has
//! nothing behind it disabled. The ribbon's entries are disabled too,
//! so each surface opens through its kittest seam.

use super::*;
use egui_kittest::kittest::Queryable;

fn page(h: &Harness<'_, App>) -> Option<u8> {
    h.state().debug_data_selector_for_test()
}

fn sub(h: &Harness<'_, App>) -> Option<u8> {
    h.state().debug_data_selector_sub_for_test()
}

/// Open wizard page `n` (1–6) through the seam.
fn open_wizard(h: &mut Harness<'_, App>, n: u8) {
    h.state_mut().debug_open_data_selector_for_test(false, n);
    h.run();
    assert_eq!(page(h), Some(n), "wizard page {n} opened");
}

/// A sub-dialog's footer button of `label`: the topmost one below the
/// sub-dialog's title — the wizard page behind the modal carries the
/// same button names.
fn sub_button<'a>(h: &'a Harness<'_, App>, title: &str, label: &'a str) -> egui_kittest::Node<'a> {
    use egui_kittest::kittest::Queryable;
    let top = h.get_by_label(title).rect().bottom();
    h.get_all_by_label(label)
        .filter(|n| n.rect().top() >= top)
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .unwrap_or_else(|| panic!("the {title:?} dialog's {label:?} button"))
}

/// One more frame after a modal closed: egui's modal layer is the
/// PREVIOUS frame's, so the surface beneath a just-closed dialog takes
/// no input for the one frame in between — at 60 fps nothing, in a
/// test the very next click.
fn settle(h: &mut Harness<'_, App>) {
    h.run();
}

/// The dialog's title-bar ✕: the "Close" beside the "Data Selector"
/// title (the shell carries other Close buttons of the same name).
fn title_bar_close<'a>(h: &'a Harness<'_, App>) -> egui_kittest::Node<'a> {
    let title = h.get_by_label("Data Selector").rect();
    h.get_all_by_label("Close")
        .find(|n| {
            let y = n.rect().center().y;
            y >= title.top() && y <= title.bottom()
        })
        .expect("the title-bar ✕")
}

/// The wizard's choices: (source kind 1–6, first row is headings,
/// key by row order).
fn model(h: &Harness<'_, App>) -> (Option<u8>, bool, bool) {
    h.state().debug_data_selector_model_for_test()
}

/// Every page carries the reference's text and the footer's four
/// commands; the first page lists its six source kinds.
#[test]
fn wizard_pages_show_the_reference_text() {
    let mut h = harness_with_blank();
    h.run();
    for (n, needle) in [
        (1, "What data do you want to use?"),
        (2, "What workbook do you want to import?"),
        (3, "What worksheet or range do you want to use?"),
        (4, "Select the columns and rows to include."),
        (5, "Choose how to identify changes in the data:"),
        (6, "Click Finish to continue."),
    ] {
        open_wizard(&mut h, n);
        assert_text(&h, "Data Selector");
        assert_text(&h, needle);
        for button in ["< Back", "Next >", "Finish", "Cancel"] {
            assert_text(&h, button);
        }
    }

    // Page 1: the six source kinds, the rule's list.
    open_wizard(&mut h, 1);
    for kind in [
        "Microsoft Excel workbook",
        "Microsoft Access database",
        "Microsoft SharePoint Foundation list",
        "Microsoft SQL Server database",
        "Other OLEDB or ODBC data source",
        "Previously created connection",
    ] {
        assert_text(&h, kind);
    }

    // Page 2: the workbook page — the combo face and the note.
    open_wizard(&mut h, 2);
    assert_text(&h, "Connect to Microsoft Excel Workbook");
    assert_text(&h, "<Select Excel Workbook>");
    assert_text(&h, "Browse…");
    assert_text(
        &h,
        "Note: to refresh the data of a drawing stored in SharePoint",
    );

    // Page 3: the worksheet page.
    open_wizard(&mut h, 3);
    assert_text(&h, "Select Custom Range…");
    assert_text(&h, "First row of data contains column headings");

    // Page 4: the two lists at their defaults, and their openers.
    open_wizard(&mut h, 4);
    assert_text(&h, "Connect to data");
    assert_text(&h, "Columns to include:");
    assert_text(&h, "(All Columns)");
    assert_text(&h, "Rows to include:");
    assert_text(&h, "(All Data)");
    assert_text(&h, "Select Columns…");
    assert_text(&h, "Select Rows…");

    // Page 5: the unique-identifier page.
    open_wizard(&mut h, 5);
    assert_text(&h, "Configure Refresh Unique Identifier");
    assert_text(
        &h,
        "It is possible to update your diagram if the data changes.",
    );
    assert_text(
        &h,
        "Rows in my data are uniquely identified by the value(s) in the following column(s):",
    );
    assert_text(
        &h,
        "Rows in my data do not have a unique identifier. Use the order of the rows to identify changes.",
    );

    // Page 6: the success page.
    open_wizard(&mut h, 6);
    assert_text(&h, "You have successfully imported your data.");
}

/// Back is navigation and walks the pages down to the first, where it
/// is disabled; Next is lit only where it navigates without an
/// engine (columns → unique id), and Finish only on the last page.
#[test]
fn wizard_back_walks_pages_and_next_stops_without_an_engine() {
    let mut h = harness_with_blank();
    h.run();
    open_wizard(&mut h, 6);
    for expect in [5, 4, 3, 2, 1] {
        h.get_by_label("< Back").click();
        h.run();
        assert_eq!(page(&h), Some(expect));
    }
    // The first page's Back is disabled.
    h.get_by_label("< Back").click();
    h.run();
    assert_eq!(page(&h), Some(1));
    // So is its Next: no source kind has an engine behind it.
    h.get_by_label("Next >").click();
    h.run();
    assert_eq!(page(&h), Some(1));

    // Columns → unique id is pure navigation.
    open_wizard(&mut h, 4);
    h.get_by_label("Next >").click();
    h.run();
    assert_eq!(page(&h), Some(5));
    // Past it nothing is behind Next or Finish.
    h.get_by_label("Next >").click();
    h.run();
    assert_eq!(page(&h), Some(5));
    h.get_by_label("Finish").click();
    h.run();
    assert_eq!(page(&h), Some(5));

    // The workbook and worksheet pages: no reader, no Next.
    open_wizard(&mut h, 2);
    h.get_by_label("Next >").click();
    h.run();
    assert_eq!(page(&h), Some(2));
    open_wizard(&mut h, 3);
    h.get_by_label("Next >").click();
    h.run();
    assert_eq!(page(&h), Some(3));

    // The success page's Finish closes the wizard.
    open_wizard(&mut h, 6);
    h.get_by_label("Finish").click();
    h.run();
    assert_eq!(page(&h), None);
}

/// Cancel, the title-bar ✕ and Esc all close the wizard.
#[test]
fn wizard_cancel_close_and_esc_discard() {
    let mut h = harness_with_blank();
    h.run();
    open_wizard(&mut h, 2);
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(page(&h), None);

    open_wizard(&mut h, 2);
    title_bar_close(&h).click();
    h.run();
    assert_eq!(page(&h), None);

    open_wizard(&mut h, 2);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(page(&h), None);
}

/// The two sub-dialogs open from the "Connect to data" page; Esc
/// closes the sub-dialog alone (the page behind keeps it), and OK and
/// Cancel both close it — there is nothing to apply yet.
#[test]
fn wizard_sub_dialogs_open_and_close() {
    let mut h = harness_with_blank();
    h.run();
    open_wizard(&mut h, 4);

    h.get_by_label("Select Columns…").click();
    h.run();
    assert_eq!(sub(&h), Some(1));
    assert_eq!(page(&h), Some(4), "the page stays up behind it");
    assert_text(&h, "Select Columns");
    assert_text(
        &h,
        "To select a column, check the box next to the column name:",
    );
    assert_text(&h, "Column Name");
    assert_text(&h, "Sample Values");
    assert_text(&h, "OK");
    // Nothing to check until the columns are read.
    h.get_by_label("Check All").click();
    h.run();
    h.get_by_label("Uncheck All").click();
    h.run();
    assert_eq!(sub(&h), Some(1));
    // Esc is the sub-dialog's alone.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(sub(&h), None);
    assert_eq!(page(&h), Some(4), "the page behind kept its Esc");
    settle(&mut h);

    h.get_by_label("Select Rows…").click();
    h.run();
    assert_eq!(sub(&h), Some(2));
    assert_text(&h, "Filter Rows");
    assert_text(
        &h,
        "To filter by a specific criteria, click the arrow next to the column heading:",
    );
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(sub(&h), None);
    assert_eq!(page(&h), Some(4));
    settle(&mut h);

    h.get_by_label("Select Columns…").click();
    h.run();
    assert_eq!(sub(&h), Some(1));
    sub_button(&h, "Select Columns", "Cancel").click();
    h.run();
    assert_eq!(sub(&h), None);
    assert_eq!(page(&h), Some(4));

    // Esc and an opener click in ONE frame: the close wins, and no
    // sub-dialog outlives its page. (The frame's raw input carries
    // both — the harness's queued events each get a frame of their
    // own.)
    open_wizard(&mut h, 4);
    let opener = h.get_by_label("Select Rows…").rect().center();
    h.input_mut().events.extend([
        egui::Event::PointerMoved(opener),
        egui::Event::PointerButton {
            pos: opener,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerButton {
            pos: opener,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    h.step();
    assert_eq!(page(&h), None, "Esc closed the page");
    assert_eq!(sub(&h), None, "and no sub-dialog outlives it");
}

/// The controls that need no engine are live dialog state: the source
/// kind, the heading toggle and the key mode.
/// The close confirmation owns Escape over the Data Selector — the
/// Options dialog's rule (`close_confirmation_owns_escape_over_the_
/// options_draft`). An OS close request on a dirty document lands the
/// confirm modal ABOVE an open import; with the selector reading the
/// press regardless, one Esc dismissed both. It yields the key to a
/// confirmation; with the confirm gone, each surface takes its own
/// press again.
#[test]
fn close_confirmation_owns_escape_over_the_data_selector() {
    let mut h = harness_with_blank();
    h.run();

    // A page alone under the confirm.
    open_wizard(&mut h, 4);
    h.state_mut().mark_dirty_for_test();
    h.state_mut().request_close_for_test();
    h.run();
    assert!(h.state().debug_close_prompt(), "the confirm modal is up");
    assert_eq!(page(&h), Some(4), "the wizard is up under it");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().debug_close_prompt(), "Esc dismissed the confirm");
    assert_eq!(
        page(&h),
        Some(4),
        "the confirm alone — the wizard kept its press"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(page(&h), None, "the wizard takes its own Esc next");

    // A sub-dialog on its page, both under the confirm: every level
    // keeps its press.
    open_wizard(&mut h, 4);
    h.get_by_label("Select Columns…").click();
    h.run();
    assert_eq!(sub(&h), Some(1));
    h.state_mut().mark_dirty_for_test();
    h.state_mut().request_close_for_test();
    h.run();
    assert!(h.state().debug_close_prompt());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().debug_close_prompt());
    assert_eq!(sub(&h), Some(1), "the sub-dialog kept its press");
    assert_eq!(page(&h), Some(4), "and the page behind it");
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(sub(&h), None, "the sub-dialog takes its own Esc");
    assert_eq!(page(&h), Some(4), "the page behind keeps it");
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(page(&h), None, "and the page takes its own");
}

/// The selector's Escape is its alone — the #110 audit's rule, that
/// Esc dismisses the frontmost dialog before anything behind it sees
/// the key. The selector rides the house's `close_front_dialog`, which
/// consumes the closing press, so About open BEHIND the import's modal
/// keeps its own: one Esc closes the import, the next About. (Read raw
/// by both, one press closed the pair.)
#[test]
fn escape_on_the_selector_leaves_about_open_behind_it() {
    let mut h = harness_with_blank();
    h.run();
    // About, then the import over it.
    h.get_by_label("Help / About").click();
    h.run();
    assert!(h.state().debug_about_open_for_test());
    h.state_mut().debug_open_data_selector_for_test(true, 0);
    h.run();
    assert_eq!(page(&h), Some(0), "Quick Import opened over About");
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(page(&h), None, "Esc closed the import");
    assert!(
        h.state().debug_about_open_for_test(),
        "the import alone — About kept its own press"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        !h.state().debug_about_open_for_test(),
        "the next Esc is About's"
    );
}

/// Esc on a page is Cancel (PR #611 review): the wizard's draft goes
/// with the page — reopened, page 1 opens on Excel again, exactly as
/// it does after Cancel. A sub-dialog's Esc is the sub-dialog's alone,
/// and leaves the page's draft standing.
#[test]
fn escape_on_the_page_discards_the_draft_like_cancel() {
    let mut h = harness_with_blank();
    h.run();
    let sql_server = || "Microsoft SQL Server database";

    // Esc.
    open_wizard(&mut h, 1);
    h.get_by_role_and_label(egui::Role::RadioButton, sql_server())
        .click();
    h.run();
    assert_eq!(model(&h).0, Some(4));
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(page(&h), None);
    open_wizard(&mut h, 1);
    assert_eq!(
        model(&h).0,
        Some(1),
        "Esc discarded the draft, as Cancel does"
    );

    // Cancel, for the pair.
    h.get_by_role_and_label(egui::Role::RadioButton, sql_server())
        .click();
    h.run();
    assert_eq!(model(&h).0, Some(4));
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(page(&h), None);
    open_wizard(&mut h, 1);
    assert_eq!(model(&h).0, Some(1), "Cancel discards the draft");

    // A sub-dialog's Esc leaves the page — and its draft — standing.
    // (The wizard's choices live across its pages; the seam reopens a
    // page without touching them.)
    open_wizard(&mut h, 5);
    h.get_by_role_and_label(
        egui::Role::RadioButton,
        "Rows in my data do not have a unique identifier. Use the order of the rows to identify changes.",
    )
    .click();
    h.run();
    assert!(model(&h).2);
    open_wizard(&mut h, 4);
    h.get_by_label("Select Columns…").click();
    h.run();
    assert_eq!(sub(&h), Some(1));
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(sub(&h), None);
    assert_eq!(page(&h), Some(4), "the page behind kept its Esc");
    assert!(model(&h).2, "and the page's draft");
    // Until the page itself goes.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(page(&h), None);
    open_wizard(&mut h, 5);
    assert!(!model(&h).2, "the page's Esc discarded the draft");
}

/// The Data Selector is a modal of the Options tier (#304): while it
/// is up, the application and document shortcuts stand down — a Ctrl+Z
/// behind it must not undo the drawing. Its own Esc still closes it,
/// and only with it gone is the shortcut the document's again.
#[test]
fn document_shortcuts_stand_down_while_the_selector_is_up() {
    let mut h = harness_with_blank();
    h.run();
    // A placed shape with text: edits a Ctrl+Z would take back.
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    h.state_mut().debug_set_shape_text_for_test(sid, "undoable");
    assert_eq!(h.state().debug_shape_text(sid).as_deref(), Some("undoable"));

    // A wizard page up: Ctrl+Z changes nothing behind it.
    open_wizard(&mut h, 1);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("undoable"),
        "no undo behind the modal"
    );
    assert_eq!(page(&h), Some(1), "and the page stays up");

    // The processing dialog is the same tier.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(page(&h), None);
    h.state_mut()
        .debug_open_quick_import_progress_for_test([true; 4], "flow.xlsx".into());
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("undoable"),
        "no undo behind the processing dialog"
    );
    assert!(
        h.state().debug_quick_import_progress_for_test().is_some(),
        "and it stays up"
    );
    // Its Cancel closes it.
    h.get_by_label("Done").click();
    h.run();
    assert!(h.state().debug_quick_import_progress_for_test().is_none());

    // With no selector surface up, the shortcut is the document's.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_ne!(
        h.state().debug_shape_text(sid).as_deref(),
        Some("undoable"),
        "Ctrl+Z took the text back"
    );
}

#[test]
fn wizard_source_kind_heading_toggle_and_key_mode_are_live() {
    let mut h = harness_with_blank();
    h.run();
    // The reference opens with Excel chosen.
    open_wizard(&mut h, 1);
    assert_eq!(model(&h), (Some(1), true, false));
    h.get_by_role_and_label(egui::Role::RadioButton, "Microsoft SQL Server database")
        .click();
    h.run();
    assert_eq!(model(&h).0, Some(4));

    open_wizard(&mut h, 3);
    h.get_by_label("First row of data contains column headings")
        .click();
    h.run();
    assert!(!model(&h).1);

    open_wizard(&mut h, 5);
    h.get_by_role_and_label(
        egui::Role::RadioButton,
        "Rows in my data do not have a unique identifier. Use the order of the rows to identify changes.",
    )
    .click();
    h.run();
    assert!(model(&h).2);
    h.get_by_role_and_label(
        egui::Role::RadioButton,
        "Rows in my data are uniquely identified by the value(s) in the following column(s):",
    )
    .click();
    h.run();
    assert!(!model(&h).2);
}

/// Show the Data tab (the ribbon opens on Home).
fn show_data_tab(h: &mut Harness<'_, App>) {
    h.get_by_label("Data").click();
    for _ in 0..5 {
        h.run();
        if frame_texts(h).iter().any(|t| t == "External Data Window") {
            return;
        }
    }
    panic!("the Data tab never showed its groups");
}

/// Quick Import's page (#604 W2.9a): the reference's single page with
/// a LIVE source field over today's sources, Browse… through the
/// native picker, and Done armed once the source resolves. The
/// ribbon's entry opens it (the web build's stays disabled, #511).
#[test]
fn quick_import_page_takes_a_source() {
    let mut h = harness_with_blank();
    h.run();
    // The ribbon's Quick Import opens the page.
    show_data_tab(&mut h);
    h.get_by_label("Quick Import").click();
    h.run();
    assert_eq!(page(&h), Some(0));
    assert_text(&h, "Data Selector");
    assert_text(&h, "Connect to Microsoft Excel Workbook");
    assert_text(&h, "What workbook do you want to import?");
    assert_text(&h, "Browse…");
    // Done needs a source: a click on the empty page leaves it up.
    h.get_by_label("Done").click();
    h.run();
    assert_eq!(page(&h), Some(0));
    // A picked file fills the field (the picker's own path bytes).
    let tmp = tempfile::tempdir().unwrap();
    let (_embedded, csv) = common::recordset_fixture(tmp.path(), 2);
    pick_source(&mut h, &csv);
    assert_eq!(
        h.state().debug_quick_import_source_for_test().unwrap().0,
        csv.display().to_string()
    );
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(page(&h), None);
}

/// The processing dialog: the four stages with their ticks; Cancel
/// while the run is going, Done once the ENGINE-BACKED stages
/// (identifying, importing) have ticked — the linking and graphics
/// stages stay unticked, their engines unbuilt (#134/#116).
#[test]
fn quick_import_progress_dialog_ticks_and_buttons() {
    let mut h = harness_with_blank();
    h.run();
    h.state_mut()
        .debug_open_quick_import_progress_for_test([true, true, false, false], "flow.csv".into());
    h.run();
    assert_text(&h, "Quick Import Data to Tarahi");
    assert_text(&h, "Identifying data within flow.csv");
    assert_text(&h, "Importing data rows");
    assert_text(&h, "Linking data to the shapes in the diagram");
    assert_text(&h, "Applying data graphics");
    // The engine-backed stages done: Cancel is disabled, Done closes.
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().debug_quick_import_progress_for_test().is_some());
    h.get_by_label("Done").click();
    h.run();
    assert!(h.state().debug_quick_import_progress_for_test().is_none());

    // Still running: Done is disabled, Cancel closes, Esc closes.
    h.state_mut()
        .debug_open_quick_import_progress_for_test([false; 4], "flow.csv".into());
    h.run();
    h.get_by_label("Done").click();
    h.run();
    assert!(h.state().debug_quick_import_progress_for_test().is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().debug_quick_import_progress_for_test().is_none());
}

/// #604 W2.9a's gate: Quick Import on a CSV embeds the recordset into
/// the open package — one undoable batch — opens the External Data
/// window on it, and one Ctrl+Z removes the batch.
#[test]
fn quick_import_embeds_a_recordset_and_undo_removes_it() {
    let mut h = harness_with_blank();
    h.run();
    assert!(h.state().debug_data_recordsets_for_test().is_empty());
    let tmp = tempfile::tempdir().unwrap();
    let (_embedded, csv) = common::recordset_fixture(tmp.path(), 2);

    h.state_mut().debug_open_data_selector_for_test(true, 0);
    h.run();
    pick_source(&mut h, &csv);
    h.get_by_label("Done").click();
    // One frame: the page went, the processing dialog rides the
    // flight, and the read is in the air (the landing is later
    // frames' work).
    h.step();
    assert_eq!(page(&h), None);
    assert!(h.state().debug_quick_import_progress_for_test().is_some());
    assert!(
        h.state().debug_quick_import_for_test(),
        "the import read is in the air"
    );
    settle_import(&mut h);
    assert!(!h.state().debug_quick_import_for_test());

    // The recordset landed, and the window opened on it.
    assert_eq!(
        h.state().debug_data_recordsets_for_test(),
        vec![(1, "steps".to_string())],
    );
    assert!(h.state().debug_external_data_open_for_test());
    // The status bar sits behind the modal; read it through the seam.
    assert!(strip_bidi(h.state().debug_status()).contains("Imported steps"));
    // The dialog completed: Done (not Cancel) closes it.
    h.get_by_label("Done").click();
    h.run();
    assert!(h.state().debug_quick_import_progress_for_test().is_none());

    // One undo removes the batch.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        h.state().debug_data_recordsets_for_test().is_empty(),
        "one undo removes the imported recordset"
    );
}

/// The source selection is the recordset INSTANCE's, not its ID's
/// (#604 architecture round on PR #614): name a source, undo the
/// import, import a different snapshot — the standalone authoring
/// numbers both recordsets 1, and the replacement must start with no
/// source named, so a refresh cannot read the first instance's file
/// through the reused ID.
#[test]
fn quick_import_replacement_does_not_inherit_the_undone_source() {
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    let (_embedded, csv1) = common::recordset_fixture(tmp.path(), 2);
    import_once(&mut h, &csv1);
    assert_eq!(
        h.state().debug_data_recordsets_for_test(),
        vec![(1, "steps".to_string())]
    );

    // Name the first instance's source in the landing's window.
    assert!(h.state().debug_external_data_open_for_test());
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Source:"),
    )
    .set_text_value_accesskit(&csv1.display().to_string());
    h.run();

    // Undo the import: the model and the package wiring go — the
    // source MAP is UI-side and would outlive them, the trap the
    // landing must spring.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(h.state().debug_data_recordsets_for_test().is_empty());

    // A different snapshot lands under the same reused ID.
    let csv2 = tmp.path().join("other.csv");
    std::fs::write(&csv2, "Step_ID,Owner\n100,Other\n").unwrap();
    show_data_tab(&mut h);
    h.get_by_label("Quick Import").click();
    h.run();
    pick_source(&mut h, &csv2);
    h.get_by_label("Done").click();
    settle_import(&mut h);
    h.get_by_label("Done").click();
    h.run();
    assert_eq!(
        h.state().debug_data_recordsets_for_test(),
        vec![(1, "other".to_string())],
        "the replacement landed"
    );

    // No inherited source: the window's own Refresh says what the
    // row is for instead of reading the first instance's file.
    assert!(h.state().debug_external_data_open_for_test());
    h.get_by_label("Refresh").click();
    h.run();
    assert_eq!(
        strip_bidi(&h.state().debug_external_data_note_for_test()),
        "Name the recordset's source file to refresh."
    );
}

/// The engine's merge refusal, said on the page (#604 W2.9a): a
/// second import into a document that carries a recordset leaves
/// the page up with the reason in the status bar — nothing lands.
#[test]
fn quick_import_refuses_a_second_recordset() {
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    let (_embedded, csv) = common::recordset_fixture(tmp.path(), 2);
    import_once(&mut h, &csv);
    assert_eq!(
        h.state().debug_data_recordsets_for_test(),
        vec![(1, "steps".to_string())],
    );
    // The landing opened the External Data window; close it so the
    // page's Browse… is the only one on screen.
    show_data_tab(&mut h);
    h.get_by_label("External Data Window").click();
    h.run();
    assert!(!h.state().debug_external_data_open_for_test());

    h.state_mut().debug_open_data_selector_for_test(true, 0);
    h.run();
    pick_source(&mut h, &csv);
    h.get_by_label("Done").click();
    h.run();
    assert_eq!(page(&h), Some(0), "the refusal leaves the page up");
    assert!(
        strip_bidi(h.state().debug_status()).contains("This document already carries a recordset")
    );
    assert_eq!(
        h.state().debug_data_recordsets_for_test(),
        vec![(1, "steps".to_string())],
    );
    assert!(
        !h.state().debug_quick_import_for_test(),
        "no second flight started"
    );
}

/// A landing is dropped when the drawing changed while the source
/// was being read (#604 W2.9a — the refresh's own flight rule):
/// nothing grafts, and the status asks for the import again.
#[test]
fn quick_import_drops_a_stale_landing() {
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    let (_embedded, csv) = common::recordset_fixture(tmp.path(), 2);
    h.state_mut().debug_open_data_selector_for_test(true, 0);
    h.run();
    pick_source(&mut h, &csv);
    h.get_by_label("Done").click();
    h.step();
    assert!(h.state().debug_quick_import_for_test());
    // The drawing moves under the read.
    h.state_mut().simulate_edit_for_test();
    settle_import(&mut h);
    assert!(h.state().debug_data_recordsets_for_test().is_empty());
    assert!(strip_bidi(h.state().debug_status()).contains("run the import again"));
    assert!(h.state().debug_quick_import_progress_for_test().is_none());
}

/// Preset the picker, click Browse…, and wait for the picked source
/// to reach the page's field: the preset dialog still resolves on a
/// worker thread, so Done must not be clicked on a frame count — on
/// a slow runner the field lags and the disabled Done swallows the
/// click (the Windows CI flake on PR #614, the same race the round
/// flagged in the end-to-end test).
fn pick_source(h: &mut Harness<'_, App>, csv: &std::path::Path) {
    let want = csv.display().to_string();
    h.state_mut()
        .preset_file_dialog_for_test(Some(csv.to_path_buf()));
    h.get_by_label("Browse…").click();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while h.state().debug_quick_import_source_for_test() != Some((want.clone(), String::new())) {
        assert!(
            std::time::Instant::now() < deadline,
            "the picked source never reached the page"
        );
        h.run();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    h.run();
}

/// Drive one full Quick Import over `csv`, settle the flight, and
/// dismiss the processing dialog through its own Done — leaving the
/// landing's External Data window open.
fn import_once(h: &mut Harness<'_, App>, csv: &std::path::Path) {
    h.state_mut().debug_open_data_selector_for_test(true, 0);
    h.run();
    pick_source(h, csv);
    h.get_by_label("Done").click();
    settle_import(h);
    h.get_by_label("Done").click();
    h.run();
    assert!(h.state().debug_quick_import_progress_for_test().is_none());
}

/// Wait a Quick Import flight out (the refresh tests' own deadline
/// discipline), then let the report reach the frame. The first step
/// advances the frame that STARTS the flight — the loop's first
/// check must not race it (a click still queued would end the wait
/// with the run unstarted).
fn settle_import(h: &mut Harness<'_, App>) {
    h.step();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while h.state().debug_quick_import_for_test() {
        assert!(
            std::time::Instant::now() < deadline,
            "the import never landed"
        );
        h.run();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    h.run();
}
