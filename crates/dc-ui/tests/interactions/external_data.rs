//! #32 W2.8 acceptance: the External Data window opens on a linked
//! file, lists the recordset's rows with the key column marked, and
//! its Refresh drives the W2.6 keyed-diff refresh — the bound shape
//! takes the source's change, one undo reverts it. The Data tab's
//! Refresh All rides the same per-recordset sources.

use super::*;

/// The linked fixture, the `dc data import -o` + `dc data link`
/// flow's output built in-process: the shared recordset package (two
/// rows, `Step_ID` keying `100`/`200`) with row `Step_ID=100` linked
/// onto page:0/shape:1 through the W2.4 batch. Returns (package, csv).
fn linked_fixture(tmp: &tempfile::TempDir) -> (std::path::PathBuf, std::path::PathBuf) {
    let (embedded, csv) = common::recordset_fixture(tmp.path(), 2);
    let mut ed = dc_core::Editor::open(&embedded).unwrap();
    assert!(
        ed.doc.data_parts.is_some(),
        "the embedded data parts must parse into the model (W2.3)"
    );
    let cmd = dc_core::datalink::link_data_row(
        &ed.doc,
        1,
        "100",
        dc_core::scope::Scope::parse("page:0/shape:1").unwrap(),
    )
    .unwrap();
    ed.apply(cmd).unwrap();
    let linked = tmp.path().join("linked.vsdx");
    ed.save_as(&linked).unwrap();
    (linked, csv)
}

/// The grid's cells, in tree order: (text, rect).
fn cells(h: &Harness<'_, App>) -> Vec<(String, egui::Rect)> {
    use egui_kittest::kittest::{NodeT, Queryable};
    h.query_all_by_role(egui::Role::GridCell)
        .map(|n| {
            let t = n.accesskit_node().label().unwrap_or_default();
            (t, n.rect())
        })
        .collect()
}

fn headers(h: &Harness<'_, App>) -> Vec<String> {
    use egui_kittest::kittest::{NodeT, Queryable};
    h.query_all_by_role(egui::Role::ColumnHeader)
        .map(|n| n.accesskit_node().label().unwrap_or_default())
        .collect()
}

/// Open a file through the real dialog-worker seam and wait for the
/// landing. The flight starts on a later frame, and the harness
/// already holds a blank document, so the wait is for the landed
/// document's PATH — then for the scrim (#242: it runs until the
/// first render completes) to drop. Wall-clock deadlines with a
/// sleep per iteration (the open_zoom pattern).
fn open_file(h: &mut Harness<'_, App>, path: std::path::PathBuf) {
    let want = path.display().to_string();
    h.state_mut().open_file_for_test(path);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "the open of {want:?} never landed"
        );
        h.run();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let landed = {
            let s = h.state();
            s.debug_doc_path() == want
                && !s.debug_loading_for_test()
                && !s.debug_rendering_for_test()
        };
        if landed {
            break;
        }
    }
    h.run();
}

/// Show the ribbon's Data tab — the switch renders a frame after the
/// click, so wait for its content.
fn show_data_tab(h: &mut Harness<'_, App>) {
    h.get_by_label("Data").click();
    for _ in 0..5 {
        h.run();
        if frame_texts(h).iter().any(|t| t == "External Data Window") {
            return;
        }
    }
    panic!("the Data tab did not show");
}

/// Data tab ▸ External Data Window.
fn open_window(h: &mut Harness<'_, App>) {
    show_data_tab(h);
    h.get_by_label("External Data Window").click();
    h.run();
    assert!(
        h.state().debug_external_data_open_for_test(),
        "the window opened"
    );
}

fn owner(h: &Harness<'_, App>) -> Option<String> {
    h.state().debug_prop_value_for_test(1, "_VisDM_Owner")
}

fn current_row(h: &Harness<'_, App>) -> Option<i64> {
    h.state().debug_external_data_row_for_test()
}

fn note(h: &Harness<'_, App>) -> String {
    h.state().debug_external_data_note_for_test()
}

/// Wait out a refresh flight: a worker reads the named sources and the
/// poll lands them on a later frame, so step frames until the flight
/// is gone, then one more for the report to reach the window. (A plain
/// `h.run()` usually covers it — the in-flight poll keeps requesting
/// frames — but the worker races the frames, so the wait is explicit.)
fn settle_refresh(h: &mut Harness<'_, App>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while h.state().debug_data_refresh_for_test() {
        assert!(
            std::time::Instant::now() < deadline,
            "the refresh never landed"
        );
        h.run();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    h.run();
}

/// Type the source into the window's Source field.
fn type_source(h: &mut Harness<'_, App>, path: &std::path::Path) {
    use egui_kittest::kittest::Queryable;
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Source:"),
    )
    .set_text_value_accesskit(&path.display().to_string());
    h.run();
}

/// The acceptance gate: window opens on the linked file, lists rows
/// with the key column marked, Refresh drives W2.6 (the bound shape
/// takes the source's change), and one undo reverts the batch.
#[test]
fn external_data_window_lists_rows_and_refreshes() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let (linked, csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);
    // Row Step_ID=100 is linked onto shape 1 with Owner "Draft".
    assert_eq!(owner(&h), Some("Draft".into()));

    open_window(&mut h);

    // The grid: both column headers (the key column's carries the key
    // glyph) and both cached rows' cells, rows top-to-bottom and
    // columns left-to-right.
    assert_eq!(headers(&h), ["Step_ID", "Owner"]);
    let grid = cells(&h);
    let values: Vec<&str> = grid.iter().map(|(v, _)| v.as_str()).collect();
    assert_eq!(values, ["100", "Draft", "200", ""]);
    assert!(
        grid[0].1.left() < grid[1].1.left() && grid[0].1.top() < grid[2].1.top(),
        "cells run columns left-to-right, rows top-to-bottom ({grid:?})"
    );
    // One column's cells share their column's x.
    assert_eq!(grid[0].1.left(), grid[2].1.left());
    assert_eq!(grid[1].1.left(), grid[3].1.left());
    // The recordset's tab names its source stem.
    assert_text(&h, "steps");

    // The current row opens on the first row and follows the nav bar.
    assert_eq!(current_row(&h), Some(1));
    h.get_by_label("Last row").click();
    h.run();
    assert_eq!(current_row(&h), Some(2));
    h.get_by_label("First row").click();
    h.run();
    assert_eq!(current_row(&h), Some(1));
    h.get_by_label("Next row").click();
    h.run();
    assert_eq!(current_row(&h), Some(2));
    h.get_by_label("Previous row").click();
    h.run();
    assert_eq!(current_row(&h), Some(1));
    // A cell click selects its row.
    h.get_all_by_role_and_label(egui::Role::GridCell, "200")
        .next()
        .expect("row 200's key cell")
        .click();
    h.run();
    assert_eq!(current_row(&h), Some(2));

    // Refresh with no source named: the note says what the row is
    // for, and nothing changes.
    h.get_by_label("Refresh").click();
    h.run();
    assert_eq!(
        strip_bidi(&note(&h)),
        "Name the recordset's source file to refresh."
    );
    assert_eq!(owner(&h), Some("Draft".into()));

    // Edit the source, name it, Refresh — W2.6 end to end: the
    // bound shape takes the change, one undo step reverts it.
    std::fs::write(&csv, "Step_ID,Owner\n100,Review\n200,\n").unwrap();
    type_source(&mut h, &csv);
    h.get_by_label("Refresh").click();
    // The read is a worker's: one frame after the click the source is
    // in the air and nothing is applied yet.
    h.step();
    assert!(
        h.state().debug_data_refresh_for_test(),
        "the refresh's source read is in the air"
    );
    assert_eq!(owner(&h), Some("Draft".into()), "nothing applied yet");
    settle_refresh(&mut h);
    assert_eq!(
        owner(&h),
        Some("Review".into()),
        "the refresh wrote the source's change through the binding"
    );
    assert!(
        strip_bidi(&note(&h)).starts_with("Data refreshed"),
        "the refresh's summary note shows in the window: {:?}",
        note(&h)
    );
    assert!(
        strip_bidi(h.state().debug_status()).contains("Data refreshed"),
        "the summary reaches the status bar too"
    );

    // One Ctrl+Z reverts the whole batch — the window's refresh is
    // the engine's one undoable step.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        owner(&h),
        Some("Draft".into()),
        "one undo reverted the refresh batch"
    );

    // The labeled Close button (the #30 pattern) closes the window.
    h.get_by_label("Close").click();
    h.run();
    assert!(
        !h.state().debug_external_data_open_for_test(),
        "the window closed"
    );
    assert!(cells(&h).is_empty(), "the grid went with it");
}

/// The window's Browse… names the shown recordset's source through
/// the native file dialog; the Refresh then reads the picked file. A
/// cancelled pick leaves the source as it was.
#[test]
fn external_data_browse_names_the_source() {
    let tmp = tempfile::tempdir().unwrap();
    let (linked, _csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);
    open_window(&mut h);
    assert_eq!(owner(&h), Some("Draft".into()));

    let picked = tmp.path().join("picked.csv");
    std::fs::write(&picked, "Step_ID,Owner\n100,Final\n200,\n").unwrap();
    h.state_mut()
        .preset_file_dialog_for_test(Some(picked.clone()));
    h.get_by_label("Browse…").click();
    h.run();
    h.run();
    assert_eq!(
        h.state().debug_data_source_for_test(1),
        Some((picked.display().to_string(), String::new())),
        "the picked file is the recordset's source"
    );
    h.get_by_label("Refresh").click();
    h.run();
    settle_refresh(&mut h);
    assert_eq!(owner(&h), Some("Final".into()), "the pick was read");

    // A cancelled browse changes nothing.
    h.state_mut().preset_file_dialog_for_test(None);
    h.get_by_label("Browse…").click();
    h.run();
    h.run();
    assert_eq!(
        h.state().debug_data_source_for_test(1).unwrap().0,
        picked.display().to_string()
    );
}

/// A SQLite source needs its table: the window asks for it in its own
/// terms before the reader is reached — never the CLI's `--table`
/// wording.
#[test]
fn external_data_sqlite_source_asks_for_its_table() {
    let tmp = tempfile::tempdir().unwrap();
    let (linked, _csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);
    open_window(&mut h);

    // A file-format source shows no Table field.
    assert_no_text(&h, "Table:");
    let db = tmp.path().join("flow.db");
    type_source(&mut h, &db);
    assert_text(&h, "Table:");
    h.get_by_label("Refresh").click();
    h.run();
    assert_eq!(
        strip_bidi(&note(&h)),
        "Name the table to read from this SQLite source."
    );
    assert_eq!(owner(&h), Some("Draft".into()));
}

/// A document with no data parts: the window opens and says so —
/// never a silent empty grid.
#[test]
fn external_data_window_without_recordsets_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = common::shell_fixture(tmp.path());
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, doc);
    open_window(&mut h);
    assert_text(&h, "This document carries no data recordsets.");
    assert!(cells(&h).is_empty(), "no rows to list");
    // Closing via the labeled Close button (the #30 pattern).
    h.get_by_label("Close").click();
    h.run();
    assert!(!h.state().debug_external_data_open_for_test());
    assert_no_text(&h, "no data recordsets");
}

fn menu_open(h: &Harness<'_, App>) -> bool {
    frame_texts(h).iter().any(|t| t == "AutoLink After Refresh")
}

/// The ribbon's Refresh All button — the topmost node of that name
/// (the open menu's own entry sits below it). Returns its rect.
fn refresh_all_button(h: &Harness<'_, App>) -> egui::Rect {
    use egui_kittest::kittest::Queryable;
    h.get_all_by_label("Refresh All")
        .map(|n| n.rect())
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .expect("the ribbon's Refresh All button")
}

/// Open the Data tab's Refresh All menu and leave it open; returns
/// the button's bottom edge, to tell the menu's own entries from it.
fn open_refresh_all_menu(h: &mut Harness<'_, App>) -> f32 {
    show_data_tab(h);
    for _ in 0..3 {
        let bottom = refresh_all_button(h).bottom();
        h.get_all_by_label("Refresh All")
            .find(|n| n.rect().bottom() == bottom)
            .expect("the ribbon's Refresh All button")
            .click();
        h.run();
        if menu_open(h) {
            return bottom;
        }
    }
    panic!("the Refresh All menu did not open");
}

/// The Refresh All menu's own entry for `label` — the one below the
/// ribbon button (its first entry shares the button's name).
fn menu_entry<'a>(h: &'a Harness<'_, App>, bottom: f32, label: &'a str) -> egui_kittest::Node<'a> {
    use egui_kittest::kittest::Queryable;
    h.get_all_by_label(label)
        .find(|n| n.rect().top() >= bottom)
        .unwrap_or_else(|| panic!("the menu's {label:?} entry"))
}

/// The menu lists the reference's three commands; Refresh Data… is
/// the W2.9d chooser and AutoLink After Refresh stays a disabled
/// placeholder (a click does nothing). With no source named, Refresh
/// All says so and changes nothing.
#[test]
fn refresh_all_menu_without_named_sources_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let (linked, _csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);
    let bottom = open_refresh_all_menu(&mut h);
    assert_text(&h, "Refresh Data…");
    assert_text(&h, "AutoLink After Refresh");

    // Refresh Data… (#604 W2.9d) opens the chooser: the recordset
    // listed with no source named beside it, and Refresh runs the
    // all-skip report — the W2.8 flight's own words — closing the
    // chooser.
    menu_entry(&h, bottom, "Refresh Data…").click();
    h.run();
    assert_text(&h, "Refresh Data");
    assert_text(&h, "no source named");
    assert_eq!(owner(&h), Some("Draft".into()));
    h.get_by_label("Refresh").click();
    h.run();
    assert_eq!(
        strip_bidi(h.state().debug_status()),
        "No recordset has a named source — name one in the External Data window"
    );
    assert_no_text(&h, "no source named");
    let bottom = open_refresh_all_menu(&mut h);
    menu_entry(&h, bottom, "AutoLink After Refresh").click();
    h.run();
    assert_eq!(owner(&h), Some("Draft".into()));
    // It ran nothing: the note still carries the chooser's report,
    // untouched.
    assert_eq!(
        strip_bidi(&h.state().debug_external_data_note_for_test()),
        "No recordset has a named source — name one in the External Data window"
    );

    // Refresh All itself: no recordset has a named source.
    let bottom = open_refresh_all_menu(&mut h);
    menu_entry(&h, bottom, "Refresh All").click();
    h.run();
    assert_eq!(
        strip_bidi(h.state().debug_status()),
        "No recordset has a named source — name one in the External Data window"
    );
    assert_eq!(owner(&h), Some("Draft".into()), "nothing was re-read");
}

/// #272's rule for the first ribbon flyout: an open menu owns Esc —
/// it closes itself, and nothing behind it runs. The page's context
/// menu got that carve-out in #272; the Data tab's Refresh All menu
/// is the ribbon's first flyout, and the press that dismisses it
/// must not also reset the armed tool underneath.
#[test]
fn refresh_all_menu_owns_escape_over_the_tool_behind_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (linked, _csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);

    // Home ▸ Tools ▸ Connection Point arms a tool Esc would reset.
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Conn Point").click();
    h.run();
    assert_eq!(
        h.state().debug_tool(),
        dc_ui::app::Tool::ConnectionPoint,
        "the tool is armed before the flyout opens"
    );

    open_refresh_all_menu(&mut h);
    assert!(menu_open(&h));

    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!menu_open(&h), "the flyout closed on the press");
    assert_eq!(
        h.state().debug_tool(),
        dc_ui::app::Tool::ConnectionPoint,
        "the press was the flyout's alone — the tool behind it stands"
    );

    // With nothing open, the same key is the tool reset's again.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().debug_tool(), dc_ui::app::Tool::Pointer);
}

/// Refresh All re-reads every recordset with a named source — one
/// undoable batch each — and reports to the status bar and the
/// window.
#[test]
fn refresh_all_refreshes_named_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let (linked, csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);
    std::fs::write(&csv, "Step_ID,Owner\n100,Review\n200,\n").unwrap();
    h.state_mut()
        .debug_set_data_source_for_test(1, &csv.display().to_string(), "");

    let bottom = open_refresh_all_menu(&mut h);
    menu_entry(&h, bottom, "Refresh All").click();
    h.step();
    assert!(
        h.state().debug_data_refresh_for_test(),
        "the named source's read is in the air"
    );
    settle_refresh(&mut h);
    assert_eq!(
        owner(&h),
        Some("Review".into()),
        "the named source was re-read and the change applied"
    );
    assert_eq!(
        strip_bidi(h.state().debug_status()),
        "Data refreshed — 1 of 1 recordsets"
    );
    assert_eq!(strip_bidi(&note(&h)), "Data refreshed — 1 of 1 recordsets");
    // One undo reverts the batch.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(owner(&h), Some("Draft".into()));
}

/// The Data tab's Refresh All is enabled on a document without data
/// parts, and says so in the window's terms.
#[test]
fn refresh_all_without_recordsets_says_so() {
    let mut h = harness_with_blank();
    h.run();
    let bottom = open_refresh_all_menu(&mut h);
    menu_entry(&h, bottom, "Refresh All").click();
    h.run();
    assert_eq!(
        strip_bidi(h.state().debug_status()),
        "This document carries no data recordsets."
    );
}

/// A refresh whose document was edited while its source was being read
/// is dropped — the diff belongs to the document as it stood when the
/// read began — and the report asks for the refresh again. On the
/// now-quiet document the next one lands.
#[test]
fn refresh_edited_underneath_is_dropped() {
    let tmp = tempfile::tempdir().unwrap();
    let (linked, csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);
    open_window(&mut h);
    std::fs::write(&csv, "Step_ID,Owner\n100,Review\n200,\n").unwrap();
    type_source(&mut h, &csv);

    h.get_by_label("Refresh").click();
    h.step();
    assert!(h.state().debug_data_refresh_for_test());
    // An edit lands before the reads do.
    h.state_mut().simulate_edit_for_test();
    settle_refresh(&mut h);
    assert_eq!(owner(&h), Some("Draft".into()), "nothing was applied");
    assert_eq!(
        strip_bidi(&note(&h)),
        "The drawing changed while the data was being read — run the refresh again"
    );

    h.get_by_label("Refresh").click();
    h.step();
    assert!(h.state().debug_data_refresh_for_test());
    settle_refresh(&mut h);
    assert_eq!(
        owner(&h),
        Some("Review".into()),
        "the refresh run again on the quiet document lands"
    );
}

/// A live text draft when the reads land (CodeRabbit round 4). The
/// planner reads the COMMITTED document, so a draft typed into a
/// linked shape while the source is in the air must not sit on top
/// of the refresh — committed later, it would write its stale text
/// over what the refresh wrote. The draft commits FIRST, the rule
/// every document operation follows, and that is the discriminator:
/// a typed draft moves the revision, and the read lands as stale with
/// the draft intact; an untouched draft is no edit, and the refresh
/// lands.
#[test]
fn refresh_landing_commits_a_live_text_draft_first() {
    let tmp = tempfile::tempdir().unwrap();
    let (linked, csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);
    open_window(&mut h);
    std::fs::write(&csv, "Step_ID,Owner\n100,Review\n200,\n").unwrap();
    type_source(&mut h, &csv);

    // Typed while the source is being read.
    h.get_by_label("Refresh").click();
    h.step();
    assert!(
        h.state().debug_data_refresh_for_test(),
        "the read is in the air"
    );
    h.state_mut()
        .debug_begin_text_edit_for_test(1, "typed during the read");
    assert!(
        h.state().debug_text_edit().is_some(),
        "the draft is live under the read"
    );
    assert_eq!(owner(&h), Some("Draft".into()), "nothing applied yet");
    settle_refresh(&mut h);
    assert_eq!(
        h.state().debug_shape_text(1).as_deref(),
        Some("typed during the read"),
        "the draft committed — kept, not discarded"
    );
    assert!(
        h.state().debug_text_edit().is_none(),
        "the editor closed with its commit"
    );
    assert_eq!(
        owner(&h),
        Some("Draft".into()),
        "the refresh was not applied over the edit"
    );
    assert_eq!(
        strip_bidi(&note(&h)),
        "The drawing changed while the data was being read — run the refresh again"
    );

    // An open editor whose draft IS the shape's text is no edit: the
    // refresh lands, and nothing is left to commit over it later.
    let text = h.state().debug_shape_text(1).unwrap();
    h.get_by_label("Refresh").click();
    h.step();
    assert!(h.state().debug_data_refresh_for_test());
    h.state_mut().debug_begin_text_edit_for_test(1, &text);
    assert!(h.state().debug_text_edit().is_some());
    settle_refresh(&mut h);
    assert_eq!(
        owner(&h),
        Some("Review".into()),
        "an untouched draft did not hold the refresh back"
    );
    assert!(
        h.state().debug_text_edit().is_none(),
        "the editor closed before the landing"
    );
    assert_eq!(h.state().debug_shape_text(1), Some(text));
}

/// The nav bar reveals the row it selects: on a grid taller than the
/// window, Last scrolls the final row into view — vertically, the
/// columns keeping their x.
#[test]
fn navigation_scrolls_the_selected_row_into_view() {
    let tmp = tempfile::tempdir().unwrap();
    let (package, _csv) = common::recordset_fixture(tmp.path(), 80);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, package);
    open_window(&mut h);
    // The grid's viewport ends where the window's action bar starts.
    let viewport_bottom = h.get_by_label("Close").rect().top();
    let last_row = |h: &Harness<'_, App>| -> Option<egui::Rect> {
        use egui_kittest::kittest::Queryable;
        h.query_all_by_role_and_label(egui::Role::GridCell, "8000")
            .next()
            .map(|n| n.rect())
    };
    // The rows are virtualized: the tree holds the visible slice of
    // the eighty, never the table.
    let laid_out = h.query_all_by_role(egui::Role::Row).count();
    assert!(
        laid_out > 0 && laid_out < 40,
        "only the visible rows are laid out: {laid_out} of 80"
    );
    // Eighty rows do not fit: the last one is out of the tree.
    assert!(
        last_row(&h).is_none_or(|r| r.top() >= viewport_bottom),
        "the last row starts out of view: {:?}",
        last_row(&h)
    );
    let first_x = cells(&h)[0].1.left();
    h.get_by_label("Last row").click();
    // The reveal asks one frame after the click and egui animates the
    // scroll there: step until the row comes into the tree.
    let mut shown = None;
    for _ in 0..8 {
        h.run();
        if let Some(r) = last_row(&h) {
            shown = Some(r);
            break;
        }
    }
    let shown = shown.expect("the last row scrolled into the tree");
    assert!(
        shown.top() < viewport_bottom && shown.bottom() <= viewport_bottom + 0.5,
        "the last row is in view: {shown:?} (viewport bottom {viewport_bottom})"
    );
    assert_eq!(current_row(&h), Some(80));
    // Vertically only: the columns keep their x.
    assert_eq!(cells(&h)[0].1.left(), first_x);
    // Back to the first row: row 100 itself, whole, between the
    // header and the action bar.
    h.get_by_label("First row").click();
    use egui_kittest::kittest::Queryable;
    let mut row_100 = None;
    for _ in 0..8 {
        h.run();
        if let Some(n) = h
            .query_all_by_role_and_label(egui::Role::GridCell, "100")
            .next()
        {
            row_100 = Some(n.rect());
            break;
        }
    }
    assert_eq!(current_row(&h), Some(1));
    let row_100 = row_100.expect("row 100 scrolled back into the tree");
    let header_bottom = h
        .query_all_by_role(egui::Role::ColumnHeader)
        .next()
        .map(|n| n.rect().bottom())
        .expect("the header row");
    assert!(
        row_100.top() >= header_bottom - 0.5 && row_100.bottom() <= viewport_bottom + 0.5,
        "row 100 lies whole in view: {row_100:?} (header bottom {header_bottom}, viewport bottom {viewport_bottom})"
    );
}

/// The reference's row-selector tooltip: hovering a row's gutter names
/// the drag-to-link gesture — in the reference's own sentence, marked
/// planned the way every unbacked command's tip is (no engine behind
/// it yet: rows do not drag, and the tip says so); the rest of the row
/// shows no such tip.
#[test]
fn gutter_hover_shows_the_row_selector_tooltip() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let (linked, _csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);
    open_window(&mut h);
    let row = h
        .get_by_role_and_label(egui::Role::Row, "100, Draft")
        .rect();
    let tip = |h: &Harness<'_, App>| {
        frame_texts(h).iter().any(|t| {
            strip_bidi(t)
                == "Drag rows onto the page to link data to existing shapes or to add new linked shapes — planned"
        })
    };
    assert!(!tip(&h), "nothing hovered, no tooltip");
    // The gutter is the row's reading-start edge — the left under LTR.
    // egui waits out its tooltip delay (0.5 s) while the pointer rests.
    h.event(egui::Event::PointerMoved(egui::pos2(
        row.left() + 8.0,
        row.center().y,
    )));
    let mut shown = false;
    for _ in 0..6 {
        h.run();
        if tip(&h) {
            shown = true;
            break;
        }
    }
    assert!(shown, "the row-selector tooltip shows over the gutter");
    // Past the table the row is still the row's node, but not its
    // gutter: the tooltip goes.
    h.event(egui::Event::PointerMoved(egui::pos2(
        row.right() - 8.0,
        row.center().y,
    )));
    h.run();
    h.run();
    assert!(!tip(&h), "the gutter's tooltip is the gutter's alone");
}

/// #604's W2.9d gate, read in the window: a row whose bound shape was
/// edited LOCALLY keeps that edit when its source changes underneath
/// it — W2.7's reconcile, the default mode — and is flagged for it:
/// the gutter's hover names the conflict where an unflagged row's
/// names the drag gesture. The local edit is the Shape Data dialog's
/// commit, one command through the editing layer; one undo takes the
/// refresh back off the document.
#[test]
fn refresh_flags_a_locally_edited_row_and_keeps_the_edit() {
    use egui_kittest::kittest::{NodeT, Queryable};
    let tmp = tempfile::tempdir().unwrap();
    let (linked, csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);
    open_window(&mut h);

    // The author edits the bound value locally; the source moves on.
    assert!(
        h.state_mut()
            .debug_set_prop_value_for_test(1, "_VisDM_Owner", "Local edit"),
        "the shape carries the linked row"
    );
    assert_eq!(owner(&h), Some("Local edit".into()));
    std::fs::write(&csv, "Step_ID,Owner\n100,Review\n200,\n").unwrap();
    type_source(&mut h, &csv);
    h.get_by_label("Refresh").click();
    settle_refresh(&mut h);

    // Reconcile: the local edit stands.
    assert_eq!(
        owner(&h),
        Some("Local edit".into()),
        "a locally-edited binding is not clobbered"
    );

    // A row's gutter tooltip, after the pointer rests there (egui
    // waits out its tooltip delay): the row's reading-start edge.
    let gutter_tip = |h: &mut Harness<'_, App>, key: &str| -> String {
        let row = h
            .query_all_by_role(egui::Role::Row)
            .find(|n| {
                n.accesskit_node()
                    .label()
                    .unwrap_or_default()
                    .starts_with(key)
            })
            .unwrap_or_else(|| panic!("the row keyed {key}"))
            .rect();
        h.event(egui::Event::PointerMoved(egui::pos2(
            row.left() + 8.0,
            row.center().y,
        )));
        let mut tip = String::new();
        for _ in 0..8 {
            h.run();
            tip = frame_texts(h)
                .into_iter()
                .find(|t| {
                    t.starts_with("Refresh conflict") || t.starts_with("Drag rows onto the page")
                })
                .unwrap_or_default();
            if !tip.is_empty() {
                break;
            }
        }
        strip_bidi(&tip)
    };
    // The flagged row's gutter names the conflict; the other row's
    // still names the drag gesture.
    assert_eq!(
        gutter_tip(&mut h, "100"),
        "Refresh conflict — the linked shape carries local edits, kept by reconcile",
        "the locally-edited row is flagged"
    );
    assert!(
        gutter_tip(&mut h, "200").starts_with("Drag rows onto the page"),
        "an unedited row keeps the row-selector tip"
    );

    // One undo takes the refresh — its snapshot rewrite AND its flag
    // list — back off the document; the local edit was never the
    // refresh's to undo.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        owner(&h),
        Some("Local edit".into()),
        "the local edit stands"
    );
    assert!(
        gutter_tip(&mut h, "100").starts_with("Drag rows onto the page"),
        "the flag went with the refresh"
    );
}

/// #604 W2.9d's gate: the chooser — Refresh Data… lists the
/// document's recordsets, all checked, beside the source Refresh
/// would re-read; Refresh runs the checked ones through the W2.8
/// flight (no control anywhere sets the conflict mode — the recordset's
/// stored one governs), and one undo reverts the batch.
#[test]
fn refresh_data_chooser_lists_and_refreshes_the_checked() {
    let tmp = tempfile::tempdir().unwrap();
    let (linked, csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);
    h.state_mut()
        .debug_set_data_source_for_test(1, &csv.display().to_string(), "");
    std::fs::write(&csv, "Step_ID,Owner\n100,Review\n200,\n").unwrap();

    let bottom = open_refresh_all_menu(&mut h);
    menu_entry(&h, bottom, "Refresh Data…").click();
    h.run();
    assert_text(&h, "Refresh Data");
    // The recordset row: its checkbox names it, the source it would
    // re-read sits beside it.
    assert_text(&h, "steps");
    assert_text(&h, &csv.display().to_string());

    h.get_by_label("Refresh").click();
    h.step();
    assert!(
        h.state().debug_data_refresh_for_test(),
        "the checked recordset's read is in the air"
    );
    settle_refresh(&mut h);
    assert_eq!(
        owner(&h),
        Some("Review".into()),
        "the checked recordset was re-read and the change applied"
    );
    assert_eq!(
        strip_bidi(h.state().debug_status()),
        "Data refreshed — 1 of 1 recordsets"
    );
    // One undo reverts the batch.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(owner(&h), Some("Draft".into()));
}

/// Nothing checked: Refresh is inert and the chooser stands. It is a
/// modal of the Data Selector's tier — a document shortcut behind it
/// stands down, and Esc is Cancel.
#[test]
fn refresh_data_chooser_unchecked_is_inert_and_escape_cancels() {
    let tmp = tempfile::tempdir().unwrap();
    let (linked, csv) = linked_fixture(&tmp);
    let mut h = harness_with_blank();
    h.run();
    open_file(&mut h, linked);
    h.state_mut()
        .debug_set_data_source_for_test(1, &csv.display().to_string(), "");
    std::fs::write(&csv, "Step_ID,Owner\n100,Review\n200,\n").unwrap();

    let bottom = open_refresh_all_menu(&mut h);
    menu_entry(&h, bottom, "Refresh Data…").click();
    h.run();
    assert_text(&h, "Refresh Data");
    // A document shortcut behind the modal does nothing (the tier's
    // own rule — Ctrl+Z must not reach the drawing).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_text(&h, "Refresh Data");
    assert_eq!(owner(&h), Some("Draft".into()));

    // Uncheck the only recordset: Refresh has nothing to run.
    h.get_by_label("steps").click();
    h.run();
    h.get_by_label("Refresh").click();
    h.run();
    assert_text(&h, "Refresh Data");
    assert!(!h.state().debug_data_refresh_for_test(), "nothing ran");
    assert_eq!(owner(&h), Some("Draft".into()));

    // Esc cancels: the chooser goes, its draft with it.
    h.key_press(egui::Key::Escape);
    h.run();
    assert_no_text(&h, "Refresh the checked recordsets");
    assert_eq!(owner(&h), Some("Draft".into()));
}
