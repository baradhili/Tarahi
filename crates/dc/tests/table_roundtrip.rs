//! #475 S11: the table representation round-trips through the v0.2
//! write path. A table is one `Type='Group'` shape of plain cell
//! members with the grid as named `User` rows — standard VSDX
//! constructs only — so save → reload must preserve it exactly:
//! canonical XML of re-serialized parts, byte equality of untouched
//! parts, model and render equality (`dc roundtrip --verify`'s
//! contract, [`dc::roundtrip::verify_roundtrip`]).
//!
//! The fixture — `corpus/synthetic/table_nondefault_lanes.vsdx`,
//! built by the committed generator in dc-ui's tables suite —
//! carries NON-default lanes (1.25 in columns × 0.5 in rows against
//! the grid reader's 0.9 / 0.35 defaults), so a lane row dropped
//! anywhere on the write path re-derives a visibly different grid
//! instead of the default invisibly.

use vsdx::model::{Shape, SheetChild};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../corpus/synthetic/table_nondefault_lanes.vsdx"
);

/// One named `User` row's Value text on a shape's sheet.
fn user_value(s: &Shape, name: &str) -> Option<String> {
    s.sheet.children.iter().find_map(|c| match c {
        SheetChild::Section(sec) if sec.name == "User" => sec
            .rows
            .iter()
            .find(|r| r.n.as_deref() == Some(name) && !r.is_deleted())
            .and_then(|r| r.cell("Value").and_then(|c| c.v.clone())),
        _ => None,
    })
}

/// The fixture's table group — the one top-level shape the generator
/// inserted.
fn table(doc: &vsdx::Document) -> &Shape {
    let shapes = &doc.pages[0].shapes;
    assert_eq!(shapes.len(), 1, "the fixture carries one top-level shape");
    let t = &shapes[0];
    assert_eq!(t.type_.as_deref(), Some("Group"));
    t
}

#[test]
fn table_with_nondefault_lanes_round_trips() {
    let f1 = std::path::Path::new(FIXTURE);
    let doc = vsdx::parse::parse(f1).unwrap();

    // The fixture contract the dropped-row guard depends on: a 3×3
    // grid whose every lane is non-default, framed by nine members.
    let t = table(&doc);
    assert_eq!(user_value(t, "Rows").as_deref(), Some("3"));
    assert_eq!(user_value(t, "Cols").as_deref(), Some("3"));
    for i in 0..3 {
        assert_eq!(
            user_value(t, &format!("RowH.{i}")).as_deref(),
            Some("0.500000"),
            "RowH.{i} is the non-default 0.5 in"
        );
        assert_eq!(
            user_value(t, &format!("ColW.{i}")).as_deref(),
            Some("1.250000"),
            "ColW.{i} is the non-default 1.25 in"
        );
    }
    assert_eq!(t.sub_shapes.len(), 9);

    // The round-trip leg: re-write the package from the model and
    // verify — canonical XML, byte equality of untouched parts,
    // `same_model`, render equality.
    let tmp = tempfile::tempdir().unwrap();
    let f2 = tmp.path().join("roundtrip.vsdx");
    vsdx::write::save(&doc, &f2).unwrap();
    dc::roundtrip::verify_roundtrip(&doc, f1, &f2).expect("round-trip verifies");

    // And the property S11 is named for, read off the reloaded file:
    // the grid rows are all still there with their non-default
    // values (`same_model` above already proves the whole model
    // identical; this asserts the lane rows by name).
    let back = vsdx::parse::parse(&f2).unwrap();
    let t2 = table(&back);
    assert_eq!(user_value(t2, "Rows").as_deref(), Some("3"));
    assert_eq!(user_value(t2, "RowH.0").as_deref(), Some("0.500000"));
    assert_eq!(user_value(t2, "ColW.2").as_deref(), Some("1.250000"));
}
