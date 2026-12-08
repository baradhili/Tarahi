use super::snap_glue::set_settings_child;
use super::*;
use crate::opc::Package;

/// #294: a Visio page carries NO inline layout cells — `LineStyle="0"`
/// hands resolution to the "No Style" stylesheet in document.xml
/// (the shipped repro: LineToLineX 0.125, LineJumpFactorX 0.66667
/// on stylesheet 0, nothing on the PageSheet). Reading the
/// PageSheet alone fell back to 1.0 and drew 3× jumps.
#[test]
fn page_layout_cells_resolve_through_the_style_chain() {
    let mut doc = Document::default();
    let mut page = Page::default();
    let mut sheet = Sheet::default();
    sheet.attrs.push(("LineStyle".to_string(), "0".to_string()));
    page.children.push(IndexChild::Sheet {
        tag: "PageSheet".to_string(),
        sheet,
    });
    // NON-default values: the fixture must fail if resolution
    // skipped style 0 and fell through to the Visio defaults (the
    // bare-page case below pins those separately, #294 review).
    let mut style = StyleSheet {
        id: 0,
        ..Default::default()
    };
    style.sheet.set_cell("LineToLineX", Cell::value("0.2"));
    style.sheet.set_cell("LineJumpFactorX", Cell::value("1.5"));
    doc.stylesheets.push(style);
    doc.pages.push(page);

    assert!(
        (doc.page_line_to_line_x(&doc.pages[0]) - 0.2).abs() < 1e-9,
        "LineToLineX comes off the style chain"
    );
    assert!(
        (doc.page_line_jump_factor(&doc.pages[0]) - 1.5).abs() < 1e-9,
        "LineJumpFactorX comes off the style chain"
    );
    let radius =
        doc.page_line_to_line_x(&doc.pages[0]) * doc.page_line_jump_factor(&doc.pages[0]) / 2.0;
    assert!((radius - 0.15).abs() < 1e-9);

    // An inline PageSheet cell wins over the chain (the GUI's jump
    // size dialog writes here).
    doc.pages[0]
        .sheet_mut()
        .unwrap()
        .set_cell("LineJumpFactorX", Cell::value("2"));
    assert!((doc.page_line_jump_factor(&doc.pages[0]) - 2.0).abs() < 1e-9);

    // Attribute-only parent links (#294 review): the schema carries
    // the parent in the StyleSheet's LineStyle ATTRIBUTE as well as
    // the cell — a style without the linking cell used to stop the
    // walk at the fallback.
    let mut chain = Document::default();
    let mut page = Page::default();
    let mut sheet = Sheet::default();
    sheet.attrs.push(("LineStyle".to_string(), "7".to_string()));
    page.children.push(IndexChild::Sheet {
        tag: "PageSheet".to_string(),
        sheet,
    });
    let mut mid = StyleSheet {
        id: 7,
        ..Default::default()
    };
    mid.attrs.push(("LineStyle".to_string(), "8".to_string()));
    let mut top = StyleSheet {
        id: 8,
        ..Default::default()
    };
    top.sheet.set_cell("LineJumpFactorX", Cell::value("2"));
    chain.stylesheets.extend([mid, top]);
    chain.pages.push(page);
    assert!(
        (chain.page_line_jump_factor(&chain.pages[0]) - 2.0).abs() < 1e-9,
        "the attribute parent link continues the walk"
    );

    // An EXPLICIT 0 is a zero-size hop, not the default (#294
    // review) — the overlay skips radius-0 pages.
    doc.pages[0]
        .sheet_mut()
        .unwrap()
        .set_cell("LineJumpFactorX", Cell::value("0"));
    assert_eq!(doc.page_line_jump_factor(&doc.pages[0]), 0.0);

    // Nothing anywhere — Visio's defaults, never 1.0.
    let mut bare = Document::default();
    let mut bare_page = Page::default();
    bare_page.children.push(IndexChild::Sheet {
        tag: "PageSheet".to_string(),
        sheet: Sheet::default(),
    });
    bare.pages.push(bare_page);
    assert!((bare.page_line_to_line_x(&bare.pages[0]) - 0.125).abs() < 1e-9);
    assert!((bare.page_line_jump_factor(&bare.pages[0]) - 2.0 / 3.0).abs() < 1e-9);
}

/// Themed cells without an evaluated theme (Visio 2021 witness,
/// stencil masters dropped into a theme-less drawing):
/// - `F='Inh'` Themed inherits up the style chain, which follows each
///   style's FillStyle/LineStyle attribute (Normal → Theme → No Style);
/// - `THEMEVAL()` Themed takes the No Style value outright;
/// - an instance without style attributes uses its master shape's
///   styles, not No Style.
#[test]
fn themed_cells_and_master_styles_resolve_like_visio() {
    let style = |id: i64, parent: Option<&str>, fill: Option<(&str, Option<&str>)>| {
        let mut st = StyleSheet {
            id,
            ..Default::default()
        };
        if let Some(p) = parent {
            for a in ["LineStyle", "FillStyle", "TextStyle"] {
                st.attrs.push((a.to_string(), p.to_string()));
            }
        }
        if let Some((v, f)) = fill {
            st.sheet.set_cell(
                "FillForegnd",
                Cell {
                    v: Some(v.into()),
                    f: f.map(Into::into),
                    ..Cell::default()
                },
            );
        }
        st
    };
    let mut doc = Document::default();
    doc.stylesheets.extend([
        style(0, None, Some(("1", None))),
        style(6, Some("0"), Some(("Themed", Some("THEMEVAL()")))),
        style(3, Some("6"), None),
        style(22, Some("6"), Some(("#dde2cd", Some("THEMEGUARD(…)")))),
        style(14, Some("6"), Some(("#cabb97", None))),
    ]);
    let shape = |fill_style: Option<i64>| Shape {
        id: 1,
        fill_style,
        ..Shape::default()
    };
    // Normal → Theme (THEMEVAL) → No Style: white, never "Themed".
    let normal = shape(Some(3));
    let v = doc.resolve_cell(&normal, &[], "FillForegnd").unwrap().v;
    assert_eq!(v.as_deref(), Some("1"));
    // A master shape whose own cell is THEMEVAL(): No Style, not the
    // style's cached tint.
    let mut master_root = shape(Some(22));
    master_root.sheet.set_cell(
        "FillForegnd",
        Cell {
            v: Some("Themed".into()),
            f: Some("THEMEVAL()".into()),
            ..Cell::default()
        },
    );
    // A master shape relying on its style: the style's value.
    let tower = shape(Some(14));
    for (id, root) in [(12, master_root), (13, tower)] {
        doc.masters.push(Master {
            id,
            shapes: vec![root],
            ..Master::default()
        });
    }
    let mut box_inst = shape(None);
    box_inst.master = Some(12);
    let v = doc.resolve_cell(&box_inst, &[], "FillForegnd").unwrap().v;
    assert_eq!(v.as_deref(), Some("1"), "THEMEVAL() → No Style");
    let mut tower_inst = shape(None);
    tower_inst.master = Some(13);
    let v = doc.resolve_cell(&tower_inst, &[], "FillForegnd").unwrap().v;
    assert_eq!(
        v.as_deref(),
        Some("#cabb97"),
        "a style-less instance cascades into its master's FillStyle"
    );
}

/// Each kind of cell walks its own parent attribute: a style whose
/// LineStyle, FillStyle and TextStyle attributes name three
/// different parents hands each kind the value of its own parent
/// (Greptile on PR #335: one shared parent could not tell them
/// apart).
#[test]
fn style_parents_are_picked_per_kind_of_cell() {
    let mut doc = Document::default();
    for (id, cell, v) in [
        (31, "LineColor", "#110000"),
        (32, "FillForegnd", "#002200"),
        (33, "TextBkgnd", "#000033"),
    ] {
        let mut st = StyleSheet {
            id,
            ..Default::default()
        };
        // Every parent carries all three cells, so a wrong pick
        // returns a wrong color instead of nothing.
        for other in ["LineColor", "FillForegnd", "TextBkgnd"] {
            let val = if other == cell { v } else { "#ffffff" };
            st.sheet.set_cell(other, Cell::value(val));
        }
        doc.stylesheets.push(st);
    }
    let mut child = StyleSheet {
        id: 30,
        ..Default::default()
    };
    for (attr, parent, cell) in [
        ("LineStyle", "31", "LineColor"),
        ("FillStyle", "32", "FillForegnd"),
        ("TextStyle", "33", "TextBkgnd"),
    ] {
        child.attrs.push((attr.to_string(), parent.to_string()));
        // Themed `Inh`: no value here, the walk goes to the parent.
        child.sheet.set_cell(
            cell,
            Cell {
                v: Some("Themed".into()),
                f: Some("Inh".into()),
                ..Cell::default()
            },
        );
    }
    doc.stylesheets.push(child);
    let s = Shape {
        id: 1,
        line_style: Some(30),
        fill_style: Some(30),
        text_style: Some(30),
        ..Shape::default()
    };
    let v = |n: &str| doc.resolve_cell(&s, &[], n).unwrap().v;
    assert_eq!(v("LineColor").as_deref(), Some("#110000"));
    assert_eq!(v("FillForegnd").as_deref(), Some("#002200"));
    assert_eq!(v("TextBkgnd").as_deref(), Some("#000033"));
}

/// A document whose theme part defines `varColor1`.
fn doc_with_theme() -> Document {
    use std::io::Write;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("[Content_Types].xml", opts).unwrap();
        z.write_all(br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#)
            .unwrap();
        z.start_file("visio/theme/theme1.xml", opts).unwrap();
        z.write_all(
            br#"<a:theme><vt:varColor1><a:srgbClr val="4472C4"/></vt:varColor1></a:theme>"#,
        )
        .unwrap();
        z.finish().unwrap();
    }
    buf.set_position(0);
    Document {
        package: Some(Package::from_reader(buf).unwrap()),
        ..Document::default()
    }
}

/// A Themed `THEMEVAL("VariantColorN")` cell that the document's
/// theme evaluates keeps its formula for the renderer — on the
/// shape, on its master and in a style — instead of falling to the
/// No Style value (Greptile on PR #335). Without that variant it
/// still takes the No Style value.
#[test]
fn evaluable_theme_variants_keep_their_formula() {
    let themed = |f: &str| Cell {
        v: Some("Themed".into()),
        f: Some(f.into()),
        ..Cell::default()
    };
    let mut doc = doc_with_theme();
    // The theme XML is read once and cached on the document.
    assert!(doc.theme_variants.get().is_none());
    assert_eq!(doc.theme_variant_colors(), vec!["#4472C4".to_string()]);
    assert_eq!(doc.theme_variants.get().map(Vec::len), Some(1));
    let mut no_style = StyleSheet::default();
    no_style.sheet.set_cell("FillForegnd", Cell::value("1"));
    let mut theme = StyleSheet {
        id: 6,
        ..Default::default()
    };
    theme
        .sheet
        .set_cell("FillForegnd", themed(r#"THEMEVAL("VariantColor1")"#));
    doc.stylesheets.extend([no_style, theme]);
    let f = |c: Option<Cell>| c.and_then(|c| c.f);
    // On the shape itself.
    let mut s = Shape {
        id: 1,
        ..Shape::default()
    };
    s.sheet
        .set_cell("FillForegnd", themed(r#"THEMEVAL("VariantColor1")"#));
    assert_eq!(
        f(doc.resolve_cell(&s, &[], "FillForegnd")).as_deref(),
        Some(r#"THEMEVAL("VariantColor1")"#)
    );
    assert!(doc
        .resolve_cell_explicit(&s, &[], "FillForegnd")
        .is_some_and(|c| c.is_themed()));
    // In the shape's style.
    let styled = Shape {
        id: 2,
        fill_style: Some(6),
        ..Shape::default()
    };
    assert_eq!(
        f(doc.resolve_cell(&styled, &[], "FillForegnd")).as_deref(),
        Some(r#"THEMEVAL("VariantColor1")"#)
    );
    // A variant the theme does not define: the No Style value.
    s.sheet
        .set_cell("FillForegnd", themed(r#"THEMEVAL("VariantColor5")"#));
    let c = doc.resolve_cell(&s, &[], "FillForegnd").unwrap();
    assert_eq!(c.v.as_deref(), Some("1"));
}

/// A `THEMEVAL()` cell that finds nothing in No Style goes to the
/// terminal defaults; it does not resume the master's or the
/// style's value below it (CodeRabbit on PR #335).
#[test]
fn a_missed_themeval_fallback_does_not_resume_inheritance() {
    let mut doc = Document::default();
    // No Style without a FillForegnd cell; style 14 with a tint.
    doc.stylesheets.push(StyleSheet::default());
    let mut tint = StyleSheet {
        id: 14,
        ..Default::default()
    };
    tint.sheet.set_cell("FillForegnd", Cell::value("#cabb97"));
    doc.stylesheets.push(tint);
    let mut s = Shape {
        id: 1,
        fill_style: Some(14),
        ..Shape::default()
    };
    s.sheet.set_cell(
        "FillForegnd",
        Cell {
            v: Some("Themed".into()),
            f: Some("THEMEVAL()".into()),
            ..Cell::default()
        },
    );
    let builtin = builtin_defaults()
        .iter()
        .find(|(n, _)| *n == "FillForegnd")
        .map(|(_, v)| v.to_string());
    let v = doc.resolve_cell(&s, &[], "FillForegnd").and_then(|c| c.v);
    assert_eq!(v, builtin, "not the style's #cabb97");
    assert!(doc.resolve_cell_explicit(&s, &[], "FillForegnd").is_none());
}

/// A minimal document carrying one verbatim `DocumentSettings`
/// element (exactly what the parser produces for the corpus shape
/// — the RawEl round-trip itself is covered by the corpus tests).
fn doc_with_settings(attrs: Attrs, inner: &str) -> Document {
    let mut doc = Document::default();
    doc.items.push(DocItem::Raw(RawEl {
        name: "DocumentSettings".to_string(),
        attrs,
        inner: inner.to_string(),
    }));
    doc.items.push(DocItem::DocumentSheet);
    doc
}

/// The shipped corpus element (attrs + children in Visio order).
const CORPUS_INNER: &str = "<GlueSettings>9</GlueSettings><SnapSettings>295</SnapSettings>\
<SnapExtensions>34</SnapExtensions><SnapAngles/>\
<DynamicGridEnabled>1</DynamicGridEnabled><ProtectStyles>0</ProtectStyles>";

#[test]
fn reads_corpus_defaults() {
    let doc = doc_with_settings(
        vec![
            ("TopPage".to_string(), "0".to_string()),
            ("DefaultTextStyle".to_string(), "3".to_string()),
        ],
        CORPUS_INNER,
    );
    let s = doc.doc_snap_glue().expect("DocumentSettings present");
    assert_eq!(s.snap, 295);
    assert_eq!(s.glue, 9);
    assert!(s.dynamic_grid);
    // No corpus file carries the User.AutoConnect row — absent reads
    // as ON (#209 step 2).
    assert!(s.autoconnect);
}

#[test]
fn missing_element_reads_none() {
    let doc = Document::default();
    assert!(doc.doc_snap_glue().is_none());
}

#[test]
fn setting_patches_only_the_three_children() {
    let mut doc = doc_with_settings(vec![("TopPage".to_string(), "0".to_string())], CORPUS_INNER);
    let before = doc
        .items
        .iter()
        .find_map(|it| match it {
            DocItem::Raw(r) if r.name == "DocumentSettings" => Some(r.clone()),
            _ => None,
        })
        .unwrap();
    doc.set_doc_snap_glue(DocSnapGlue {
        snap: 65847,
        glue: 0,
        dynamic_grid: false,
        autoconnect: false,
    });
    let after = doc
        .items
        .iter()
        .find_map(|it| match it {
            DocItem::Raw(r) if r.name == "DocumentSettings" => Some(r.clone()),
            _ => None,
        })
        .unwrap();
    // Attributes and every unmodeled child stay verbatim; no
    // AutoConnect child exists — the flag lives in the DocumentSheet's
    // User row (see the User-row tests below).
    assert_eq!(before.attrs, after.attrs);
    assert!(after.inner.contains("<SnapExtensions>34</SnapExtensions>"));
    assert!(after.inner.contains("<SnapAngles/>"));
    assert!(after.inner.contains("<ProtectStyles>0</ProtectStyles>"));
    assert!(!after.inner.contains("AutoConnect"));
    // The three modeled children carry the new values, in corpus
    // child order.
    let g = after.inner.find("<GlueSettings>").unwrap();
    let s = after.inner.find("<SnapSettings>").unwrap();
    let d = after.inner.find("<DynamicGridEnabled>").unwrap();
    assert!(g < s && s < d, "corpus child order: {}", after.inner);
    assert!(after.inner.contains("<GlueSettings>0</GlueSettings>"));
    assert!(after.inner.contains("<SnapSettings>65847</SnapSettings>"));
    assert!(after
        .inner
        .contains("<DynamicGridEnabled>0</DynamicGridEnabled>"));
    // And reading back yields exactly what was written (AutoConnect
    // from the newly written User row).
    let read = doc.doc_snap_glue().unwrap();
    assert_eq!(read.snap, 65847);
    assert_eq!(read.glue, 0);
    assert!(!read.dynamic_grid);
    assert!(!read.autoconnect);
}

/// The schema-supported AutoConnect home (#209 review): a
/// `User.AutoConnect` row on the DocumentSheet — the writer emits the
/// corpus User-row form (`<Row N='AutoConnect'><Cell N='Value'
/// V='0'/><Cell N='Prompt' V=''/></Row>`), never a non-schema
/// `<DocumentSettings>` child. ON removes the row again (pristine
/// document); an existing User section survives with its other rows.
#[test]
fn autoconnect_persists_in_the_document_sheet_user_row() {
    let mut doc = Document::default();
    doc.items.push(DocItem::DocumentSheet);
    // OFF with no DocumentSettings: both elements grow; the row is the
    // corpus User-row shape.
    doc.set_doc_snap_glue(DocSnapGlue {
        autoconnect: false,
        ..DocSnapGlue::CORPUS_DEFAULT
    });
    assert!(matches!(doc.items.first(), Some(DocItem::Raw(r)) if r.name == "DocumentSettings"));
    assert!(!doc.doc_snap_glue().unwrap().autoconnect);
    let sec = doc
        .sheet
        .sections_named("User")
        .into_iter()
        .find(|s| s.named_row("AutoConnect").is_some())
        .expect("User section with the AutoConnect row");
    let row = sec.named_row("AutoConnect").unwrap();
    assert_eq!(row.n.as_deref(), Some("AutoConnect"));
    assert_eq!(row.cell("Value").unwrap().v.as_deref(), Some("0"));
    assert!(row.cell("Prompt").is_some());

    // A pre-existing User section keeps its other rows; toggling back
    // ON removes only our row (and the section it emptied).
    doc.sheet.children.push(SheetChild::Section(Section {
        name: "User".to_string(),
        ix: 1,
        attrs: Vec::new(),
        cells: Vec::new(),
        rows: vec![Row {
            t: None,
            ix: 0,
            n: Some("MyFlag".to_string()),
            attrs: Vec::new(),
            cells: vec![("Value".to_string(), Cell::value("7"))],
        }],
    }));
    doc.set_doc_snap_glue(DocSnapGlue {
        autoconnect: true,
        ..DocSnapGlue::CORPUS_DEFAULT
    });
    assert!(doc.doc_snap_glue().unwrap().autoconnect);
    let users = doc.sheet.sections_named("User");
    assert!(
        users.iter().all(|s| s.named_row("AutoConnect").is_none()),
        "the AutoConnect row is gone"
    );
    assert!(
        users.iter().any(|s| s.named_row("MyFlag").is_some()),
        "foreign User rows survive"
    );
}

#[test]
fn setting_creates_a_missing_element_in_corpus_shape() {
    let mut doc = Document::default();
    doc.items.push(DocItem::DocumentSheet);
    doc.set_doc_snap_glue(DocSnapGlue::CORPUS_DEFAULT);
    // First child of VisioDocument, like the corpus.
    assert!(matches!(doc.items.first(), Some(DocItem::Raw(r)) if r.name == "DocumentSettings"));
    let inner = match doc.items.first() {
        Some(DocItem::Raw(r)) => r.inner.clone(),
        _ => panic!("DocumentSettings element"),
    };
    assert_eq!(
        inner,
        "<GlueSettings>9</GlueSettings><SnapSettings>295</SnapSettings>\
         <SnapExtensions>34</SnapExtensions><SnapAngles/>\
         <DynamicGridEnabled>1</DynamicGridEnabled>"
    );
    assert_eq!(doc.doc_snap_glue(), Some(DocSnapGlue::CORPUS_DEFAULT));
}

#[test]
fn patching_inserts_missing_children_in_canonical_position() {
    // An element with only a later-order child: the missing
    // GlueSettings/SnapSettings must land before SnapExtensions,
    // and DynamicGridEnabled after it.
    let mut inner =
        String::from("<SnapExtensions>34</SnapExtensions><ProtectStyles>0</ProtectStyles>");
    inner = set_settings_child(&inner, "GlueSettings", "1");
    inner = set_settings_child(&inner, "SnapSettings", "2");
    inner = set_settings_child(&inner, "DynamicGridEnabled", "0");
    assert_eq!(
        inner,
        "<GlueSettings>1</GlueSettings><SnapSettings>2</SnapSettings>\
         <SnapExtensions>34</SnapExtensions><DynamicGridEnabled>0</DynamicGridEnabled>\
         <ProtectStyles>0</ProtectStyles>"
    );
}

#[test]
fn patching_expands_a_self_closing_child() {
    let inner = set_settings_child("<SnapSettings/>x", "SnapSettings", "295");
    assert_eq!(inner, "<SnapSettings>295</SnapSettings>x");
}
// ---------------------------------------------------------------------------
// #433: the two shape-data section spellings, one concept
// ---------------------------------------------------------------------------

fn sheet_with_sections(names: &[&str]) -> Sheet {
    let mut sheet = Sheet::default();
    for (i, name) in names.iter().enumerate() {
        sheet
            .children
            .push(super::SheetChild::Section(super::Section {
                name: (*name).to_string(),
                ix: i as i64,
                ..Default::default()
            }));
    }
    sheet
}

/// The (section, IX) an edit of one shape-data row targets (#433
/// CodeRabbit round): the row's own section whatever its IX, legacy
/// spelling included — `None` when only the master carries the row.
#[test]
fn shape_data_row_origin_finds_the_rows_own_section() {
    let row = |n: &str| super::Row {
        n: Some(n.to_string()),
        ..Default::default()
    };
    let section = |name: &str, ix: i64, rows: Vec<super::Row>| super::Section {
        name: name.to_string(),
        ix,
        rows,
        ..Default::default()
    };
    let mut sheet = Sheet::default();
    sheet.children.push(super::SheetChild::Section(section(
        "Property",
        2,
        vec![row("Other")],
    )));
    sheet.children.push(super::SheetChild::Section(section(
        "Prop",
        0,
        vec![row("State")],
    )));
    assert_eq!(
        sheet.shape_data_row_origin("Other"),
        Some(("Property".to_string(), 2)),
        "a canonical row at a nonzero IX targets its own section"
    );
    assert_eq!(
        sheet.shape_data_row_origin("State"),
        Some(("Prop".to_string(), 0)),
        "a legacy row is edited in place"
    );
    assert_eq!(
        sheet.shape_data_row_origin("Missing"),
        None,
        "an inherited row materializes instead"
    );
}

/// Both spellings read (canonical first); writes follow the sheet's
/// existing section and default to the canonical `Property` (#433).
#[test]
fn shape_data_sections_read_both_spellings_canonical_first() {
    let sheet = sheet_with_sections(&["User", "Prop", "Property"]);
    let names: Vec<&str> = sheet
        .shape_data_sections()
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(names, vec!["Property", "Prop"], "canonical spelling first");
    // Writes: the sheet's canonical section wins; a legacy-only sheet
    // is edited in place; a bare sheet materializes `Property`.
    assert_eq!(sheet.shape_data_section_for_write(), "Property");
    assert_eq!(
        sheet_with_sections(&["Prop"]).shape_data_section_for_write(),
        "Prop"
    );
    assert_eq!(
        sheet_with_sections(&["User"]).shape_data_section_for_write(),
        "Property"
    );
}

// ---------------------------------------------------------------------------
// #435: Visio page numbering (foregrounds first) and BackPage
// ---------------------------------------------------------------------------

/// Visio numbers foreground pages first and background pages after,
/// whatever the `<Page>` order inside `pages.xml` — Visio itself
/// stores a background page ahead of the drawing using it, and its
/// page 1 is still the drawing.
#[test]
fn visio_page_order_lists_foregrounds_first() {
    let page = |id: i64, attrs: &[(&str, &str)]| Page {
        id,
        attrs: attrs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        ..Page::default()
    };
    let mut doc = Document::default();
    // File order: background, foreground naming it, plain foreground.
    doc.pages.push(page(4, &[("Background", "1")]));
    doc.pages.push(page(0, &[("BackPage", "4")]));
    doc.pages.push(page(1, &[]));
    assert_eq!(doc.visio_page_order(), vec![1, 2, 0]);
    assert!(doc.pages[0].is_background());
    assert!(!doc.pages[1].is_background());
    assert_eq!(doc.pages[1].back_page_id(), Some(4));
    assert_eq!(doc.pages[2].back_page_id(), None);
    assert_eq!(doc.page_by_id(4).map(|p| p.id), Some(4));
    assert!(doc.page_by_id(9).is_none());
}

// ---------------------------------------------------------------------------
// Legacy colour records (#518 / #520, #392 T1.1a + T1.1b).

/// `#RRGGBB` as the snapshot spells it — `#` then six ASCII hex
/// digits; anything else is a malformed snapshot, not a colour.
fn snapshot_rgb(hex: &str) -> [u8; 3] {
    let digits = hex
        .strip_prefix('#')
        .unwrap_or_else(|| panic!("snapshot colour {hex} is not `#RRGGBB`"));
    assert!(
        digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()),
        "snapshot colour {hex} is not `#RRGGBB`"
    );
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).unwrap();
    [byte(0), byte(2), byte(4)]
}

/// The committed extraction snapshot: one line per record,
/// `<selector> <enum-key> <Field>=#RRGGBB …` in the builder's field
/// order. Regenerate only from a fresh builder walk of the shipped
/// `VISLIB.DLL` (see issue #520); a mismatch here means the module
/// data drifted from the pinned extraction.
#[test]
fn legacy_colors_snapshot_pins_the_extraction() {
    let snapshot = include_str!("legacy-colors-snapshot.txt");
    let mut lines = snapshot.lines();
    for theme in &LEGACY_COLOR_THEMES {
        let line = lines.next().unwrap_or("<missing snapshot line>");
        let mut parts = line.split(' ');
        let selector = parts.next().unwrap_or("<missing selector>").parse::<u8>();
        let name = parts.next().unwrap_or("<missing key>");
        assert_eq!(selector, Ok(theme.selector), "line: {line}");
        assert_eq!(name, theme.name, "line: {line}");
        let fields: Vec<(&str, [u8; 3])> = parts
            .map(|field| {
                let (name, hex) = field
                    .split_once('=')
                    .expect("snapshot field is `Name=#RRGGBB`");
                (name, snapshot_rgb(hex))
            })
            .collect();
        assert_eq!(fields.len(), LegacyColorRole::ALL.len(), "line: {line}");
        for (role, (field, color)) in LegacyColorRole::ALL.iter().zip(&fields) {
            assert_eq!(*field, role.name(), "line: {line}");
            assert_eq!(*color, theme.color(*role), "line: {line}");
        }
    }
    assert!(lines.next().is_none(), "snapshot has extra lines");
}

/// Selectors 0–56 appear exactly once and in order, index 0 is the
/// no-theme record, every key is a unique `visTheme…` name, and a
/// selector with no record resolves to `None` at every entry point.
#[test]
fn legacy_color_themes_cover_selectors_0_to_56() {
    assert_eq!(LEGACY_COLOR_THEMES.len(), 57);
    for (i, theme) in LEGACY_COLOR_THEMES.iter().enumerate() {
        assert_eq!(usize::from(theme.selector), i);
        assert!(theme.name.starts_with("visTheme"));
        assert_eq!(legacy_color_theme(theme.selector), Some(theme));
        assert_eq!(
            resolve_legacy_color_theme(f64::from(theme.selector)),
            Ok(Some(theme))
        );
        for role in LegacyColorRole::ALL {
            assert_eq!(
                legacy_theme_color(theme.selector, role),
                Some(theme.color(role))
            );
        }
    }
    let mut names: Vec<_> = LEGACY_COLOR_THEMES.iter().map(|t| t.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), LEGACY_COLOR_THEMES.len());
    assert_eq!(LEGACY_COLOR_THEMES[0].name, "visThemeNone");
    assert!(LEGACY_COLOR_THEMES[1..]
        .iter()
        .all(|t| t.name.starts_with("visThemeColors")));
    for selector in [57u8, 100, u8::MAX] {
        assert_eq!(legacy_color_theme(selector), None);
        assert_eq!(legacy_theme_color(selector, LegacyColorRole::Fill), None);
    }
}

/// Cross-check oracle: the COM-measured 57×11 legacy colour table
/// published in MisterDiagram's `crates/theme/src/legacy.rs`
/// (MIT OR Apache-2.0; the resolution #392 cites). Slots per row:
/// Accent1–5, Background, Fill, Fill2, Line, Text, Shadow.
/// Quoted under their license as cross-check evidence, not as our data —
/// our module carries what the shipped `VISLIB.DLL` builder assigns.
#[rustfmt::skip]
static PUBLISHED_MEASUREMENT: [(u8, [[u8; 3]; 11]); 57] = [
    (0, [[0xC0, 0x50, 0x46], [0x9D, 0xBB, 0x61], [0xAB, 0x9A, 0xC0], [0x4B, 0xAC, 0xC6], [0xF5, 0x9D, 0x56], [0xFF, 0xFF, 0xFF], [0x96, 0xAF, 0xCF], [0xBF, 0xCE, 0xE1], [0x1F, 0x47, 0x7D], [0x00, 0x00, 0x00], [0x46, 0x46, 0x46]]),
    (1, [[0xDD, 0xDD, 0xDD], [0xC0, 0xC0, 0xC0], [0xB2, 0xB2, 0xB2], [0x96, 0x96, 0x96], [0x80, 0x80, 0x80], [0xFF, 0xFF, 0xFF], [0xFF, 0xFF, 0xFF], [0xEA, 0xEA, 0xEA], [0x00, 0x00, 0x00], [0x00, 0x00, 0x00], [0xC0, 0xC0, 0xC0]]),
    (2, [[0xCE, 0x79, 0x77], [0xA5, 0xC0, 0x6B], [0xAB, 0x9A, 0xC0], [0x69, 0xBB, 0xCF], [0xF8, 0x9C, 0x52], [0xFF, 0xFF, 0xFF], [0x9A, 0xB3, 0xD1], [0xC4, 0xD2, 0xE3], [0x1F, 0x49, 0x7D], [0x00, 0x00, 0x00], [0x46, 0x46, 0x46]]),
    (3, [[0xDD, 0x80, 0x47], [0xA5, 0xAB, 0x81], [0xD8, 0xB2, 0x5C], [0x7B, 0xA7, 0x9D], [0x96, 0x8C, 0x8C], [0xFF, 0xFF, 0xFF], [0xA0, 0xBF, 0xD8], [0xBB, 0xD0, 0xE1], [0x69, 0x54, 0x4B], [0x00, 0x00, 0x00], [0x82, 0x70, 0x68]]),
    (4, [[0xEB, 0x74, 0x7A], [0xF0, 0x8E, 0x59], [0x72, 0x9C, 0xD6], [0x8A, 0x9E, 0xCE], [0xB9, 0x6F, 0x80], [0xFF, 0xFF, 0xFF], [0x6A, 0xC5, 0xDB], [0x8C, 0xD2, 0xE3], [0x46, 0x46, 0x46], [0x00, 0x00, 0x00], [0x46, 0x46, 0x46]]),
    (5, [[0xFD, 0xC0, 0x22], [0xDD, 0x68, 0x68], [0x9F, 0xBD, 0x62], [0xD0, 0x78, 0x37], [0x76, 0x8A, 0xB8], [0xFF, 0xFF, 0xFF], [0x6F, 0xBB, 0xCE], [0xA0, 0xD1, 0xDE], [0x4F, 0x27, 0x1C], [0x00, 0x00, 0x00], [0x7E, 0x6C, 0x67]]),
    (6, [[0xED, 0xCB, 0x0C], [0x9F, 0x9C, 0xB1], [0x9D, 0xAC, 0x8A], [0xAB, 0xA0, 0x85], [0x97, 0x9C, 0xA4], [0xFF, 0xFF, 0xFF], [0x8F, 0xB6, 0xC2], [0xA8, 0xC7, 0xD0], [0x3B, 0x3B, 0x3B], [0x00, 0x00, 0x00], [0xAB, 0xAB, 0xAD]]),
    (7, [[0xF3, 0xA4, 0x47], [0xE7, 0xBC, 0x29], [0xD0, 0x92, 0xA7], [0x9C, 0x85, 0xC0], [0x80, 0x9E, 0xC2], [0xFF, 0xFF, 0xFF], [0xA5, 0xB5, 0x92], [0xC0, 0xCB, 0xB4], [0x44, 0x4D, 0x26], [0x00, 0x00, 0x00], [0x44, 0x4D, 0x26]]),
    (8, [[0xB0, 0xCC, 0xB0], [0xA8, 0xCD, 0xD7], [0xC0, 0xBE, 0xAF], [0xCE, 0xC5, 0x97], [0xE8, 0xB7, 0xB7], [0xFF, 0xFF, 0xFF], [0x95, 0xB9, 0x98], [0xAD, 0xC9, 0xAF], [0x67, 0x6A, 0x55], [0x00, 0x00, 0x00], [0x86, 0x8A, 0x6F]]),
    (9, [[0xA0, 0xB4, 0x89], [0x74, 0xB7, 0xCD], [0x75, 0x92, 0xD5], [0x85, 0x73, 0xCC], [0xB7, 0x8A, 0xC4], [0xFF, 0xFF, 0xFF], [0xCA, 0xB8, 0x6F], [0xDC, 0xCD, 0x92], [0x52, 0x50, 0x56], [0x00, 0x00, 0x00], [0x7D, 0x7B, 0x82]]),
    (10, [[0xBB, 0x84, 0x6F], [0xB9, 0x92, 0x88], [0xC3, 0x98, 0x6D], [0xA9, 0x9E, 0x81], [0xD3, 0x95, 0x56], [0xFF, 0xFF, 0xFF], [0xEE, 0xAF, 0x51], [0xF2, 0xC1, 0x79], [0x4E, 0x3B, 0x30], [0x00, 0x00, 0x00], [0x74, 0x58, 0x47]]),
    (11, [[0x60, 0xB5, 0xCC], [0xE6, 0x6C, 0x7D], [0x6B, 0xB7, 0x6D], [0xE8, 0x86, 0x51], [0xC6, 0x48, 0x47], [0xFF, 0xFF, 0xFF], [0xF0, 0xAD, 0x00], [0xFF, 0xC7, 0x33], [0x5A, 0x63, 0x78], [0x00, 0x00, 0x00], [0x5A, 0x63, 0x78]]),
    (12, [[0x8C, 0xA9, 0xDF], [0xE9, 0x72, 0x5C], [0xF3, 0xD1, 0x4B], [0xB5, 0xBF, 0xD9], [0x8A, 0x8E, 0x95], [0xFF, 0xFF, 0xFF], [0xFB, 0x94, 0x4F], [0xFF, 0xAD, 0x77], [0x57, 0x5F, 0x6D], [0x00, 0x00, 0x00], [0x7A, 0x83, 0x8F]]),
    (13, [[0xCE, 0x59, 0x77], [0x73, 0xA6, 0xC4], [0x7D, 0xAE, 0x73], [0x8D, 0x76, 0xA5], [0xBD, 0x97, 0x5E], [0xFF, 0xFF, 0xFF], [0xF8, 0x94, 0x30], [0xFA, 0xB0, 0x67], [0x32, 0x32, 0x32], [0x00, 0x00, 0x00], [0x62, 0x62, 0x62]]),
    (14, [[0xDD, 0x64, 0x53], [0xA7, 0x9C, 0x9D], [0xAF, 0x7E, 0x6D], [0x98, 0x6D, 0x6D], [0xAB, 0x99, 0x78], [0xFF, 0xFF, 0xFF], [0xED, 0x74, 0x4B], [0xF1, 0x92, 0x72], [0x69, 0x64, 0x64], [0x00, 0x00, 0x00], [0x69, 0x64, 0x64]]),
    (15, [[0xCC, 0xB4, 0x00], [0x8C, 0xAD, 0xAE], [0x8C, 0x7B, 0x70], [0x8F, 0xB0, 0x8C], [0xD1, 0x90, 0x49], [0xFF, 0xFF, 0xFF], [0xD1, 0x63, 0x49], [0xE1, 0x9A, 0x88], [0x64, 0x6B, 0x86], [0x00, 0x00, 0x00], [0x46, 0x46, 0x46]]),
    (16, [[0xB6, 0x78, 0xC2], [0xDE, 0x6C, 0x36], [0xF9, 0xC1, 0x8A], [0xD1, 0x95, 0xC0], [0xFA, 0x99, 0x70], [0xFF, 0xFF, 0xFF], [0xBF, 0x80, 0x96], [0xD1, 0xA5, 0xB5], [0x65, 0x34, 0x45], [0x00, 0x00, 0x00], [0x20, 0x20, 0x20]]),
    (17, [[0xFF, 0x4A, 0x93], [0xE6, 0x59, 0xD5], [0xC5, 0x86, 0xE3], [0x69, 0xA6, 0xF8], [0x89, 0xA4, 0xDC], [0xFF, 0xFF, 0xFF], [0xFD, 0xA4, 0xCA], [0xFF, 0xCE, 0xE3], [0x62, 0x00, 0x27], [0x00, 0x00, 0x00], [0x60, 0x60, 0x60]]),
    (18, [[0x9F, 0xB8, 0xCD], [0xD2, 0xDA, 0x7A], [0xFA, 0xDA, 0x7A], [0xB8, 0x84, 0x72], [0xA2, 0x8A, 0x82], [0xFF, 0xFF, 0xFF], [0xA3, 0xAB, 0xCD], [0xB5, 0xBA, 0xCE], [0x46, 0x46, 0x5D], [0x00, 0x00, 0x00], [0x6F, 0x6F, 0x84]]),
    (19, [[0x97, 0xC7, 0xCC], [0xBE, 0x78, 0xC0], [0xD2, 0x87, 0x59], [0xB5, 0x7C, 0x57], [0x7E, 0xA9, 0xC5], [0xFF, 0xFF, 0xFF], [0x9C, 0x9D, 0xC7], [0xBC, 0xBD, 0xDA], [0x44, 0x44, 0x44], [0x00, 0x00, 0x00], [0x44, 0x44, 0x44]]),
    (20, [[0x09, 0xB0, 0xF0], [0x0E, 0xD6, 0xE0], [0x12, 0xDE, 0xA6], [0x7C, 0xC9, 0x7A], [0xAB, 0xC5, 0x5F], [0xFF, 0xFF, 0xFF], [0x82, 0xB4, 0xE1], [0x91, 0xC6, 0xF7], [0x00, 0x00, 0x00], [0x00, 0x00, 0x00], [0x1C, 0x4E, 0x5B]]),
    (21, [[0xF0, 0x59, 0xA0], [0xFE, 0xB8, 0x0A], [0x52, 0xC9, 0xBA], [0x37, 0xBE, 0xE6], [0x8E, 0xA2, 0xD2], [0xFF, 0xFF, 0xFF], [0x7F, 0xD1, 0x3B], [0x6D, 0xBD, 0x2D], [0x00, 0x00, 0x00], [0x00, 0x00, 0x00], [0x5E, 0x64, 0x6F]]),
    (22, [[0xCF, 0x7A, 0x78], [0xA6, 0xC2, 0x69], [0xAB, 0x9A, 0xC0], [0x69, 0xBB, 0xCF], [0xF8, 0x9C, 0x52], [0xEE, 0xEC, 0xE1], [0x9A, 0xB3, 0xD1], [0xC6, 0xD3, 0xE3], [0x1F, 0x49, 0x7D], [0x00, 0x00, 0x00], [0x57, 0x69, 0x80]]),
    (23, [[0xC0, 0x50, 0x4D], [0x9B, 0xBB, 0x59], [0x80, 0x64, 0xA2], [0x4B, 0xAC, 0xC6], [0xF7, 0x96, 0x46], [0x1F, 0x49, 0x7D], [0x4F, 0x81, 0xBD], [0x41, 0x72, 0xAD], [0xEE, 0xEC, 0xE1], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (24, [[0xDD, 0x80, 0x47], [0xA5, 0xAB, 0x81], [0xD8, 0xB2, 0x5C], [0x7B, 0xA7, 0x9D], [0x96, 0x8C, 0x8C], [0xEB, 0xDD, 0xC3], [0xA0, 0xBF, 0xD8], [0xBB, 0xD0, 0xE1], [0x69, 0x54, 0x4B], [0x00, 0x00, 0x00], [0x82, 0x70, 0x68]]),
    (25, [[0xDD, 0x80, 0x47], [0xA5, 0xAB, 0x81], [0xD8, 0xB2, 0x5C], [0x7B, 0xA7, 0x9D], [0x96, 0x8C, 0x8C], [0x77, 0x5F, 0x55], [0x94, 0xB6, 0xD2], [0x77, 0xA2, 0xC4], [0xEB, 0xDD, 0xC3], [0xFF, 0xFF, 0xFF], [0x1F, 0x49, 0x7D]]),
    (26, [[0xEB, 0x74, 0x7A], [0xF0, 0x8E, 0x59], [0x72, 0x9C, 0xD6], [0x8A, 0x9E, 0xCE], [0xB9, 0x6F, 0x80], [0xDE, 0xF5, 0xFA], [0x6A, 0xC5, 0xDB], [0x8C, 0xD2, 0xE3], [0x46, 0x46, 0x46], [0x00, 0x00, 0x00], [0x46, 0x46, 0x46]]),
    (27, [[0xDA, 0x1F, 0x28], [0xEB, 0x64, 0x1B], [0x39, 0x63, 0x9D], [0x47, 0x4B, 0x78], [0x7D, 0x3C, 0x4A], [0x46, 0x46, 0x46], [0x2D, 0xA2, 0xBF], [0x25, 0x86, 0x9E], [0xDE, 0xF5, 0xFA], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (28, [[0xF3, 0xA4, 0x47], [0xE7, 0xBC, 0x29], [0xD0, 0x92, 0xA7], [0x9C, 0x85, 0xC0], [0x80, 0x9E, 0xC2], [0xFE, 0xFA, 0xC9], [0xA5, 0xB5, 0x92], [0xC0, 0xCB, 0xB4], [0x44, 0x4D, 0x26], [0x00, 0x00, 0x00], [0x44, 0x4D, 0x26]]),
    (29, [[0xF3, 0xA4, 0x47], [0xE7, 0xBC, 0x29], [0xD0, 0x92, 0xA7], [0x9C, 0x85, 0xC0], [0x80, 0x9E, 0xC2], [0x44, 0x4D, 0x26], [0xA5, 0xB5, 0x92], [0xB9, 0xC5, 0xAB], [0xFE, 0xFA, 0xC9], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (30, [[0xB0, 0xCC, 0xB0], [0xA8, 0xCD, 0xD7], [0xC0, 0xBE, 0xAF], [0xCE, 0xC5, 0x97], [0xE8, 0xB7, 0xB7], [0xEA, 0xEB, 0xDE], [0x95, 0xB9, 0x98], [0xAD, 0xC9, 0xAF], [0x67, 0x6A, 0x55], [0x00, 0x00, 0x00], [0x86, 0x8A, 0x6F]]),
    (31, [[0xB0, 0xCC, 0xB0], [0xA8, 0xCD, 0xD7], [0xC0, 0xBE, 0xAF], [0xCE, 0xC5, 0x97], [0xE8, 0xB7, 0xB7], [0x67, 0x6A, 0x55], [0x72, 0xA3, 0x76], [0x6C, 0x88, 0x6F], [0xEA, 0xEB, 0xDE], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (32, [[0xDD, 0x64, 0x53], [0xA7, 0x9C, 0x9D], [0xAF, 0x7E, 0x6D], [0x98, 0x6D, 0x6D], [0xAB, 0x99, 0x78], [0xE9, 0xE5, 0xDC], [0xED, 0x74, 0x4B], [0xF1, 0x92, 0x72], [0x69, 0x64, 0x64], [0x00, 0x00, 0x00], [0x69, 0x64, 0x64]]),
    (33, [[0x9B, 0x2D, 0x1F], [0x91, 0x84, 0x85], [0x95, 0x62, 0x51], [0x85, 0x5D, 0x5D], [0xA2, 0x8E, 0x6A], [0x69, 0x64, 0x64], [0xD3, 0x48, 0x17], [0xB6, 0x42, 0x1B], [0xE9, 0xE5, 0xDC], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (34, [[0xFF, 0x4A, 0x93], [0xE6, 0x59, 0xD5], [0xC5, 0x86, 0xE3], [0x69, 0xA6, 0xF8], [0x89, 0xA4, 0xDC], [0xD2, 0xD2, 0xD2], [0xFD, 0xA4, 0xCA], [0xFF, 0xCE, 0xE3], [0x62, 0x00, 0x27], [0x00, 0x00, 0x00], [0x60, 0x60, 0x60]]),
    (35, [[0xE4, 0x00, 0x59], [0x9C, 0x00, 0x7F], [0x68, 0x00, 0x7F], [0x00, 0x5B, 0xD3], [0x00, 0x34, 0x9E], [0x66, 0x66, 0x66], [0xFF, 0x38, 0x8C], [0xFF, 0x59, 0x9F], [0xD2, 0xD2, 0xD2], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (36, [[0xEA, 0x96, 0x51], [0xB3, 0xC2, 0x83], [0x6B, 0x9B, 0xC7], [0x4E, 0x66, 0xB2], [0x89, 0x76, 0xAC], [0xFF, 0xFF, 0xFF], [0xFF, 0xFF, 0xFF], [0xF0, 0xF0, 0xF0], [0x40, 0x40, 0x40], [0x00, 0x00, 0x00], [0xCD, 0xCD, 0xCD]]),
    (37, [[0x9C, 0xBE, 0xBD], [0xD2, 0xCB, 0x6C], [0x95, 0xA3, 0x9D], [0xC8, 0x9F, 0x5D], [0xB1, 0xA0, 0x89], [0xFF, 0xFF, 0xFF], [0xA9, 0xA5, 0x7C], [0xC2, 0xC0, 0xA3], [0x7B, 0x78, 0x59], [0x00, 0x00, 0x00], [0x7B, 0x78, 0x59]]),
    (38, [[0xF9, 0x6A, 0x1B], [0x08, 0xA1, 0xD9], [0x7C, 0x98, 0x4A], [0xC2, 0xAD, 0x8D], [0x50, 0x6E, 0x94], [0x43, 0x43, 0x42], [0x79, 0x7B, 0x7E], [0x9B, 0x9D, 0x9F], [0xCD, 0xD7, 0xD9], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (39, [[0xCF, 0x54, 0x3F], [0xB5, 0xAE, 0x53], [0x84, 0x80, 0x58], [0xE8, 0xB5, 0x4D], [0x78, 0x6C, 0x71], [0xFF, 0xFF, 0xFF], [0x93, 0xA2, 0x99], [0xB3, 0xBD, 0xB7], [0x6B, 0x76, 0x6F], [0x00, 0x00, 0x00], [0x6B, 0x76, 0x6F]]),
    (40, [[0x71, 0x68, 0x5A], [0xFF, 0x67, 0x00], [0x90, 0x94, 0x65], [0x95, 0x6B, 0x43], [0xFE, 0xA0, 0x22], [0xFF, 0xFF, 0xFF], [0x94, 0xC6, 0x00], [0xC0, 0xFF, 0x02], [0x6B, 0x91, 0x00], [0x00, 0x00, 0x00], [0x6B, 0x91, 0x00]]),
    (41, [[0xF5, 0xC2, 0x01], [0x52, 0x6D, 0xB0], [0x98, 0x9A, 0xAC], [0xDC, 0x59, 0x24], [0xB4, 0xB3, 0x92], [0xFF, 0xFF, 0xFF], [0x7A, 0x7A, 0x7A], [0xA7, 0xA7, 0xA7], [0x58, 0x58, 0x58], [0x00, 0x00, 0x00], [0x58, 0x58, 0x58]]),
    (42, [[0xA7, 0xB7, 0x89], [0xBE, 0xAE, 0x98], [0x92, 0xA9, 0xB9], [0x9C, 0x82, 0x65], [0x8D, 0x69, 0x74], [0x00, 0x00, 0x00], [0x6F, 0x6F, 0x74], [0xA7, 0xA7, 0xA7], [0xE3, 0xDC, 0xCF], [0xFF, 0xFF, 0xFF], [0xA7, 0xA7, 0xA7]]),
    (43, [[0x59, 0xB0, 0xB9], [0xDE, 0xAE, 0x00], [0xB7, 0x7B, 0xB4], [0xE0, 0x77, 0x3C], [0xA9, 0x8D, 0x63], [0xFF, 0xFF, 0xFF], [0x98, 0xC7, 0x23], [0xBB, 0xE1, 0x55], [0x6E, 0x92, 0x17], [0x00, 0x00, 0x00], [0x6E, 0x92, 0x17]]),
    (44, [[0xAD, 0x8F, 0x67], [0x72, 0x60, 0x56], [0x4C, 0x5A, 0x6A], [0x80, 0x8D, 0xA0], [0x79, 0x46, 0x3D], [0xFF, 0xFF, 0xFF], [0x93, 0xA2, 0x99], [0xAD, 0xB8, 0xB1], [0x6B, 0x76, 0x6F], [0x00, 0x00, 0x00], [0x6B, 0x76, 0x6F]]),
    (45, [[0x29, 0x7F, 0xD5], [0x7F, 0x8F, 0xA9], [0x4A, 0x66, 0xAC], [0x5A, 0xA2, 0xAE], [0x9D, 0x90, 0xA0], [0x24, 0x28, 0x52], [0x62, 0x9D, 0xD1], [0x98, 0xBE, 0xE0], [0xAC, 0xCB, 0xF9], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (46, [[0x9C, 0x52, 0x52], [0xE6, 0x84, 0x22], [0x84, 0x66, 0x48], [0x63, 0x89, 0x1F], [0x75, 0x80, 0x85], [0x2F, 0x58, 0x97], [0x60, 0x76, 0xB4], [0x8A, 0x9A, 0xC8], [0xE4, 0xE9, 0xEF], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (47, [[0xBF, 0x97, 0x4D], [0x92, 0x8B, 0x70], [0x87, 0x70, 0x6B], [0x94, 0x73, 0x4E], [0x6F, 0x77, 0x7D], [0xFF, 0xFF, 0xFF], [0xC6, 0x69, 0x51], [0xD8, 0x96, 0x85], [0x91, 0x4B, 0x39], [0x00, 0x00, 0x00], [0x91, 0x4B, 0x39]]),
    (48, [[0xD6, 0x86, 0x2D], [0xD0, 0xBE, 0x40], [0x87, 0x7F, 0x6C], [0x97, 0x21, 0x09], [0xAE, 0xB7, 0x95], [0x89, 0x5D, 0x1D], [0x87, 0x36, 0x24], [0xCC, 0x58, 0x40], [0xEC, 0xE9, 0xC6], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (49, [[0xCC, 0x8E, 0x60], [0x7A, 0x6A, 0x60], [0xB4, 0x93, 0x6D], [0x67, 0x78, 0x7B], [0x9D, 0x93, 0x6F], [0xFF, 0xFF, 0xFF], [0x7E, 0x97, 0xAD], [0x9F, 0xB1, 0xC1], [0x5B, 0x6E, 0x7E], [0x00, 0x00, 0x00], [0x5B, 0x6E, 0x7E]]),
    (50, [[0x72, 0x60, 0x56], [0xAC, 0x95, 0x6E], [0x80, 0x8D, 0xA9], [0x42, 0x4E, 0x5B], [0x73, 0x0E, 0x00], [0x30, 0x30, 0x30], [0xAD, 0x01, 0x01], [0xFE, 0x07, 0x07], [0xDE, 0xDE, 0xE0], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (51, [[0xA0, 0x97, 0x81], [0x85, 0x77, 0x6D], [0xAE, 0xAF, 0xA9], [0x8D, 0x87, 0x8B], [0x6B, 0x61, 0x49], [0xFF, 0xFF, 0xFF], [0x9E, 0x8E, 0x5C], [0xB4, 0xA7, 0x7E], [0x73, 0x67, 0x41], [0x00, 0x00, 0x00], [0x73, 0x67, 0x41]]),
    (52, [[0xD2, 0x61, 0x0C], [0x80, 0x71, 0x6A], [0x94, 0x14, 0x7C], [0x5D, 0x5A, 0xD2], [0x6F, 0x6C, 0x7D], [0x28, 0x31, 0x38], [0x83, 0x8D, 0x9B], [0xA6, 0xAD, 0xB7], [0x5F, 0x66, 0x71], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (53, [[0xAA, 0x2B, 0x1E], [0x71, 0x68, 0x5C], [0x64, 0xA7, 0x3B], [0xEB, 0x56, 0x05], [0xB9, 0xCA, 0x1A], [0xFF, 0xFF, 0xFF], [0xFD, 0xA0, 0x23], [0xFE, 0xB8, 0x58], [0x97, 0x5E, 0x11], [0x00, 0x00, 0x00], [0x97, 0x5E, 0x11]]),
    (54, [[0x5E, 0xCC, 0xF3], [0xA7, 0xEA, 0x52], [0x5D, 0xCE, 0xAF], [0xFF, 0x80, 0x21], [0xF1, 0x41, 0x24], [0x21, 0x27, 0x45], [0x4E, 0x67, 0xC8], [0x80, 0x91, 0xD7], [0xB4, 0xDC, 0xFA], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (55, [[0xCF, 0xC6, 0x0D], [0x99, 0x98, 0x7F], [0x90, 0xAC, 0x97], [0xFF, 0xAD, 0x1C], [0xB9, 0xAB, 0x6F], [0x1D, 0x36, 0x41], [0x75, 0x9A, 0xA5], [0x92, 0xAF, 0xB8], [0xDF, 0xE6, 0xD0], [0xFF, 0xFF, 0xFF], [0x00, 0x00, 0x00]]),
    (56, [[0x45, 0x84, 0xD3], [0x5B, 0xD0, 0x78], [0xA5, 0xD0, 0x28], [0xF5, 0xC0, 0x40], [0x05, 0xE0, 0xDB], [0xFF, 0xFF, 0xFF], [0x31, 0xB6, 0xFD], [0x68, 0xC9, 0xFD], [0x16, 0x5D, 0x83], [0x00, 0x00, 0x00], [0x16, 0x5D, 0x83]]),
];

/// The published row's slot order.
const PUBLISHED_SLOTS: [LegacyColorRole; 11] = [
    LegacyColorRole::Accent1,
    LegacyColorRole::Accent2,
    LegacyColorRole::Accent3,
    LegacyColorRole::Accent4,
    LegacyColorRole::Accent5,
    LegacyColorRole::Background,
    LegacyColorRole::Fill,
    LegacyColorRole::Fill2,
    LegacyColorRole::Line,
    LegacyColorRole::Text,
    LegacyColorRole::Shadow,
];

/// Every published cell equals the record's colour for that role and
/// selector — all 57 × 11, cell for cell: the extraction's value
/// fidelity against an independently measured table, on every role
/// rather than by membership. The published table carries no names, so
/// this verifies RGB by selector and role only. It does not verify the
/// key↔selector pairing — that is read from the builder record, whose
/// key and selector are fields of one record, and is not checked here.
#[test]
fn legacy_colors_match_the_published_measurement() {
    assert_eq!(PUBLISHED_MEASUREMENT.len(), LEGACY_COLOR_THEMES.len());
    let mut cells = 0;
    for theme in &LEGACY_COLOR_THEMES {
        // Driven by the model's selectors, not the fixture's rows: each one
        // must find exactly one published row, so equal row counts cannot
        // let a duplicated fixture key hide a missing selector.
        let mut rows = PUBLISHED_MEASUREMENT
            .iter()
            .filter(|&&(selector, _)| selector == theme.selector);
        let (_, row) = rows
            .next()
            .unwrap_or_else(|| panic!("no published row for selector {}", theme.selector));
        assert!(
            rows.next().is_none(),
            "more than one published row for selector {}",
            theme.selector
        );
        for (role, published) in PUBLISHED_SLOTS.iter().zip(row) {
            assert_eq!(
                theme.color(*role),
                *published,
                "{} (selector {}), {}",
                theme.name,
                theme.selector,
                role.name()
            );
            cells += 1;
        }
    }
    assert_eq!(cells, LEGACY_COLOR_THEMES.len() * PUBLISHED_SLOTS.len());
}

/// The connector colour is the one field the published table does not
/// carry. It equals the line colour everywhere except the five themes
/// the first cut read as gradient stops and the Light variants of two
/// of them, which keep their base's connector colour.
#[test]
fn legacy_connector_color_follows_the_line_except_seven_selectors() {
    for theme in &LEGACY_COLOR_THEMES[1..] {
        let follows_line = theme.connector == theme.line;
        assert_eq!(
            follows_line,
            !matches!(theme.selector, 3 | 9 | 16 | 17 | 21 | 24 | 34),
            "{}",
            theme.name
        );
    }
    let none = legacy_color_theme(0).expect("no-theme record");
    assert_eq!(none.connector, none.line);
    for (selector, connector) in [
        (3u8, [0x77, 0x5F, 0x55]),
        (9, [0x5C, 0x5A, 0x61]),
        (16, [0x3C, 0x1C, 0x31]),
        (17, [0x79, 0x00, 0x31]),
        (21, [0x4E, 0x5B, 0x6F]),
    ] {
        assert_eq!(
            legacy_theme_color(selector, LegacyColorRole::Connector),
            Some(connector)
        );
    }
    for (variant, base) in [(24u8, 3u8), (34, 17)] {
        assert_eq!(
            legacy_theme_color(variant, LegacyColorRole::Connector),
            legacy_theme_color(base, LegacyColorRole::Connector)
        );
    }
}

/// The selector step: whole numbers select (0 is the no-theme record a
/// missing cell resolves to), an unrecorded selector resolves to no
/// record, and non-finite, negative or fractional values are errors.
#[test]
fn legacy_selector_resolution_semantics() {
    let none = legacy_color_theme(0);
    assert_eq!(none.map(|t| t.name), Some("visThemeNone"));
    assert_eq!(resolve_legacy_color_theme(0.0), Ok(none));
    assert_eq!(resolve_legacy_color_theme(-0.0), Ok(none));
    let last = legacy_color_theme(56);
    assert_eq!(resolve_legacy_color_theme(56.0), Ok(last));
    for value in [57.0, 255.0, 300.0, 9.0e9] {
        assert_eq!(resolve_legacy_color_theme(value), Ok(None), "{value}");
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            resolve_legacy_color_theme(value),
            Err(LegacySelectorError::NotFinite)
        );
    }
    for value in [-1.0, -56.0, -0.5] {
        assert_eq!(
            resolve_legacy_color_theme(value),
            Err(LegacySelectorError::Negative)
        );
    }
    for value in [0.5, 2.25, 56.5] {
        assert_eq!(
            resolve_legacy_color_theme(value),
            Err(LegacySelectorError::Fractional)
        );
    }
}
