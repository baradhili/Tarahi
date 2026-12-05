//! kittest coverage for #361: the Open-and-Repair open path — a
//! plain open of a corrupted package fails with a status note (the
//! pre-existing behavior), the repair flight salvages the document
//! (malformed page part dropped, the page opens empty) and arms the
//! repair report, and a healthy file through the same repair path
//! opens with no report at all.

mod common;

use dc_ui::app::App;
use egui_kittest::Harness;

fn harness_with(app: App) -> Harness<'static, App> {
    dc_ui::svgimg::pin_determinism_for_tests();
    Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        )
}

/// A one-page package whose page part is MALFORMED XML — the parse
/// fails outright (the whole document refuses to open), the repair
/// pass drops the part and the page opens empty. Built with the same
/// zip layout as the other fixtures (no Microsoft content).
fn malformed_page_package(dir: &std::path::Path, file_name: &str) -> std::path::PathBuf {
    use std::io::Write as _;
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
</Types>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let document = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets><StyleSheet ID='0' NameU='No Style'>
  <Cell N='LineWeight' V='0.01041666666666667'/>
</StyleSheet></StyleSheets>
</VisioDocument>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</Relationships>"#;
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/>
  <Cell N='PageHeight' V='11.0'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;
    let pages_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#;
    // Truncated mid-tag: no XML reader accepts this.
    let page1 = r#"<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main'>
<Shapes><Shape ID='1'"#;

    let path = dir.join(file_name);
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    let parts: Vec<(&str, &str)> = vec![
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("visio/document.xml", document),
        ("visio/_rels/document.xml.rels", doc_rels),
        ("visio/pages/pages.xml", pages),
        ("visio/pages/_rels/pages.xml.rels", pages_rels),
        ("visio/pages/page1.xml", page1),
    ];
    for (name, data) in &parts {
        w.start_file(*name, opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap();
    path
}

#[test]
fn plain_open_of_the_corrupted_package_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = malformed_page_package(dir.path(), "corrupt.vsdx");
    let mut app = App::with_doc_opt(None);
    app.debug_load_sync_for_test(&path);
    assert!(
        !app.debug_doc_open(),
        "the malformed page part refuses the open"
    );
    assert!(
        common::strip_bidi(app.debug_status()).contains("open failed"),
        "status: {}",
        app.debug_status()
    );
}

#[test]
fn open_and_repair_lands_the_document_and_arms_the_report() {
    let dir = tempfile::tempdir().unwrap();
    let path = malformed_page_package(dir.path(), "corrupt.vsdx");
    let mut app = App::with_doc_opt(None);
    app.debug_load_repair_sync_for_test(&path);
    assert!(app.debug_doc_open(), "the repair flight salvaged the open");
    // The page opened EMPTY (its malformed part was dropped), the
    // status counts the repair, and the report lists it.
    assert_eq!(app.debug_page_count_for_test(), 1);
    // The salvage exists only in memory (the file is untouched) —
    // the document lands DIRTY so a close asks to save instead of
    // silently dropping it (CodeRabbit; the #213 restore precedent).
    assert!(app.debug_dirty(), "a repaired open lands dirty");
    assert!(
        common::strip_bidi(app.debug_status()).contains("repair"),
        "status: {}",
        app.debug_status()
    );
    let report = app.debug_repair_report_for_test();
    // Three repairs: the malformed part dropped, its stale content-
    // type override removed, then the page rel that pointed at it
    // pruned.
    assert_eq!(report.len(), 3, "applied repairs: {report:?}");
    assert_eq!(report[0], "visio/pages/page1.xml", "the dropped part");
    assert_eq!(report[1], "visio/pages/page1.xml", "the stale override");
    assert_eq!(
        report[2], "visio/pages/_rels/pages.xml.rels",
        "the pruned rel"
    );
    // The shell frames with the report modal up — the report renders
    // over whatever view is current.
    let mut h = harness_with(app);
    h.run();
    assert!(h.state().debug_doc_open());
}

#[test]
fn a_healthy_file_through_the_repair_path_opens_without_a_report() {
    let dir = tempfile::tempdir().unwrap();
    let path = common::shell_fixture(dir.path());
    let mut app = App::with_doc_opt(None);
    app.debug_load_repair_sync_for_test(&path);
    assert!(app.debug_doc_open());
    assert!(!app.debug_dirty(), "a healthy open stays clean");
    // No repair was needed — no report, and the plain opened status.
    assert!(
        app.debug_repair_report_for_test().is_empty(),
        "a healthy open never claims repairs"
    );
    assert!(
        common::strip_bidi(app.debug_status()).starts_with("opened"),
        "status: {}",
        app.debug_status()
    );
}
