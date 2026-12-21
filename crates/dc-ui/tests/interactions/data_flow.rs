//! #604 W2.9e's tier-1 end-to-end gate: the ribbon-driven flow over
//! the whole stack — Quick Import embeds a CSV as one undoable batch
//! (W2.9a), Link Data to Shapes binds a column by key (W2.9b),
//! Refresh Data… takes the source's change through the binding
//! (W2.9d over W2.6/W2.8), and the round trip — Save As, reopen —
//! keeps the bindings.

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

/// Show the Data tab (the switch renders a frame after the click).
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

/// Wait out an import flight (the W2.9a suite's own discipline).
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

/// Wait out a refresh flight (the W2.8 suite's own discipline).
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

/// The ribbon's Refresh All button — the topmost node of that name.
fn refresh_all_button(h: &Harness<'_, App>) -> egui::Rect {
    h.get_all_by_label("Refresh All")
        .map(|n| n.rect())
        .min_by(|a, b| a.top().total_cmp(&b.top()))
        .expect("the ribbon's Refresh All button")
}

/// Open the Data tab's Refresh All menu and leave it open; returns
/// the button's bottom edge.
fn open_refresh_all_menu(h: &mut Harness<'_, App>) -> f32 {
    show_data_tab(h);
    for _ in 0..3 {
        let bottom = refresh_all_button(h).bottom();
        h.get_all_by_label("Refresh All")
            .find(|n| n.rect().bottom() == bottom)
            .expect("the ribbon's Refresh All button")
            .click();
        h.run();
        if frame_texts(h).iter().any(|t| t == "AutoLink After Refresh") {
            return bottom;
        }
    }
    panic!("the Refresh All menu did not open");
}

/// The Refresh All menu's own entry for `label` — the one below the
/// ribbon button.
fn menu_entry<'a>(h: &'a Harness<'_, App>, bottom: f32, label: &'a str) -> egui_kittest::Node<'a> {
    h.get_all_by_label(label)
        .find(|n| n.rect().top() >= bottom)
        .unwrap_or_else(|| panic!("the menu's {label:?} entry"))
}

/// The tier-1 gate, ribbon-driven end to end.
#[test]
fn quick_import_link_refresh_and_round_trip() {
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    // One keyed shape, no recordset: Quick Import's landing document.
    let package = common::keyed_shapes_package(tmp.path(), "flow-base", &["100"]);
    open_file(&mut h, package);
    let csv = tmp.path().join("flow.csv");
    std::fs::write(&csv, "Step_ID,Owner\n100,Draft\n").unwrap();

    // 1. Ribbon ▸ Data ▸ Quick Import: the CSV embeds, one batch.
    show_data_tab(&mut h);
    h.get_by_label("Quick Import").click();
    h.run();
    assert_text(&h, "Data Selector");
    h.state_mut().preset_file_dialog_for_test(Some(csv.clone()));
    h.get_by_label("Browse…").click();
    // The preset picker still resolves on a worker thread: wait for
    // the picked source to reach the page's field, not a frame count
    // (CodeRabbit round on PR #614 — Done is disabled until it does).
    {
        let want = csv.display().to_string();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while h.state().debug_quick_import_source_for_test() != Some((want.clone(), String::new()))
        {
            assert!(
                std::time::Instant::now() < deadline,
                "the picked source never reached the page"
            );
            h.run();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    h.get_by_label("Done").click();
    settle_import(&mut h);
    h.get_by_label("Done").click();
    h.run();
    assert_eq!(
        h.state().debug_data_recordsets_for_test(),
        vec![(1, "flow".to_string())],
        "the imported recordset landed"
    );

    // 2. Name the source in the window the landing opened — the
    // snapshot contract: the author says what the rows re-read.
    assert!(h.state().debug_external_data_open_for_test());
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Source:"),
    )
    .set_text_value_accesskit(&csv.display().to_string());
    h.run();
    // Off the window: the rest of the flow is the ribbon's.
    h.get_by_label("External Data Window").click();
    h.run();
    assert!(!h.state().debug_external_data_open_for_test());

    // 3. Link Data to Shapes: the key column binds the keyed shape.
    h.get_by_label("Link Data to Shapes").click();
    h.run();
    h.get_by_label("Link").click();
    h.run();
    assert_eq!(h.state().debug_row_maps_for_test(), 1);
    assert_eq!(
        h.state().debug_prop_value_for_test(1, "_VisDM_Owner"),
        Some("Draft".to_string())
    );

    // 4. Refresh Data…: the source's change lands through the binding.
    std::fs::write(&csv, "Step_ID,Owner\n100,Review\n").unwrap();
    let bottom = open_refresh_all_menu(&mut h);
    menu_entry(&h, bottom, "Refresh Data…").click();
    h.run();
    assert_text(&h, "Refresh Data");
    h.get_by_label("Refresh").click();
    settle_refresh(&mut h);
    assert_eq!(
        h.state().debug_prop_value_for_test(1, "_VisDM_Owner"),
        Some("Review".to_string()),
        "the refresh wrote the source's change through the binding"
    );

    // 5. The round trip: Save As, reopen — the bindings persist.
    let out = tmp.path().join("flow-out.vsdx");
    h.state_mut().preset_save_as_for_test(Some(out.clone()));
    h.event(egui::Event::ModifiersChanged(
        egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
    ));
    h.event(egui::Event::Key {
        key: egui::Key::S,
        physical_key: Some(egui::Key::S),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
    });
    // The preset Save As picker resolves on a worker thread too —
    // wait for the written file, not a frame count (CodeRabbit round
    // on PR #614).
    {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !out.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "the Save As never wrote the package"
            );
            h.run();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    // The round trip's READ half runs in a FRESH harness: after Save
    // As the editor already claims `out` as its path, so reopening in
    // place would satisfy any path wait without loading a byte
    // (CodeRabbit round on PR #614 — the assertions must inspect the
    // reloaded package, not the editor that wrote it).
    let mut h2 = harness_with_blank();
    h2.run();
    open_file(&mut h2, out);
    assert_eq!(
        h2.state().debug_data_recordsets_for_test(),
        vec![(1, "flow".to_string())],
        "the recordset survived the round trip"
    );
    assert_eq!(
        h2.state().debug_row_maps_for_test(),
        1,
        "the link survived the round trip"
    );
    assert_eq!(
        h2.state().debug_prop_value_for_test(1, "_VisDM_Owner"),
        Some("Review".to_string()),
        "the minted row (and the refresh's write) survived the round trip"
    );
}

/// #605 W3.1's UI gate: Quick Import takes an Excel workbook — the
/// corpus `.xlsx` (the workbook its CSV sibling was exported from)
/// embeds through the same ribbon path a CSV does, and the page asks
/// the workbook's worksheet (the ask a database's table ask became:
/// optional, a one-visible-sheet workbook being its own answer).
#[test]
fn quick_import_from_an_excel_workbook() {
    let mut h = harness_with_blank();
    h.run();
    let tmp = tempfile::tempdir().unwrap();
    let package = common::keyed_shapes_package(tmp.path(), "book-base", &["100"]);
    open_file(&mut h, package);
    let book = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/imported/visio_basic_flowchart_test.xlsx");

    show_data_tab(&mut h);
    h.get_by_label("Quick Import").click();
    h.run();
    assert_text(&h, "Data Selector");
    h.state_mut()
        .preset_file_dialog_for_test(Some(book.clone()));
    h.get_by_label("Browse…").click();
    {
        let want = book.display().to_string();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while h.state().debug_quick_import_source_for_test() != Some((want.clone(), String::new()))
        {
            assert!(
                std::time::Instant::now() < deadline,
                "the picked workbook never reached the page"
            );
            h.run();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    // The workbook ask shows — labeled as the worksheet it is.
    assert!(
        frame_texts(&h).iter().any(|t| t == "Worksheet:"),
        "the workbook source asks its worksheet"
    );
    // One visible worksheet: no name needed — Done stands ready and
    // the import lands the workbook's eight rows.
    h.get_by_label("Done").click();
    settle_import(&mut h);
    h.get_by_label("Done").click();
    h.run();
    assert_eq!(
        h.state().debug_data_recordsets_for_test(),
        vec![(1, "visio_basic_flowchart_test".to_string())],
        "the workbook imported, named for its file stem"
    );
}
