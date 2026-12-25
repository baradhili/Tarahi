//! The #616 command-door guards: every user-text-bearing command
//! refuses a character XML 1.0 cannot encode (naming its `U+XXXX`)
//! BEFORE any mutation lands, so a refused edit leaves the model
//! untouched and nothing reaches the writer. The writer-side backstop
//! has its own test in vsdx's synthetic suite; the CLI leg lives in
//! `crates/dc/tests/cli.rs`.

use dc_core::commands::{
    AddLayer, AddPage, RenameLayer, RenamePage, ReplaceTextRange, RowSel, SetCell, SetGluedCell,
    SetRowCell, SetText,
};
use dc_core::{Editor, Scope};

/// A blank editor with one plain shape — the door targets.
fn blank_with_shape() -> (Editor, i64, i64) {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let id = dc_core::commands::next_shape_id(&ed.doc, page);
    let mut shape = vsdx::model::Shape {
        id,
        type_: Some("Shape".into()),
        ..vsdx::model::Shape::default()
    };
    for (n, v) in [
        ("PinX", "1"),
        ("PinY", "1"),
        ("Width", "1"),
        ("Height", "1"),
        ("LocPinX", "0.5"),
        ("LocPinY", "0.5"),
    ] {
        shape.sheet.set_cell(n, vsdx::Cell::value(v));
    }
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape,
    })
    .expect("add the shape");
    (ed, page, id)
}

fn shape_text(ed: &Editor, page: i64, sid: i64) -> Option<String> {
    ed.doc
        .pages
        .iter()
        .find(|p| p.id == page)
        .unwrap()
        .shapes
        .iter()
        .find(|s| s.id == sid)
        .unwrap()
        .sheet
        .text
        .clone()
}

#[test]
fn set_text_refuses_an_illegal_character_and_changes_nothing() {
    let (mut ed, page, sid) = blank_with_shape();
    let scope = Scope::Shape { page, shape: sid };

    let err = ed
        .apply(SetText::new(scope.clone(), "bad \u{1} char"))
        .expect_err("the door refuses a C0 control");
    assert!(
        err.to_string().contains("U+0001"),
        "the refusal names the character: {err}"
    );
    assert_eq!(
        shape_text(&ed, page, sid),
        None,
        "the refused edit changed nothing"
    );

    // U+FFFE is the same refusal class (the noncharacters).
    let err = ed
        .apply(SetText::new(scope.clone(), "x\u{FFFE}y"))
        .expect_err("the door refuses a noncharacter");
    assert!(
        err.to_string().contains("U+FFFE"),
        "the refusal names the character: {err}"
    );

    // Tab, LF and CR stay legal — the writer escapes them.
    ed.apply(SetText::new(scope.clone(), "tab\tnewline\nnl"))
        .expect("legal control characters apply");

    // A refusal must not poison the undo history: the next legal edit
    // applies and undo returns to the pre-edit state.
    ed.apply(SetText::new(scope.clone(), "first")).unwrap();
    ed.apply(SetText::new(scope.clone(), "second")).unwrap();
    ed.undo().unwrap();
    assert_eq!(shape_text(&ed, page, sid), Some("first".into()));
}

#[test]
fn replace_text_range_refuses_the_replacement() {
    let (mut ed, page, sid) = blank_with_shape();
    let scope = Scope::Shape { page, shape: sid };
    ed.apply(SetText::new(scope.clone(), "hello world"))
        .unwrap();

    let err = ed
        .apply(ReplaceTextRange::new(scope.clone(), 6, 5, "w\u{1}orld"))
        .expect_err("the door refuses the replacement");
    assert!(
        err.to_string().contains("U+0001"),
        "the refusal names the character: {err}"
    );
    assert_eq!(
        shape_text(&ed, page, sid),
        Some("hello world".into()),
        "the refused splice changed nothing"
    );
}

#[test]
fn set_cell_refuses_an_illegal_value_or_formula() {
    let (mut ed, page, sid) = blank_with_shape();
    let scope = Scope::Shape { page, shape: sid };

    let err = ed
        .apply(SetCell::new(
            scope.clone(),
            "Comment",
            vsdx::Cell::value("ce\u{1}ll"),
        ))
        .expect_err("the door refuses an illegal V");
    assert!(
        err.to_string().contains("U+0001"),
        "the refusal names the character: {err}"
    );

    // A legal V with an illegal F refuses on the formula.
    let mut cell = vsdx::Cell::value("0.5");
    cell.f = Some("Width+\u{7}\"x\"".into());
    let err = ed
        .apply(SetCell::new(scope.clone(), "Comment", cell))
        .expect_err("the door refuses an illegal F");
    assert!(
        err.to_string().contains("U+0007"),
        "the refusal names the character: {err}"
    );

    let sh = ed
        .doc
        .pages
        .iter()
        .find(|p| p.id == page)
        .unwrap()
        .shapes
        .iter()
        .find(|s| s.id == sid)
        .unwrap();
    assert!(
        sh.sheet.cell("Comment").is_none(),
        "the refused writes changed nothing"
    );

    ed.apply(SetCell::new(scope, "Comment", vsdx::Cell::value("plain")))
        .expect("a legal cell applies");
}

#[test]
fn set_glued_cell_refuses_like_set_cell() {
    let (mut ed, page, sid) = blank_with_shape();
    let scope = Scope::Shape { page, shape: sid };
    let err = ed
        .apply(SetGluedCell::new(
            scope,
            "Comment",
            vsdx::Cell::value("gl\u{15}ue"),
        ))
        .expect_err("the glue door refuses too");
    assert!(
        err.to_string().contains("U+0015"),
        "the refusal names the character: {err}"
    );
}

#[test]
fn set_row_cell_refuses_the_value_and_the_names() {
    let (mut ed, page, sid) = blank_with_shape();
    let scope = Scope::Shape { page, shape: sid };

    // An illegal cell VALUE on a User row.
    let err = ed
        .apply(SetRowCell::new(
            scope.clone(),
            "User",
            0,
            RowSel::Named("Foo".into()),
            "Value",
            vsdx::Cell::value("ro\u{1}w"),
        ))
        .expect_err("the door refuses an illegal V");
    assert!(
        err.to_string().contains("U+0001"),
        "the refusal names the character: {err}"
    );

    // An illegal SECTION name (it materializes on first edit).
    let err = ed
        .apply(SetRowCell::new(
            scope.clone(),
            "Us\u{2}er",
            0,
            RowSel::Named("Foo".into()),
            "Value",
            vsdx::Cell::value("1"),
        ))
        .expect_err("the door refuses an illegal section name");
    assert!(
        err.to_string().contains("U+0002"),
        "the refusal names the character: {err}"
    );

    // An illegal named-ROW name.
    let err = ed
        .apply(SetRowCell::new(
            scope,
            "User",
            0,
            RowSel::Named("Fo\u{3}o".into()),
            "Value",
            vsdx::Cell::value("1"),
        ))
        .expect_err("the door refuses an illegal row name");
    assert!(
        err.to_string().contains("U+0003"),
        "the refusal names the character: {err}"
    );

    let sh = ed
        .doc
        .pages
        .iter()
        .find(|p| p.id == page)
        .unwrap()
        .shapes
        .iter()
        .find(|s| s.id == sid)
        .unwrap();
    assert!(
        sh.sheet
            .children
            .iter()
            .all(|c| !matches!(c, vsdx::model::SheetChild::Section(s) if s.name == "User")),
        "no User section was materialized by the refused writes"
    );
}

#[test]
fn page_name_doors_refuse_illegal_names() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let name0 = ed.doc.pages[0].name.clone();

    let err = ed
        .apply(RenamePage::new(page, "pg\u{1}name"))
        .expect_err("RenamePage refuses");
    assert!(
        err.to_string().contains("U+0001"),
        "the refusal names the character: {err}"
    );
    assert_eq!(
        ed.doc.pages[0].name, name0,
        "the refused rename changed nothing"
    );

    let err = ed
        .apply(AddPage::new("p\u{1}ge"))
        .expect_err("AddPage refuses");
    assert!(
        err.to_string().contains("U+0001"),
        "the refusal names the character: {err}"
    );
    assert_eq!(
        ed.doc.pages.len(),
        1,
        "no page was added by the refused command"
    );

    // The legal spellings still work.
    ed.apply(RenamePage::new(page, "Renamed")).unwrap();
    ed.apply(AddPage::new("Second")).unwrap();
    assert_eq!(ed.doc.pages.len(), 2);
}

#[test]
fn layer_name_doors_refuse_illegal_names() {
    let mut ed = Editor::new_blank();
    let page = ed.doc.pages[0].id;

    let err = ed
        .apply(AddLayer::new(page, "ly\u{1}r"))
        .expect_err("AddLayer refuses");
    assert!(
        err.to_string().contains("U+0001"),
        "the refusal names the character: {err}"
    );
    assert!(
        ed.doc.pages[0]
            .sheet()
            .is_none_or(|s| s.section("Layer", 0).is_none()),
        "no Layer section was materialized by the refused add"
    );

    ed.apply(AddLayer::new(page, "legal")).unwrap();
    let err = ed
        .apply(RenameLayer::new(page, 0, "ren\u{1}amed"))
        .expect_err("RenameLayer refuses");
    assert!(
        err.to_string().contains("U+0001"),
        "the refusal names the character: {err}"
    );

    let sheet = ed.doc.pages[0].sheet().unwrap();
    let name = sheet.section("Layer", 0).unwrap().rows[0]
        .cell("Name")
        .and_then(|c| c.v.clone());
    assert_eq!(
        name.as_deref(),
        Some("legal"),
        "the refused rename changed nothing"
    );
}

#[test]
fn the_cell_name_refuses_at_all_three_doors() {
    // #616 review (PR #646): the NAME is text too — it becomes the
    // `N` attribute the writer emits verbatim.
    let (mut ed, page, sid) = blank_with_shape();
    let scope = Scope::Shape { page, shape: sid };

    let err = ed
        .apply(SetCell::new(
            scope.clone(),
            "Com\u{1}ment",
            vsdx::Cell::value("x"),
        ))
        .expect_err("SetCell refuses an illegal name");
    assert!(
        err.to_string().contains("U+0001"),
        "the refusal names the character: {err}"
    );

    let err = ed
        .apply(SetGluedCell::new(
            scope.clone(),
            "Com\u{1}ment",
            vsdx::Cell::value("x"),
        ))
        .expect_err("SetGluedCell refuses an illegal name too");
    assert!(
        err.to_string().contains("U+0001"),
        "the refusal names the character: {err}"
    );

    let err = ed
        .apply(SetRowCell::new(
            scope,
            "User",
            0,
            RowSel::Named("Foo".into()),
            "Val\u{2}ue",
            vsdx::Cell::value("1"),
        ))
        .expect_err("SetRowCell refuses an illegal cell name");
    assert!(
        err.to_string().contains("U+0002"),
        "the refusal names the character: {err}"
    );

    let sh = ed
        .doc
        .pages
        .iter()
        .find(|p| p.id == page)
        .unwrap()
        .shapes
        .iter()
        .find(|s| s.id == sid)
        .unwrap();
    // The refused writes changed nothing REAL: the sheet still
    // carries exactly the geometry cells it started with (a
    // "Comment"-only probe would pass even if "Com\u{1}ment" had
    // been written), and the refused SetRowCell materialized neither
    // its section nor its row.
    assert!(
        sh.sheet
            .children
            .iter()
            .all(|c| !matches!(c, vsdx::model::SheetChild::Section(s) if s.name == "User")),
        "no User section was materialized by the refused SetRowCell"
    );
    assert!(
        sh.sheet.children.len() == 6,
        "the sheet still carries only its six geometry cells: {:?}",
        sh.sheet
            .children
            .iter()
            .map(|c| match c {
                vsdx::model::SheetChild::Cell(n, _) => n.as_str(),
                vsdx::model::SheetChild::Section(_) => "section",
                vsdx::model::SheetChild::Raw(_) => "raw",
            })
            .collect::<Vec<_>>()
    );
}
