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

/// Shadow cells belong to the Fill Format section: they come from the
/// shape's fill style and walk its `FillStyle` parent (Greptile on PR
/// #335: they followed the line style).
#[test]
fn shadow_cells_follow_the_fill_style() {
    let mut doc = Document::default();
    let cells = ["ShdwForegnd", "ShdwPattern", "ShapeShdwOffsetX"];
    for (id, v) in [(41, "1"), (42, "2")] {
        let mut st = StyleSheet {
            id,
            ..Default::default()
        };
        for n in cells {
            st.sheet.set_cell(n, Cell::value(v));
        }
        doc.stylesheets.push(st);
    }
    doc.stylesheets.push(StyleSheet {
        id: 40,
        attrs: vec![
            ("LineStyle".to_string(), "41".to_string()),
            ("FillStyle".to_string(), "42".to_string()),
        ],
        ..Default::default()
    });
    let shape = |line: i64, fill: i64| Shape {
        id: 1,
        line_style: Some(line),
        fill_style: Some(fill),
        ..Shape::default()
    };
    for n in cells {
        // One style with two parents, and two different styles.
        for s in [shape(40, 40), shape(41, 42)] {
            let c = doc.resolve_cell(&s, &[], n).unwrap();
            assert_eq!(c.v.as_deref(), Some("2"), "{n}");
        }
    }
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

/// A document whose `theme1.xml` is `theme_xml` verbatim (GitHub
/// #392).
fn doc_with_theme_xml(theme_xml: &str) -> Document {
    use std::io::Write;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        z.start_file("[Content_Types].xml", opts).unwrap();
        z.write_all(br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>"#)
            .unwrap();
        z.start_file("visio/theme/theme1.xml", opts).unwrap();
        z.write_all(theme_xml.as_bytes()).unwrap();
        z.finish().unwrap();
    }
    buf.set_position(0);
    Document {
        package: Some(Package::from_reader(buf).unwrap()),
        ..Document::default()
    }
}

/// The Office `<a:clrScheme>` every #392 themed sample ships: twelve
/// srgbClr slots plus the `vt:bkgnd` extension, with the
/// capital-C `variationClrSchemeLst` extension in between — slot
/// values as witnessed, `lt1` off-by-one white included.
const OFFICE_CLR_SCHEME: &str = r#"<a:theme><a:themeElements><a:clrScheme name="Office">
<a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FEFFFF"/></a:lt1>
<a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2>
<a:accent1><a:srgbClr val="5B9BD5"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2>
<a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4>
<a:accent5><a:srgbClr val="4672C4"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6>
<a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink>
<a:extLst><a:ext uri="{E5AB0F22-1F6E-4C1F-AFAB-0C16D3C8B3D8}">
<vt:variationClrSchemeLst><vt:variationClrScheme><vt:varColor1><a:srgbClr val="4472C4"/></vt:varColor1></vt:variationClrScheme></vt:variationClrSchemeLst>
<vt:bkgnd><a:srgbClr val="FFFFFF"/></vt:bkgnd></a:ext></a:extLst>
</a:clrScheme></a:themeElements></a:theme>"#;

/// Variant colors are read as XML attributes, so any legal spelling of
/// `val` (single quotes, whitespace around `=`) yields the color, not
/// an empty list (GitHub #685).
#[test]
fn theme_variant_colors_accept_any_legal_attribute_spelling() {
    let doc = doc_with_theme_xml(
        r#"<a:theme><vt:varColor1><a:srgbClr val = 'AABBCC'/></vt:varColor1><vt:varColor2><a:srgbClr
            val="112233"/></vt:varColor2></a:theme>"#,
    );
    assert_eq!(
        doc.theme_variant_colors(),
        vec!["#AABBCC".to_string(), "#112233".to_string()]
    );
}

/// The first `srgbClr` in a variant decides it: a later valid one in the
/// same variant does not fill the slot, and the invalid first value ends
/// the list.
#[test]
fn theme_variant_first_srgb_clr_decides_the_variant() {
    let doc = doc_with_theme_xml(
        r#"<a:theme><vt:varColor1><a:srgbClr val="ZZ"/><a:srgbClr val="112233"/></vt:varColor1><vt:varColor2><a:srgbClr val="445566"/></vt:varColor2></a:theme>"#,
    );
    assert_eq!(doc.theme_variant_colors(), Vec::<String>::new());
}

/// A variant whose end tag was lost to malformed markup does not hide the
/// variants after it.
#[test]
fn theme_variant_colors_survive_a_lost_end_tag() {
    let doc = doc_with_theme_xml(
        r#"<a:theme><vt:varColor1><a:srgbClr val="AABBCC"/><a:bad attr=></vt:varColor1><vt:varColor2><a:srgbClr val="112233"/></vt:varColor2></a:theme>"#,
    );
    assert_eq!(
        doc.theme_variant_colors(),
        vec!["#AABBCC".to_string(), "#112233".to_string()]
    );
}

/// Malformed markup outside the variants does not hide them.
#[test]
fn theme_variant_colors_survive_unrelated_malformed_xml() {
    let doc = doc_with_theme_xml(
        r#"<a:theme><a:broken attr=></a:x><vt:varColor1><a:srgbClr val="AABBCC"/></vt:varColor1></a:theme>"#,
    );
    assert_eq!(doc.theme_variant_colors(), vec!["#AABBCC".to_string()]);
}

#[test]
fn theme_scheme_colors_reads_the_office_scheme() {
    let doc = doc_with_theme_xml(OFFICE_CLR_SCHEME);
    // Parsed once, cached like the variant colors.
    assert!(doc.theme_scheme.get().is_none());
    let scheme = doc.theme_scheme_colors();
    assert!(doc.theme_scheme.get().is_some());
    assert_eq!(scheme.dk1.as_deref(), Some("#000000"));
    // The stored off-by-one white, verbatim — Visio draws lt1 as
    // #FEFFFF and so must any resolver reading it.
    assert_eq!(scheme.lt1.as_deref(), Some("#FEFFFF"));
    assert_eq!(scheme.dk2.as_deref(), Some("#44546A"));
    assert_eq!(scheme.lt2.as_deref(), Some("#E7E6E6"));
    assert_eq!(scheme.accent1.as_deref(), Some("#5B9BD5"));
    assert_eq!(scheme.accent2.as_deref(), Some("#ED7D31"));
    assert_eq!(scheme.accent3.as_deref(), Some("#A5A5A5"));
    assert_eq!(scheme.accent4.as_deref(), Some("#FFC000"));
    assert_eq!(scheme.accent5.as_deref(), Some("#4672C4"));
    assert_eq!(scheme.accent6.as_deref(), Some("#70AD47"));
    assert_eq!(scheme.hlink.as_deref(), Some("#0563C1"));
    assert_eq!(scheme.fol_hlink.as_deref(), Some("#954F72"));
    assert_eq!(scheme.bkgnd.as_deref(), Some("#FFFFFF"));
    assert!(!scheme.is_empty());
}

#[test]
fn theme_scheme_colors_reads_sysclr_and_leaves_missing_slots_none() {
    let doc = doc_with_theme_xml(
        r#"<a:theme><a:clrScheme>
<a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1>
<a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1>
<a:accent1><a:srgbClr val="5B9BD5"/></a:accent1>
</a:clrScheme></a:theme>"#,
    );
    let scheme = doc.theme_scheme_colors();
    assert_eq!(scheme.dk1.as_deref(), Some("#000000"));
    assert_eq!(scheme.lt1.as_deref(), Some("#FFFFFF"));
    assert_eq!(scheme.accent1.as_deref(), Some("#5B9BD5"));
    // Slots the scheme does not define stay None, never a guess.
    assert_eq!(scheme.accent2, None);
    assert_eq!(scheme.bkgnd, None);
    assert!(!scheme.is_empty());
}

/// No theme part, or a theme part without a `<a:clrScheme>`, is the
/// all-`None` scheme — theme-less, whatever the page claims.
#[test]
fn a_theme_part_without_a_clrscheme_is_theme_less() {
    assert!(Document::default().theme_scheme_colors().is_empty());
    let variants_only = doc_with_theme();
    assert!(variants_only.theme_scheme_colors().is_empty());
}

/// Legal-but-non-canonical attribute spellings — single quotes,
/// whitespace around `=` — parse like canonical XML (PR #576 review:
/// the package keeps the part's original bytes, so a theme written
/// this way must not silently fall to the theme-less walk).
#[test]
fn theme_scheme_colors_parse_any_legal_attribute_spelling() {
    let doc = doc_with_theme_xml(
        r#"<a:theme><a:clrScheme>
<a:dk1><a:sysClr val = 'windowText' lastClr = '000000'/></a:dk1>
<a:accent1><a:srgbClr val = "5B9BD5"/></a:accent1>
<a:accent2><a:srgbClr val='ED7D31'/></a:accent2>
</a:clrScheme></a:theme>"#,
    );
    let scheme = doc.theme_scheme_colors();
    assert_eq!(scheme.dk1.as_deref(), Some("#000000"));
    assert_eq!(scheme.accent1.as_deref(), Some("#5B9BD5"));
    assert_eq!(scheme.accent2.as_deref(), Some("#ED7D31"));
    // The end-to-end stake: such a theme still resolves its page.
    assert!(doc.page_theme_resolves(&themed_page(Some("33"))));
}

/// A themed page: a `PageSheet` Theme Properties index plus a
/// readable scheme. Index 0 is "no theme"; an index pointing at
/// nothing keeps the theme-less walk.
fn themed_page(index: Option<&str>) -> Page {
    let mut page = Page::default();
    if let Some(v) = index {
        let mut sheet = Sheet::default();
        sheet.set_cell("ThemeIndex", Cell::value(v));
        sheet.set_cell("ColorSchemeIndex", Cell::value(v));
        page.children.push(IndexChild::Sheet {
            tag: "PageSheet".to_string(),
            sheet,
        });
    }
    page
}

#[test]
fn page_theme_resolves_needs_an_index_and_a_readable_scheme() {
    let doc = doc_with_theme_xml(OFFICE_CLR_SCHEME);
    assert!(doc.page_theme_resolves(&themed_page(Some("33"))));
    // Index 0: no theme, even with the scheme readable.
    assert!(!doc.page_theme_resolves(&themed_page(Some("0"))));
    // No PageSheet at all.
    assert!(!doc.page_theme_resolves(&themed_page(None)));
    // A readable scheme cannot come from a document without one.
    let bare = Document::default();
    assert!(!bare.page_theme_resolves(&themed_page(Some("33"))));
    // Nor from a theme part without a clrScheme.
    let variants_only = doc_with_theme();
    assert!(!variants_only.page_theme_resolves(&themed_page(Some("33"))));
}

/// The #392 witnessed chain under a page theme: No Style → Normal →
/// Theme (`V='Themed' F='THEMEVAL()'`), page shapes carrying no
/// fill/line cells of their own. The page-aware walk returns the
/// Theme style's Themed cell WITH its formula; the plain walk keeps
/// diverting to No Style (white fill, black line) exactly as the
/// theme-less witnesses pin.
fn witnessed_chain() -> Document {
    let mut doc = doc_with_theme_xml(OFFICE_CLR_SCHEME);
    let themed = |f: &str| Cell {
        v: Some("Themed".into()),
        f: Some(f.into()),
        ..Cell::default()
    };
    let mut no_style = StyleSheet::default();
    no_style.sheet.set_cell("FillForegnd", Cell::value("1"));
    no_style.sheet.set_cell("LineColor", Cell::value("0"));
    let mut normal = StyleSheet {
        id: 3,
        ..Default::default()
    };
    for a in ["LineStyle", "FillStyle"] {
        normal.attrs.push((a.to_string(), "6".to_string()));
    }
    let mut theme = StyleSheet {
        id: 6,
        ..Default::default()
    };
    theme.sheet.set_cell("FillForegnd", themed("THEMEVAL()"));
    theme.sheet.set_cell("LineColor", themed("THEMEVAL()"));
    doc.stylesheets.extend([no_style, normal, theme]);
    doc
}

#[test]
fn page_aware_cascade_returns_the_theme_style_cell() {
    let mut doc = witnessed_chain();
    doc.pages.push(themed_page(Some("33")));
    let shape = Shape {
        id: 1,
        fill_style: Some(3),
        line_style: Some(3),
        ..Shape::default()
    };
    for name in ["FillForegnd", "LineColor"] {
        let c = doc
            .resolve_cell_for_page(&doc.pages[0], &shape, &[], name)
            .unwrap_or_else(|| panic!("no {name} cell"));
        assert_eq!(c.v.as_deref(), Some("Themed"), "{name}");
        assert_eq!(c.f.as_deref(), Some("THEMEVAL()"), "{name}");
        // Control — the plain walk on the same document: No Style.
        let plain = doc.resolve_cell(&shape, &[], name).unwrap();
        assert_eq!(
            plain.v.as_deref(),
            Some(if name == "FillForegnd" { "1" } else { "0" }),
            "{name}: theme-less witnesses unchanged"
        );
    }
}

/// Theme-less pages — no index, index 0, or no readable scheme —
/// keep the current walk byte-for-byte: the page-aware call is the
/// plain `resolve_cell` result, cell for cell.
#[test]
fn page_aware_cascade_keeps_theme_less_pages_byte_for_byte() {
    let mut doc = witnessed_chain();
    doc.pages
        .extend([themed_page(None), themed_page(Some("0"))]);
    let shape = Shape {
        id: 1,
        fill_style: Some(3),
        line_style: Some(3),
        ..Shape::default()
    };
    for page in &doc.pages {
        for name in ["FillForegnd", "LineColor"] {
            assert_eq!(
                doc.resolve_cell_for_page(page, &shape, &[], name),
                doc.resolve_cell(&shape, &[], name),
                "page with ThemeIndex {:?}, {name}",
                page.sheet()
                    .and_then(|s| s.cell("ThemeIndex"))
                    .and_then(|c| c.v.clone())
            );
        }
    }
    // And with a page index but no scheme behind it.
    let mut bare = witnessed_chain();
    bare.package = None;
    bare.pages.push(themed_page(Some("33")));
    for name in ["FillForegnd", "LineColor"] {
        assert_eq!(
            bare.resolve_cell_for_page(&bare.pages[0], &shape, &[], name),
            bare.resolve_cell(&shape, &[], name),
            "{name}"
        );
    }
}

/// Themed candidates on the shape itself and on its master return
/// through the page-aware walk too — including `F='Inh'` Themed
/// cells, whose cell NAME is what maps to the theme property. A
/// local non-themed value still wins over the theme.
#[test]
fn page_aware_cascade_returns_shape_and_master_themed_cells() {
    let mut doc = witnessed_chain();
    doc.pages.push(themed_page(Some("33")));
    let page = &doc.pages[0];
    // The shape's own Themed cell, inherited form and all.
    let mut own = Shape {
        id: 1,
        fill_style: Some(3),
        ..Shape::default()
    };
    own.sheet.set_cell(
        "FillForegnd",
        Cell {
            v: Some("Themed".into()),
            f: Some("Inh".into()),
            ..Cell::default()
        },
    );
    let c = doc
        .resolve_cell_for_page(page, &own, &[], "FillForegnd")
        .unwrap();
    assert_eq!(c.v.as_deref(), Some("Themed"));
    assert_eq!(c.f.as_deref(), Some("Inh"));
    // A local non-themed value wins over the page theme.
    own.sheet.set_cell("FillForegnd", Cell::value("#123456"));
    assert_eq!(
        doc.resolve_cell_for_page(page, &own, &[], "FillForegnd")
            .unwrap()
            .v
            .as_deref(),
        Some("#123456")
    );
    // The master shape's Themed cell, through `instance_source`.
    let mut master_root = Shape {
        id: 40,
        fill_style: Some(3),
        ..Shape::default()
    };
    master_root.sheet.set_cell(
        "FillForegnd",
        Cell {
            v: Some("Themed".into()),
            f: Some("THEMEVAL()".into()),
            ..Cell::default()
        },
    );
    doc.masters.push(Master {
        id: 12,
        shapes: vec![master_root],
        ..Master::default()
    });
    let mut inst = Shape {
        id: 2,
        ..Shape::default()
    };
    inst.master = Some(12);
    let c = doc
        .resolve_cell_for_page(page, &inst, &[], "FillForegnd")
        .unwrap();
    assert_eq!(c.v.as_deref(), Some("Themed"));
    assert_eq!(c.f.as_deref(), Some("THEMEVAL()"));
    // Theme-less control on the same document: No Style white —
    // neither the master's nor the Theme style's value.
    let bare_page = themed_page(None);
    assert_eq!(
        doc.resolve_cell_for_page(&bare_page, &inst, &[], "FillForegnd")
            .unwrap()
            .v
            .as_deref(),
        Some("1")
    );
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

// ---------------------------------------------------------------------------
// Validation part (#470)
// ---------------------------------------------------------------------------

/// The namespace declarations the shipped parts carry on `<Validation>`.
const VALIDATION_XMLNS: &str = "xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships' xml:space='preserve'";

/// The round-trip contract for one validation part (#470): the
/// re-serialized part is canonically equal to the source and reads back
/// as the same model. Returns what the source parsed to.
///
/// No shipped XML is pasted below. The three ruleset shapes are authored
/// from the schema with the structure measured on the shipped sets,
/// which stay a local-corpus exercise (`tests/corpus.rs`).
fn round_trip_validation(xml: &str) -> Validation {
    let validation = crate::parse::parse_validation_xml(xml).expect("the validation part parses");
    let written = crate::write::validation_xml(&validation);
    assert_eq!(
        crate::write::canonical_form(xml.as_bytes()),
        crate::write::canonical_form(written.as_bytes()),
        "the re-serialized validation part differs canonically"
    );
    assert_eq!(
        crate::parse::parse_validation_xml(&written).unwrap(),
        validation,
        "the re-serialized validation part reads back differently"
    );
    validation
}

/// First shipped ruleset shape (#470): one rule set opening with the
/// `<RuleSetFlags/>` element, most rules shape-targeted and the rest
/// writing `RuleTarget='1'`, every rule carrying text formulas that
/// escape `>` as `&gt;`, and the empty `<Issues/>` a set without
/// findings ships.
#[test]
fn validation_ruleset_with_text_formulas_round_trips() {
    let xml = format!(
        r#"<?xml version='1.0' encoding='utf-8' ?>
<Validation {VALIDATION_XMLNS}>
<ValidationProperties ShowIgnored='0'/>
<RuleSets>
<RuleSet ID='1' NameU='Wiring checks' Description='Checks that a wiring diagram is assembled.'>
<RuleSetFlags/>
<Rule ID='1' NameU='LooseLead' Category='Leads' Description='A lead leaves one end unglued.'>
<RuleFilter>HASCATEGORY("Lead")</RuleFilter>
<RuleTest>AGGCOUNT(GLUEDSHAPES(0)) &gt; 1</RuleTest>
</Rule>
<Rule ID='2' NameU='UnlabelledPart' Category='Labels' Description='A part carries no text.'>
<RuleFilter>ONLAYER("Draft")</RuleFilter>
<RuleTest>STRSAME(SHAPETEXT(TheText), "") = FALSE()</RuleTest>
</Rule>
<Rule ID='3' NameU='NoFuse' Category='Pages' Description='The page holds no fuse.' RuleTarget='1'>
<RuleFilter>AGGCOUNT(SHAPESONPAGE()) &gt; 0</RuleFilter>
<RuleTest>AGGCOUNT(FILTERSET(SHAPESONPAGE(), "HASCATEGORY(""Fuse"")")) &gt; 0</RuleTest>
</Rule>
<Rule ID='4' NameU='ThinLead' Category='Leads' Description='A lead is drawn under the house weight.' Ignored='1'>
<RuleFilter>HASCATEGORY("Lead")</RuleFilter>
<RuleTest>LineWeight &gt;= 0.01</RuleTest>
</Rule>
</RuleSet>
</RuleSets>
<Issues/>
</Validation>"#
    );
    let validation = round_trip_validation(&xml);

    let properties = validation.properties.as_ref().expect("properties");
    assert_eq!(properties.show_ignored, Some(false));
    assert_eq!(properties.last_validated, None);
    let sets = validation.rule_sets.as_ref().expect("rule sets");
    assert_eq!(sets.rule_sets.len(), 1);
    let set = &sets.rule_sets[0];
    assert_eq!(
        (
            set.id,
            set.name_u.as_deref(),
            set.name.as_deref(),
            set.description.as_deref(),
            set.enabled
        ),
        (
            1,
            Some("Wiring checks"),
            None,
            Some("Checks that a wiring diagram is assembled."),
            None
        )
    );
    assert_eq!(set.flags, Some(RuleSetFlags::default()));
    assert_eq!(set.rules.len(), 4);

    // A shape-targeted rule writes no `RuleTarget`; the formulas read
    // back decoded, as the raw strings the model keeps them.
    let lead = set.rule(1).expect("rule 1");
    assert_eq!((lead.rule_target, lead.ignored), (None, None));
    assert_eq!(lead.category.as_deref(), Some("Leads"));
    assert_eq!(lead.rule_filter.as_deref(), Some(r#"HASCATEGORY("Lead")"#));
    assert_eq!(
        lead.rule_test.as_deref(),
        Some("AGGCOUNT(GLUEDSHAPES(0)) > 1")
    );
    let fuse = validation.rule(1, 3).expect("rule 3 of set 1");
    assert_eq!(fuse.rule_target, Some(1));
    assert_eq!(
        fuse.rule_test.as_deref(),
        Some(r#"AGGCOUNT(FILTERSET(SHAPESONPAGE(), "HASCATEGORY(""Fuse"")")) > 0"#)
    );
    assert_eq!(validation.rule(1, 4).unwrap().ignored, Some(true));

    // The lookups an issue's RuleInfo feed.
    assert_eq!(
        validation.rule_set(1).unwrap().name_u.as_deref(),
        Some("Wiring checks")
    );
    assert!(validation.rule_set(2).is_none());
    assert!(validation.rule(1, 5).is_none());
    assert!(validation.rule(2, 1).is_none());

    // Present and empty is not absent.
    assert_eq!(validation.issues, Some(Issues::default()));
}

/// Second shipped ruleset shape (#470): the large set — 76 rules under
/// one rule set, three of them page-targeted — whose formulas escape
/// both comparisons, `<` as `&lt;` and `>` as `&gt;`.
#[test]
fn validation_ruleset_with_escaped_comparisons_round_trips() {
    let mut rules = String::new();
    for n in 1..=76 {
        let target = if matches!(n, 9 | 40 | 61) {
            " RuleTarget='1'"
        } else {
            ""
        };
        rules.push_str(&format!(
            "<Rule ID='{n}' NameU='Gate{n}' Category='Gates'{target}>
<RuleFilter>AGGCOUNT(CONNECTEDSHAPES(0)) &lt; {n}</RuleFilter>
<RuleTest>Width &gt; 0.0{n}</RuleTest>
</Rule>
"
        ));
    }
    let xml = format!(
        "<?xml version='1.0' encoding='utf-8' ?>
<Validation {VALIDATION_XMLNS}>
<ValidationProperties ShowIgnored='0'/>
<RuleSets>
<RuleSet ID='1' NameU='Gate checks' Description='Checks the gates of a logic sheet.'>
<RuleSetFlags/>
{rules}</RuleSet>
</RuleSets>
<Issues/>
</Validation>"
    );
    let validation = round_trip_validation(&xml);
    let set = &validation.rule_sets.as_ref().unwrap().rule_sets[0];
    assert_eq!(set.rules.len(), 76);
    let page_targeted: Vec<i64> = set
        .rules
        .iter()
        .filter(|rule| rule.rule_target == Some(1))
        .map(|rule| rule.id)
        .collect();
    assert_eq!(page_targeted, [9, 40, 61]);
    let last = set.rule(76).expect("rule 76");
    assert_eq!(
        last.rule_filter.as_deref(),
        Some("AGGCOUNT(CONNECTEDSHAPES(0)) < 76")
    );
    assert_eq!(last.rule_test.as_deref(), Some("Width > 0.076"));
    assert!(set.rules.iter().all(|rule| {
        rule.rule_filter
            .as_deref()
            .is_some_and(|f| f.starts_with("AGGCOUNT(CONNECTEDSHAPES(0)) < "))
            && rule.rule_test.is_some()
    }));
}

/// Third shipped ruleset shape (#470): a rule set carrying the localized
/// `Name` attribute beside `NameU`, and 27 rules — one page-targeted —
/// whose `<RuleFilter/>` and `<RuleTest/>` are empty self-closing
/// elements: present, and no formula.
#[test]
fn validation_ruleset_with_empty_filter_and_test_round_trips() {
    let mut rules = String::new();
    for n in 1..=27 {
        let target = if n == 9 { " RuleTarget='1'" } else { "" };
        rules.push_str(&format!(
            "<Rule ID='{n}' NameU='Step{n}' Category='Steps'{target}><RuleFilter/><RuleTest/></Rule>\n"
        ));
    }
    let xml = format!(
        "<Validation {VALIDATION_XMLNS}><ValidationProperties ShowIgnored='0'/><RuleSets><RuleSet ID='1' Name='Review steps' NameU='ReviewSteps' Description='Checks that a review is wired end to end.'><RuleSetFlags/>\n{rules}</RuleSet></RuleSets><Issues/></Validation>"
    );
    let validation = round_trip_validation(&xml);
    let set = &validation.rule_sets.as_ref().unwrap().rule_sets[0];
    assert_eq!(
        (set.id, set.name.as_deref(), set.name_u.as_deref()),
        (1, Some("Review steps"), Some("ReviewSteps"))
    );
    assert_eq!(set.rules.len(), 27);
    assert!(set.rules.iter().all(|rule| {
        rule.rule_filter.as_deref() == Some("") && rule.rule_test.as_deref() == Some("")
    }));
    assert_eq!(
        set.rules
            .iter()
            .filter(|rule| rule.rule_target.is_some())
            .count(),
        1
    );
}

/// `<Issues>` (no shipped template carries one: authored from the
/// schema). Each issue names its target page and shape and the rule it
/// came from, `Ignored` reads typed, and the lookups follow an issue's
/// `RuleInfo` to the rule. A document-level issue's target carries the
/// `0xFFFFFFFF` the schema allows in place of a page and a shape.
#[test]
fn validation_issues_read_their_target_and_rule() {
    let xml = format!(
        r#"<Validation {VALIDATION_XMLNS}>
<RuleSets><RuleSet ID='1' NameU='Wiring checks'><RuleSetFlags/><Rule ID='1' NameU='LooseLead'><RuleFilter>HASCATEGORY("Lead")</RuleFilter><RuleTest>AGGCOUNT(GLUEDSHAPES(0)) &gt; 1</RuleTest></Rule><Rule ID='2' NameU='UnlabelledPart'><RuleFilter>ONLAYER("Draft")</RuleFilter><RuleTest>STRSAME(SHAPETEXT(TheText), "") = FALSE()</RuleTest></Rule></RuleSet></RuleSets>
<Issues>
<Issue ID='1' Ignored='0'><IssueTarget PageID='0' ShapeID='7'/><RuleInfo RuleSetID='1' RuleID='2'/></Issue>
<Issue ID='2' Ignored='true'><IssueTarget PageID='1' ShapeID='12'/><RuleInfo RuleSetID='1' RuleID='1'/></Issue>
<Issue ID='3'><IssueTarget PageID='4294967295' ShapeID='4294967295'/><RuleInfo RuleSetID='1' RuleID='2'/></Issue>
</Issues>
</Validation>"#
    );
    let validation = round_trip_validation(&xml);
    let issues = &validation.issues.as_ref().expect("issues").issues;
    assert_eq!(issues.len(), 3);

    let (open, ignored, document) = (&issues[0], &issues[1], &issues[2]);
    assert_eq!((open.id, open.ignored), (1, Some(false)));
    assert_eq!((ignored.id, ignored.ignored), (2, Some(true)));
    let target = open.target.as_ref().expect("target");
    assert_eq!((target.page_id, target.shape_id), (0, 7));
    let info = open.rule_info.as_ref().expect("rule info");
    assert_eq!((info.rule_set_id, info.rule_id), (1, 2));

    let rule = validation
        .rule(info.rule_set_id, info.rule_id)
        .expect("the issue's rule");
    assert_eq!(rule.name_u.as_deref(), Some("UnlabelledPart"));
    assert_eq!(
        ignored.target.as_ref().map(|t| (t.page_id, t.shape_id)),
        Some((1, 12))
    );
    let untargeted = document.target.as_ref().expect("document-level target");
    assert_eq!(
        (untargeted.page_id, untargeted.shape_id),
        (0xFFFF_FFFF, 0xFFFF_FFFF)
    );
    assert_eq!(document.ignored, None);
}

/// Every attribute the schema defines reads typed (#470), in both
/// boolean spellings; one spelled some other way reads as absent and
/// survives in the verbatim attribute list.
#[test]
fn validation_reads_every_schema_attribute() {
    let xml = format!(
        r#"<Validation {VALIDATION_XMLNS}><ValidationProperties LastValidated='2026-12-08T01:02:03Z' ShowIgnored='true'/>
<RuleSets><RuleSet ID='3' Name='Checks' NameU='ChecksU' Description='House checks.' Enabled='false'><RuleSetFlags Hidden='true'/><Rule ID='7' NameU='LooseLead' Category='Leads' Description='A lead leaves one end unglued.' RuleTarget='1' Ignored='1'><RuleTest>Width &gt; 1</RuleTest></Rule></RuleSet></RuleSets>
<Issues><Issue ID='4' Ignored='maybe'><IssueTarget PageID='1' ShapeID='2' Kind='soft'/><RuleInfo RuleSetID='3' RuleID='7'/></Issue></Issues></Validation>"#
    );
    let validation = round_trip_validation(&xml);

    let properties = validation.properties.as_ref().unwrap();
    assert_eq!(properties.show_ignored, Some(true));
    assert_eq!(
        properties.last_validated.as_deref(),
        Some("2026-12-08T01:02:03Z")
    );
    let set = &validation.rule_sets.as_ref().unwrap().rule_sets[0];
    assert_eq!(
        (
            set.id,
            set.name.as_deref(),
            set.name_u.as_deref(),
            set.description.as_deref(),
            set.enabled
        ),
        (
            3,
            Some("Checks"),
            Some("ChecksU"),
            Some("House checks."),
            Some(false)
        )
    );
    assert_eq!(set.flags.as_ref().unwrap().hidden, Some(true));
    let rule = &set.rules[0];
    assert_eq!(
        (
            rule.id,
            rule.name_u.as_deref(),
            rule.category.as_deref(),
            rule.description.as_deref(),
            rule.rule_target,
            rule.ignored
        ),
        (
            7,
            Some("LooseLead"),
            Some("Leads"),
            Some("A lead leaves one end unglued."),
            Some(1),
            Some(true)
        )
    );
    // No RuleFilter at all: absent, not empty.
    assert_eq!(rule.rule_filter, None);
    assert_eq!(rule.rule_test.as_deref(), Some("Width > 1"));
    let issue = &validation.issues.as_ref().unwrap().issues[0];
    assert_eq!((issue.id, issue.ignored), (4, None));
    assert!(issue
        .attrs
        .contains(&(String::from("Ignored"), String::from("maybe"))));
    let target = issue.target.as_ref().unwrap();
    assert_eq!((target.page_id, target.shape_id), (1, 2));
    assert!(target
        .attrs
        .contains(&(String::from("Kind"), String::from("soft"))));
    let info = issue.rule_info.as_ref().unwrap();
    assert_eq!((info.rule_set_id, info.rule_id), (3, 7));
}

/// Everything the schema does not describe survives where it was read
/// (#470): an unknown root child between the known ones, an unknown
/// attribute, unknown children inside the rule set and inside a rule —
/// and a `RuleFilter` that carries an attribute, kept verbatim rather
/// than typed.
#[test]
fn validation_keeps_what_the_model_does_not_interpret() {
    let xml = format!(
        r#"<Validation {VALIDATION_XMLNS}>
<ValidationProperties ShowIgnored='0'/>
<Extension LastUsed='2026-12-08'/>
<RuleSets>
<RuleSet ID='1' NameU='Wiring checks' Revision='4'>
<RuleSetFlags/>
<Rule ID='1' NameU='LooseLead'><RuleFilter>HASCATEGORY("Lead")</RuleFilter><RuleFilter xml:space='default'>ROLE()=1</RuleFilter></Rule>
<Note>draft</Note>
<Rule ID='2' NameU='ThinLead'><RuleTest>Width &gt; 0.01</RuleTest><Hint Kind='soft'/></Rule>
</RuleSet>
<Template For='page'/>
</RuleSets>
</Validation>"#
    );
    let validation = round_trip_validation(&xml);

    // After the one known child that preceded it (the properties).
    assert_eq!(validation.raw.len(), 1);
    let (after, extension) = &validation.raw[0];
    assert_eq!((*after, extension.name.as_str()), (1, "Extension"));
    let sets = validation.rule_sets.as_ref().unwrap();
    assert_eq!(sets.raw.len(), 1);
    let (after, template) = &sets.raw[0];
    assert_eq!((*after, template.name.as_str()), (1, "Template"));
    let set = &sets.rule_sets[0];
    assert_eq!(
        set.attrs
            .iter()
            .find(|(k, _)| k == "Revision")
            .map(|(_, v)| v.as_str()),
        Some("4")
    );
    // After the flags (one known child) and the first rule (another).
    assert_eq!((set.rules.len(), set.raw.len()), (2, 1));
    let (after, note) = &set.raw[0];
    assert_eq!((*after, note.name.as_str()), (2, "Note"));

    let loose = set.rule(1).unwrap();
    assert_eq!(loose.rule_filter.as_deref(), Some(r#"HASCATEGORY("Lead")"#));
    assert_eq!(loose.rule_test, None);
    assert_eq!(loose.raw.len(), 1);
    let (after, second) = &loose.raw[0];
    assert_eq!((*after, second.name.as_str()), (1, "RuleFilter"));
    assert!(second.attrs.iter().any(|(k, _)| k == "xml:space"));

    // A lone RuleTest is the first known child; the hint follows it.
    let thin = set.rule(2).unwrap();
    assert_eq!(thin.rule_filter, None);
    assert_eq!(thin.rule_test.as_deref(), Some("Width > 0.01"));
    assert_eq!(thin.raw.len(), 1);
    let (after, hint) = &thin.raw[0];
    assert_eq!((*after, hint.name.as_str()), (1, "Hint"));
    assert_eq!(validation.issues, None);
}

/// What the schema leaves out stays out (#470): the three root
/// containers are optional, an empty one is not an absent one, and a
/// rule's two string-content elements come and go one without the
/// other.
#[test]
fn validation_absent_containers_stay_absent() {
    let bare = round_trip_validation(&format!("<Validation {VALIDATION_XMLNS}/>"));
    assert_eq!(
        bare,
        Validation {
            attrs: bare.attrs.clone(),
            ..Default::default()
        }
    );
    assert!(bare.rule_set(1).is_none() && bare.rule(1, 1).is_none());

    let issues_only = round_trip_validation(&format!(
        "<Validation {VALIDATION_XMLNS}><Issues/></Validation>"
    ));
    assert!(issues_only.properties.is_none() && issues_only.rule_sets.is_none());
    assert_eq!(issues_only.issues, Some(Issues::default()));

    let sets_only = round_trip_validation(&format!(
        "<Validation {VALIDATION_XMLNS}><RuleSets/></Validation>"
    ));
    assert_eq!(sets_only.rule_sets, Some(RuleSets::default()));
    assert!(sets_only.issues.is_none() && sets_only.properties.is_none());

    // The paired and the self-closing spellings of an empty element
    // read as one model.
    let paired = format!(
        "<Validation {VALIDATION_XMLNS}><RuleSets><RuleSet ID='1' NameU='S'><RuleSetFlags>  </RuleSetFlags><Rule ID='1' NameU='R'><RuleFilter></RuleFilter></Rule></RuleSet></RuleSets></Validation>"
    );
    let closed = format!(
        "<Validation {VALIDATION_XMLNS}><RuleSets><RuleSet ID='1' NameU='S'><RuleSetFlags/><Rule ID='1' NameU='R'><RuleFilter/></Rule></RuleSet></RuleSets></Validation>"
    );
    let validation = round_trip_validation(&paired);
    assert_eq!(
        validation,
        crate::parse::parse_validation_xml(&closed).unwrap()
    );
    let set = &validation.rule_sets.as_ref().unwrap().rule_sets[0];
    assert_eq!(set.flags, Some(RuleSetFlags::default()));
    assert_eq!(set.rules[0].rule_filter, Some(String::new()));
    assert_eq!(set.rules[0].rule_test, None);
}

/// A validation built in code writes from its typed fields, and what it
/// writes reads back as the same validation (#470).
#[test]
fn validation_built_in_code_writes_from_its_fields() {
    let built = Validation {
        properties: Some(ValidationProperties {
            show_ignored: Some(true),
            last_validated: Some("2026-12-08T00:00:00Z".into()),
            ..Default::default()
        }),
        rule_sets: Some(RuleSets {
            rule_sets: vec![RuleSet {
                id: 1,
                name_u: Some("Wiring checks".into()),
                enabled: Some(false),
                flags: Some(RuleSetFlags {
                    hidden: Some(true),
                    ..Default::default()
                }),
                rules: vec![Rule {
                    id: 1,
                    name_u: Some("LooseLead".into()),
                    category: Some("Leads".into()),
                    description: Some("A lead leaves one end unglued.".into()),
                    rule_target: Some(1),
                    ignored: Some(true),
                    rule_filter: Some(r#"HASCATEGORY("Lead")"#.into()),
                    rule_test: Some("AGGCOUNT(GLUEDSHAPES(0)) > 1".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        }),
        issues: Some(Issues {
            issues: vec![Issue {
                id: 5,
                ignored: Some(true),
                target: Some(IssueTarget {
                    page_id: 0,
                    shape_id: 7,
                    ..Default::default()
                }),
                rule_info: Some(RuleInfo {
                    rule_set_id: 1,
                    rule_id: 1,
                    ..Default::default()
                }),
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    let written = crate::write::validation_xml(&built);
    let read = crate::parse::parse_validation_xml(&written).unwrap();

    // The namespaces on a root that had none, and booleans in Visio's
    // own spelling.
    assert!(
        written.starts_with(concat!(
            r#"<?xml version="1.0" encoding="utf-8" standalone="yes"?>"#,
            "\n",
            r#"<Validation xmlns="http://schemas.microsoft.com/office/visio/2012/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
        )),
        "{written}"
    );
    for fragment in [
        r#"<ValidationProperties LastValidated="2026-12-08T00:00:00Z" ShowIgnored="1"/>"#,
        r#"<RuleSet ID="1" NameU="Wiring checks" Enabled="0">"#,
        r#"<RuleSetFlags Hidden="1"/>"#,
        r#"<Rule ID="1" NameU="LooseLead" Category="Leads" Description="A lead leaves one end unglued." RuleTarget="1" Ignored="1"><RuleFilter>HASCATEGORY("Lead")</RuleFilter><RuleTest>AGGCOUNT(GLUEDSHAPES(0)) &gt; 1</RuleTest></Rule>"#,
        r#"<Issues><Issue ID="5" Ignored="1"><IssueTarget PageID="0" ShapeID="7"/><RuleInfo RuleSetID="1" RuleID="1"/></Issue></Issues>"#,
    ] {
        assert!(
            written.contains(fragment),
            "missing {fragment:?} in\n{written}"
        );
    }
    assert_eq!(read.rule_set(1).unwrap().rules[0].rule_target, Some(1));
    assert_eq!(
        read.issues.as_ref().unwrap().issues[0]
            .target
            .as_ref()
            .unwrap()
            .shape_id,
        7
    );
    // And what it reads back as writes to the very same text.
    assert_eq!(crate::write::validation_xml(&read), written);
}

/// The reader refuses what is not a validation part (#470) — the
/// condition the opener's unmodeled fallback stands on. That includes a
/// part cut off before its root closes, even after a complete child: a
/// truncated part must not read as a shorter valid one. And a part with
/// content after its root (CodeRabbit on #470): the tail is neither
/// modeled nor written, and a malformed one is not even caught by the
/// round-trip verifier, so it must refuse rather than save without it.
/// The same goes for character data where the schema allows elements
/// only (CodeRabbit on PR #523): at any depth, before the root too —
/// plain text, a CDATA section, or an entity reference. The model has no
/// place to keep it, so a save would drop it.
#[test]
fn validation_reader_refuses_what_is_not_a_validation_part() {
    for xml in [
        "",
        "<Other/>",
        "<RuleSets/>",
        "<Validation>",
        "<Validation><RuleSets>",
        "<Validation><RuleSets/><Issues/>",
        "<Validation><RuleSets><RuleSet ID='1' NameU='Checks'><Rule ID='1' NameU='LooseLead'/></RuleSet></RuleSets>",
        "<Validation/>junk",
        "<Validation><Issues/></Validation><",
        "<Validation><Issues/></Validation>trailing text",
        "<Validation><Issues/></Validation><Validation/>",
        "stray text<Validation><Issues/></Validation>",
        "&amp;<Validation><Issues/></Validation>",
        "<![CDATA[x]]><Validation><Issues/></Validation>",
        "<Validation>stray text<Issues/></Validation>",
        "<Validation><RuleSets>stray text<RuleSet ID='1' NameU='Checks'/></RuleSets></Validation>",
        "<Validation><RuleSets><RuleSet ID='1' NameU='Checks'><Rule ID='1' NameU='LooseLead'/>stray text</RuleSet></RuleSets></Validation>",
        "<Validation><RuleSets><RuleSet ID='1' NameU='Checks'><Rule ID='1' NameU='LooseLead'><RuleFilter>x</RuleFilter>stray text</Rule></RuleSet></RuleSets></Validation>",
        "<Validation><Issues><![CDATA[not an issue]]></Issues></Validation>",
        "<Validation><Issues>&amp;</Issues></Validation>",
    ] {
        assert!(
            crate::parse::parse_validation_xml(xml).is_err(),
            "{xml:?} should not parse"
        );
    }
}

/// Formatting between children is not character data to the model
/// (#470): whitespace, comments, and processing instructions may sit
/// anywhere an elements-only container allows them, at every depth, and
/// the part still reads whole. The writer drops the comments and the
/// processing instruction, as it does crate-wide.
#[test]
fn validation_reader_accepts_formatting_between_children() {
    let xml = format!(
        r#"<Validation {VALIDATION_XMLNS}>
  <!-- drafted by hand -->
  <ValidationProperties ShowIgnored='0'/>
  <RuleSets>
	<?tool hint?>
	<RuleSet ID='1' NameU='Wiring checks'>
	  <RuleSetFlags/>
	  <Rule ID='1' NameU='LooseLead'>

	    <RuleFilter>HASCATEGORY("Lead")</RuleFilter>
	    <RuleTest>Width &gt; 1</RuleTest>

	  </Rule>
	</RuleSet>
  </RuleSets>
  <Issues>
  </Issues>
</Validation>"#
    );
    let validation = round_trip_validation(&xml);
    assert_eq!(
        validation.properties.as_ref().unwrap().show_ignored,
        Some(false)
    );
    let rule = validation.rule(1, 1).unwrap();
    assert_eq!(rule.rule_filter.as_deref(), Some(r#"HASCATEGORY("Lead")"#));
    assert_eq!(rule.rule_test.as_deref(), Some("Width > 1"));
    assert!(validation.issues.as_ref().unwrap().issues.is_empty());
}

/// What may follow the root (#470): the whitespace, comments, and
/// processing instructions a save or a person leaves after it — and,
/// before the root, a declaration, a comment, and the byte-order mark an
/// editor leaves at the very start. The part still parses, whole.
#[test]
fn validation_reader_accepts_what_may_follow_the_root() {
    for (xml, carries_issues) in [
        ("<Validation/>", false),
        ("<Validation>\n  <Issues/>\n</Validation>\n", true),
        (
            "<Validation><Issues/></Validation><!-- saved by a tool -->\n<?tool hint?>",
            true,
        ),
        (
            "<?xml version='1.0' encoding='utf-8'?>\n<!-- drafting notes -->\n<Validation><Issues/></Validation>\n",
            true,
        ),
        (
            "\u{feff}<?xml version='1.0' encoding='utf-8'?>\n<Validation><Issues/></Validation>\n",
            true,
        ),
    ] {
        let validation = crate::parse::parse_validation_xml(xml)
            .unwrap_or_else(|e| panic!("{xml:?} should parse: {e:#}"));
        assert_eq!(
            validation.issues.is_some(),
            carries_issues,
            "{xml:?}: the part did not read whole"
        );
    }
}

/// The reader refuses an attribute it cannot read, wherever it is
/// (CodeRabbit on PR #523). The attribute lists drop such an attribute —
/// a duplicate, a bare one — so `<Issues broken='x' broken='y'/>` used to
/// parse with one `broken`, and a save wrote the tag without the other.
/// `canonical_form` drops the same attribute on both sides, so the
/// verifier called the changed part equal. That includes tags nested in
/// a child kept verbatim, whose inner XML is reconstructed from the same
/// attribute lists.
#[test]
fn validation_reader_refuses_an_attribute_it_cannot_read() {
    for xml in [
        "<Validation xmlns='a' xmlns='b'/>",
        "<Validation><Issues broken='x' broken='y'/></Validation>",
        "<Validation><Issues broken/></Validation>",
        "<Validation><Extension><Inner broken='1' broken='2'/></Extension></Validation>",
        "<Validation><Extension><Inner broken/></Extension></Validation>",
        "<Validation><RuleSets><RuleSet ID='1' NameU='Checks'><Rule ID='1' NameU='LooseLead'><RuleFilter>a<b Hint broken/></RuleFilter></Rule></RuleSet></RuleSets></Validation>",
    ] {
        assert!(
            crate::parse::parse_validation_xml(xml).is_err(),
            "{xml:?} should not parse"
        );
    }
}

/// A CDATA section is character data, not markup: text in it that looks
/// like a tag with a broken attribute does not make the part's
/// attributes malformed.
#[test]
fn validation_reader_reads_cdata_that_looks_like_a_broken_tag() {
    let xml = format!(
        r#"<Validation {VALIDATION_XMLNS}><RuleSets><RuleSet ID='1' NameU='Checks'><Rule ID='1' NameU='LooseLead'><RuleFilter><![CDATA[<a x='1' x='2' b/>]]></RuleFilter></Rule></RuleSet></RuleSets></Validation>"#
    );
    let validation = round_trip_validation(&xml);
    let rule = validation.rule(1, 1).unwrap();
    assert_eq!(rule.rule_filter.as_deref(), Some("<a x='1' x='2' b/>"));
}

/// A formula wrapped in a CDATA section is character data like any
/// other (CodeRabbit on #470): it reads typed, so the read API surfaces
/// the formula, and the writer's escaped spelling is canonically equal
/// to the source — also when CDATA sections and entity references share
/// one element. A `RuleTest` with a child element inside is still not
/// character data, and stays verbatim.
///
/// The spaces here sit inside a CDATA section, not alone between two
/// character-data events: `canonical_form` drops a whitespace-only text
/// node wherever it finds one (#522), so such a source and its
/// re-serialization compare unequal until that is fixed.
#[test]
fn validation_reads_cdata_formulas_as_text() {
    let xml = format!(
        r#"<Validation {VALIDATION_XMLNS}><RuleSets><RuleSet ID='1' NameU='Sizing'>
<Rule ID='1' NameU='TooWide'><RuleFilter><![CDATA[HASCATEGORY("Lead")]]></RuleFilter><RuleTest><![CDATA[Width > 1 ]]>&amp;<![CDATA[ Height < 2]]></RuleTest></Rule>
<Rule ID='2' NameU='Nested'><RuleTest>Width &gt; 1<Hint Kind='soft'/></RuleTest></Rule>
</RuleSet></RuleSets></Validation>"#
    );
    let validation = round_trip_validation(&xml);

    let wide = validation.rule(1, 1).unwrap();
    assert_eq!(wide.rule_filter.as_deref(), Some(r#"HASCATEGORY("Lead")"#));
    assert_eq!(wide.rule_test.as_deref(), Some("Width > 1 & Height < 2"));
    assert!(wide.raw.is_empty(), "character data needs no verbatim copy");

    let nested = validation.rule(1, 2).unwrap();
    assert_eq!(
        (nested.rule_filter.is_none(), nested.rule_test.is_none()),
        (true, true)
    );
    assert_eq!(nested.raw.len(), 1);
    assert_eq!(
        (nested.raw[0].0, nested.raw[0].1.name.as_str()),
        (0, "RuleTest")
    );
}

/// A character reference decodes completely, however long (CodeRabbit
/// on PR #523): `&#0000000000065;` is `A`. The crate-wide `unescape`
/// stops collecting a reference after eleven bytes — it read the zero
/// prefix as NUL and left `065;` — and the writer then emitted the NUL,
/// a character XML does not allow. Short references read as before.
///
/// No whitespace sits alone between two references here (#522).
#[test]
fn validation_decodes_character_references_completely() {
    let xml = format!(
        r#"<Validation {VALIDATION_XMLNS}><RuleSets><RuleSet ID='1' NameU='Sizing'>
<Rule ID='1' NameU='Padded'><RuleTest>&#0000000000065;&#x000000000041;</RuleTest></Rule>
<Rule ID='2' NameU='Short'><RuleFilter>a&#65;b&#x43;c</RuleFilter><RuleTest>Width &gt; 1, &amp; a &lt; 2; &quot;d&quot;, &apos;e&apos;</RuleTest></Rule>
</RuleSet></RuleSets></Validation>"#
    );
    let validation = round_trip_validation(&xml);
    assert_eq!(
        validation.rule(1, 1).unwrap().rule_test.as_deref(),
        Some("AA")
    );
    let short = validation.rule(1, 2).unwrap();
    assert_eq!(short.rule_filter.as_deref(), Some("aAbCc"));
    assert_eq!(
        short.rule_test.as_deref(),
        Some("Width > 1, & a < 2; \"d\", 'e'")
    );
}

/// A reference the formula fields cannot decode refuses the part
/// (CodeRabbit on PR #523), so the fallback keeps the bytes: an
/// undefined entity, a malformed number, a code that is not a character
/// XML allows, or a `&` that does not end a reference. Either field,
/// alone or among decodable text.
#[test]
fn validation_reader_refuses_a_reference_it_cannot_decode() {
    for reference in [
        "&foo;",
        "&nbsp;",
        "&#;",
        "&#x;",
        "&# 65;",
        "&#+65;",
        "&#X41;",
        "&#x4G;",
        "&#0;",
        "&#1;",
        "&#xB;",
        "&#xD800;",
        "&#x110000;",
        "&",
        "&amp",
        "&#65",
    ] {
        for (field, other) in [
            ("RuleTest", "<RuleFilter>a</RuleFilter>"),
            ("RuleFilter", "<RuleTest>a</RuleTest>"),
        ] {
            let xml = format!(
                r#"<Validation {VALIDATION_XMLNS}><RuleSets><RuleSet ID='1' NameU='Sizing'><Rule ID='1' NameU='Bad'>{other}<{field}>x {reference} y</{field}></Rule></RuleSet></RuleSets></Validation>"#
            );
            assert!(
                crate::parse::parse_validation_xml(&xml).is_err(),
                "{reference:?} in <{field}> should not parse"
            );
        }
    }
}

/// Carriage returns in a formula are emitted as `&#13;` (CodeRabbit on
/// PR #523): writing a literal CR lets XML line-end normalization turn
/// it into LF on a later read. Escaping for `&`, `<`, and `>` holds
/// alongside it, and a literal `&#13;` in the formula text stays
/// `&amp;#13;`.
#[test]
fn validation_formulas_preserve_carriage_returns() {
    let xml = format!(
        r#"<Validation {VALIDATION_XMLNS}><RuleSets><RuleSet ID='1' NameU='LineEnds'>
<Rule ID='1' NameU='Mixed'><RuleFilter>a &amp; b &lt; c &gt; d&#13;e</RuleFilter><RuleTest>first&#13;second&#xD;third</RuleTest></Rule>
<Rule ID='2' NameU='OnlyCr'><RuleFilter>lit &amp;#13; end</RuleFilter><RuleTest>&#13;</RuleTest></Rule>
</RuleSet></RuleSets></Validation>"#
    );
    let validation = round_trip_validation(&xml);

    let mixed = validation.rule(1, 1).unwrap();
    assert_eq!(mixed.rule_filter.as_deref(), Some("a & b < c > d\re"));
    assert_eq!(mixed.rule_test.as_deref(), Some("first\rsecond\rthird"));

    let only_cr = validation.rule(1, 2).unwrap();
    assert_eq!(only_cr.rule_filter.as_deref(), Some("lit &#13; end"));
    assert_eq!(only_cr.rule_test.as_deref(), Some("\r"));

    let written = crate::write::validation_xml(&validation);
    assert!(
        !written.contains('\r'),
        "a written formula must carry no literal CR: {written}"
    );
    assert!(written.contains("<RuleFilter>a &amp; b &lt; c &gt; d&#13;e</RuleFilter>"));
    assert!(written.contains("<RuleTest>first&#13;second&#13;third</RuleTest>"));
    assert!(written.contains("<RuleFilter>lit &amp;#13; end</RuleFilter>"));
    assert!(written.contains("<RuleTest>&#13;</RuleTest>"));
}

// ---------------------------------------------------------------------------
// Data-linking parts (#32 W2.3)
// ---------------------------------------------------------------------------

const DATA_XMLNS: &str = "xmlns='http://schemas.microsoft.com/office/visio/2012/main' \
     xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships' \
     xml:space='preserve'";

/// The round-trip contract for one data recordsets part (#32 W2.3):
/// canonical equality of the re-serialization and model equality of
/// its re-parse — the same twin gate [`round_trip_validation`] holds
/// the validation part to.
fn round_trip_data_container(xml: &str) -> DataParts {
    let data = crate::parse::parse_data_recordsets_xml(xml).expect("the recordsets part parses");
    let written = crate::write::data_recordsets_xml(&data);
    assert_eq!(
        crate::write::canonical_form(xml.as_bytes()),
        crate::write::canonical_form(written.as_bytes()),
        "the re-serialized recordsets part differs canonically"
    );
    assert_eq!(
        crate::parse::parse_data_recordsets_xml(&written).unwrap(),
        data,
        "the re-serialized recordsets part reads back differently"
    );
    data
}

/// [`round_trip_data_container`] for one ADO snapshot cache part.
fn round_trip_ado_cache(xml: &str) -> AdoCache {
    let cache = crate::parse::parse_ado_cache_xml(xml).expect("the cache part parses");
    let written = crate::write::ado_cache_xml(&cache);
    assert_eq!(
        crate::write::canonical_form(xml.as_bytes()),
        crate::write::canonical_form(written.as_bytes()),
        "the re-serialized cache part differs canonically"
    );
    assert_eq!(
        crate::parse::parse_ado_cache_xml(&written).unwrap(),
        cache,
        "the re-serialized cache part reads back differently"
    );
    cache
}

/// The witnessed container anatomy (W0's note): root state attrs, a
/// recordset with connection/checksum/state fields, its `Rel`, the
/// columns with their per-column attrs, the key with placed-row
/// values, and the `RowMap` bindings — every field the corpus
/// fixture carries reads back typed, and the raw attribute lists
/// keep what the typed fields do not name.
#[test]
fn data_container_round_trips_the_witnessed_anatomy() {
    let xml = format!(
        "<DataRecordSets NextID='2' ActiveRecordsetID='1' DataWindowOrder='1;' {DATA_XMLNS}>\
         <DataRecordSet ID='1' ConnectionID='1' TimeRefreshed='2026-12-05T11:39:43' \
         Name='visio_basic_flowchart_test' NextRowID='9' Checksum='1914585158'>\
         <Rel r:id='rId1'/>\
         <DataColumns SortColumn='Shape_Name'>\
         <DataColumn ColumnNameID='Step_ID' Name='_VisDM_Step_ID' Label='Step_ID' \
         LangID='en-AU' DataType='2' Currency='13' DisplayWidth='51' DisplayOrder='0'/>\
         <DataColumn ColumnNameID='Shape_Name' Name='_VisDM_Shape_Name' Label='Shape_Name' \
         LangID='en-AU' Currency='13' DisplayWidth='81' DisplayOrder='1'/>\
         </DataColumns>\
         <PrimaryKey ColumnNameID='Step_ID'>\
         <RowKeyValue RowID='1' Value='100'/>\
         <RowKeyValue RowID='2' Value='200'/>\
         </PrimaryKey>\
         <RowMap RowID='1' PageID='0' ShapeID='31'/>\
         <RowMap RowID='2' PageID='0' ShapeID='19'/>\
         </DataRecordSet></DataRecordSets>"
    );
    let data = round_trip_data_container(&xml);
    let recordset = &data.recordsets[0];
    assert_eq!(recordset.id, 1);
    assert_eq!(recordset.connection_id, Some(1));
    assert_eq!(
        recordset.time_refreshed.as_deref(),
        Some("2026-12-05T11:39:43")
    );
    assert_eq!(
        recordset.name.as_deref(),
        Some("visio_basic_flowchart_test")
    );
    assert_eq!(recordset.next_row_id, Some(9));
    assert_eq!(recordset.checksum.as_deref(), Some("1914585158"));
    let rel = recordset.rel.as_ref().expect("the Rel is modeled");
    assert_eq!(rel.r_id.as_deref(), Some("rId1"));
    // The full attribute list replays — not a bare synthesized `r:id`.
    assert_eq!(&rel.attrs, &[("r:id".to_string(), "rId1".to_string())]);
    let columns = recordset.columns.as_ref().expect("DataColumns");
    assert_eq!(columns.sort_column.as_deref(), Some("Shape_Name"));
    assert_eq!(columns.columns[0].column_name_id, "Step_ID");
    assert_eq!(columns.columns[0].name.as_deref(), Some("_VisDM_Step_ID"));
    assert_eq!(columns.columns[0].data_type.as_deref(), Some("2"));
    assert_eq!(columns.columns[1].data_type, None);
    // The typed fields do not name LangID/Currency/DisplayWidth —
    // the raw list keeps them, so a save writes them back.
    assert!(columns.columns[0]
        .attrs
        .contains(&("DisplayWidth".to_string(), "51".to_string())));
    let key = recordset.primary_key.as_ref().expect("PrimaryKey");
    assert_eq!(key.column_name_id.as_deref(), Some("Step_ID"));
    assert_eq!(
        key.row_values
            .iter()
            .map(|v| (v.row_id, v.value.as_str()))
            .collect::<Vec<_>>(),
        vec![(1, "100"), (2, "200")]
    );
    assert_eq!(
        recordset
            .row_maps
            .iter()
            .map(|m| (m.row_id, m.page_id, m.shape_id))
            .collect::<Vec<_>>(),
        vec![(1, 0, 31), (2, 0, 19)]
    );
}

/// The W2.7 conflict records round-trip typed: `RefreshOverwriteAll`
/// rides the recordset's attribute list (verbatim, like every
/// stored attribute), and `RefreshConflict` records parse and
/// re-serialize in their canonical place — after the `RowMap`s they
/// flag (a foreign source spelling them earlier re-serializes
/// there; the round-trip verifier's canonical diff flags the move).
#[test]
fn data_container_round_trips_the_conflict_records() {
    let xml = format!(
        "<DataRecordSets NextID='2' {DATA_XMLNS}>\
         <DataRecordSet ID='1' TimeRefreshed='2026-12-20T00:00:00' NextRowID='3' \
         RefreshOverwriteAll='0'>\
         <Rel r:id='rId1'/>\
         <DataColumns SortColumn='Step_ID'>\
         <DataColumn ColumnNameID='Step_ID' Name='_VisDM_Step_ID' Label='Step_ID' \
         DataType='2' Currency='13' DisplayWidth='51' DisplayOrder='0'/>\
         </DataColumns>\
         <PrimaryKey ColumnNameID='Step_ID'>\
         <RowKeyValue RowID='1' Value='100'/>\
         </PrimaryKey>\
         <RowMap RowID='1' PageID='0' ShapeID='31'/>\
         <RefreshConflict RowID='1' PageID='0' ShapeID='31'/>\
         <RefreshConflict RowID='2' PageID='0' ShapeID='19' Foreign='kept'/>\
         </DataRecordSet></DataRecordSets>"
    );
    let data = round_trip_data_container(&xml);
    let recordset = &data.recordsets[0];
    assert!(
        recordset
            .attrs
            .contains(&("RefreshOverwriteAll".to_string(), "0".to_string())),
        "the mode rides the stored attribute list"
    );
    assert_eq!(
        recordset
            .refresh_conflicts
            .iter()
            .map(|c| (c.row_id, c.page_id, c.shape_id))
            .collect::<Vec<_>>(),
        vec![(1, 0, 31), (2, 0, 19)]
    );
    // A record built in code (attrs empty) serializes from its typed
    // fields — the minting shape the W2.7 recompute writes.
    assert!(
        recordset.refresh_conflicts[1]
            .attrs
            .contains(&("Foreign".to_string(), "kept".to_string())),
        "foreign attributes replay"
    );
    let mut minted = data.clone();
    minted.recordsets[0].refresh_conflicts = vec![RefreshConflict {
        row_id: 9,
        page_id: 0,
        shape_id: 4,
        attrs: Vec::new(),
    }];
    let written = crate::write::data_recordsets_xml(&minted);
    assert!(
        written.contains("<RefreshConflict RowID=\"9\" PageID=\"0\" ShapeID=\"4\"/>"),
        "the synth spelling: {written}"
    );
    // And it re-reads to the same record — typed fields equal, the
    // re-parse carrying the attrs the synth wrote (the parsed/built
    // distinction every container here keeps).
    let reread = crate::parse::parse_data_recordsets_xml(&written).unwrap();
    let reread = &reread.recordsets[0].refresh_conflicts;
    assert_eq!(reread.len(), 1);
    assert_eq!(
        (reread[0].row_id, reread[0].page_id, reread[0].shape_id),
        (9, 0, 4)
    );
    assert_eq!(
        reread[0].attrs,
        vec![
            ("RowID".to_string(), "9".to_string()),
            ("PageID".to_string(), "0".to_string()),
            ("ShapeID".to_string(), "4".to_string()),
        ]
    );
}

/// The dc-authored import shape (W2.2): no ConnectionID, no Checksum,
/// a `PrimaryKey` with NO placed rows, no RowMap — and formatting
/// independent of the witness (single quotes, tabs, newlines between
/// elements all canonically equal).
#[test]
fn data_container_round_trips_the_authored_import_shape() {
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n\
         <DataRecordSets NextID='2' ActiveRecordsetID='1' DataWindowOrder='1;' {DATA_XMLNS}>\n\
         \t<DataRecordSet ID='1' TimeRefreshed='2026-12-05T11:39:43' Name='t' NextRowID='3'>\n\
         \t\t<Rel r:id='rId1'/>\n\
         \t\t<DataColumns SortColumn='id'>\
         <DataColumn ColumnNameID='id' Name='_VisDM_id' Label='id' LangID='en-US' \
         DataType='2' Currency='13' DisplayWidth='75' DisplayOrder='0'/>\
         </DataColumns>\n\
         \t\t<PrimaryKey ColumnNameID='id'/>\n\
         \t</DataRecordSet>\n\
         </DataRecordSets>\n"
    );
    let data = round_trip_data_container(&xml);
    let recordset = &data.recordsets[0];
    assert_eq!(recordset.connection_id, None);
    assert_eq!(recordset.checksum, None);
    let key = recordset.primary_key.as_ref().expect("PrimaryKey");
    assert!(key.row_values.is_empty(), "nothing is placed at import");
    assert!(recordset.row_maps.is_empty());
    assert!(recordset.raw.is_empty());
}

/// Unknown children of every container replay verbatim where they
/// were read — root, recordset, columns, and key.
#[test]
fn data_container_keeps_unknown_children_verbatim() {
    let xml = format!(
        "<DataRecordSets NextID='2' {DATA_XMLNS}>\
         <VendorNote where='root'/>\
         <DataRecordSet ID='1' NextRowID='2'>\
         <VendorNote where='before-columns'/>\
         <DataColumns>\
         <VendorNote where='among-columns'/>\
         </DataColumns>\
         <PrimaryKey ColumnNameID='id'>\
         <VendorNote where='among-values'/>\
         </PrimaryKey>\
         <VendorNote where='after-key'/>\
         </DataRecordSet>\
         <VendorNote where='trailing-root'/>\
         </DataRecordSets>"
    );
    let data = round_trip_data_container(&xml);
    let recordset = &data.recordsets[0];
    // The counts put each unknown child back where it was read: root
    // before the recordset, and the trailing one after it.
    assert_eq!(data.raw[0].0, 0);
    assert_eq!(data.raw[1].0, 1);
    assert_eq!(data.raw[0].1.name, "VendorNote");
    // Inside the recordset: known children are DataColumns(0),
    // PrimaryKey(1), RowMaps(2+) — this fixture carries no Rel — so
    // the notes read before the columns and after the key carry
    // counts 0 and 2.
    assert_eq!(recordset.raw[0].0, 0);
    assert_eq!(recordset.raw[1].0, 2);
    assert_eq!(
        recordset.columns.as_ref().unwrap().raw[0].1.name,
        "VendorNote"
    );
    assert_eq!(
        recordset.primary_key.as_ref().unwrap().raw[0].1.name,
        "VendorNote"
    );
    // And the writer replays them: the serialized part carries every
    // note (the canonical gate above already proved order survives).
    let written = crate::write::data_recordsets_xml(&data);
    for place in [
        "where=\"root\"",
        "where=\"before-columns\"",
        "where=\"among-columns\"",
        "where=\"among-values\"",
        "where=\"after-key\"",
        "where=\"trailing-root\"",
    ] {
        assert!(written.contains(place), "missing {place} in {written}");
    }
}

/// The witnessed cache anatomy: the `c0` RowID attribute type
/// leading, string/float datatypes, `s:extends`, rows with omitted
/// attributes (the ADO null), and whitespace layout the canonical
/// form is indifferent to.
#[test]
fn ado_cache_round_trips_the_witnessed_anatomy() {
    let xml = "\
<xml xmlns:s='uuid:BDC6E3F0-6DA3-11d1-A2A3-00AA00C14882' \
xmlns:dt='uuid:C2F41010-65B3-11d1-A29F-00AA00C14882' \
xmlns:rs='urn:schemas-microsoft-com:rowset' xmlns:z='#RowsetSchema'>\n\
\t<s:Schema id='RowsetSchema'>\n\
\t\t<s:ElementType name='row' content='eltOnly' rs:updatable='true'>\n\
\t\t\t<s:AttributeType name='c0' rs:name='_Visio_RowID_' rs:number='1'>\n\
\t\t\t\t<s:datatype dt:type='int' dt:maxLength='4'/>\n\
\t\t\t</s:AttributeType>\n\
\t\t\t<s:AttributeType name='Step_ID' rs:number='2'>\n\
\t\t\t\t<s:datatype dt:type='float' dt:maxLength='8'/>\n\
\t\t\t</s:AttributeType>\n\
\t\t\t<s:AttributeType name='Name' rs:number='3'>\n\
\t\t\t\t<s:datatype dt:type='string' dt:maxLength='255'/>\n\
\t\t\t</s:AttributeType>\n\
\t\t\t<s:extends type='rs:rowbase'/>\n\
\t\t</s:ElementType>\n\
\t</s:Schema>\n\
\t<rs:data>\n\
\t\t<z:row c0='1' Step_ID='100' Name='a'/>\n\
\t\t<z:row c0='2' Name='b'/>\n\
\t</rs:data>\n\
</xml>\n";
    let cache = round_trip_ado_cache(xml);
    assert_eq!(cache.attribute_types.len(), 3);
    assert!(cache.attribute_types[0]
        .attrs
        .contains(&("name".to_string(), "c0".to_string())));
    assert!(cache.attribute_types[0]
        .attrs
        .contains(&("rs:name".to_string(), "_Visio_RowID_".to_string())));
    assert_eq!(
        cache.attribute_types[2].datatype.as_ref().unwrap(),
        &vec![
            ("dt:type".to_string(), "string".to_string()),
            ("dt:maxLength".to_string(), "255".to_string())
        ]
    );
    assert_eq!(
        cache.extends.as_ref().unwrap(),
        &vec![("type".to_string(), "rs:rowbase".to_string())]
    );
    assert_eq!(cache.rows.len(), 2);
    // The second row's omitted Step_ID stays omitted — the ADO null.
    assert!(!cache.rows[1].attrs.iter().any(|(k, _)| k == "Step_ID"));
    // No declaration: the witness opens with the <xml> root, and so
    // does the re-serialization.
    let written = crate::write::ado_cache_xml(&cache);
    assert!(written.starts_with("<xml "), "no declaration: {written}");
}

/// Unknown children of the cache's containers — the schema block, the
/// element type, the data block, and the root between its two known
/// children — replay verbatim, each inside the container it was read
/// from.
#[test]
fn ado_cache_keeps_unknown_children_verbatim() {
    let xml = "\
<xml xmlns:s='uuid:s' xmlns:rs='urn:rs' xmlns:z='#RowsetSchema'>\
<s:Schema id='RowsetSchema'>\
<VendorNote where='schema'/>\
<s:ElementType name='row'>\
<s:AttributeType name='c0' rs:number='1'>\
<s:datatype dt:type='int'/>\
</s:AttributeType>\
<VendorNote where='element-type'/>\
<s:extends type='rs:rowbase'/>\
</s:ElementType>\
</s:Schema>\
<VendorNote where='between'/>\
<rs:data>\
<z:row c0='1'/>\
<VendorNote where='data'/>\
</rs:data>\
</xml>";
    let cache = round_trip_ado_cache(xml);
    assert_eq!(
        cache.schema_raw[0].1.name, "VendorNote",
        "the schema's own unknown child stays in the schema"
    );
    assert_eq!(
        cache.element_type_raw[0].0, 1,
        "read past the attribute type"
    );
    assert_eq!(cache.raw[0].0, 1, "read between the known root children");
    assert_eq!(cache.data_raw[0].0, 1, "read past the first row");
    let written = crate::write::ado_cache_xml(&cache);
    for place in [
        "where=\"schema\"",
        "where=\"element-type\"",
        "where=\"between\"",
        "where=\"data\"",
    ] {
        assert!(written.contains(place), "missing {place} in {written}");
    }
}

/// Cell values carrying tab/newline/carriage-return ride as numeric
/// character references both ways: dc-data authors them so the value
/// survives attribute-value normalization, and the model's
/// re-serialization must not flatten them back to literal whitespace
/// a conformant reader would normalize away.
#[test]
fn data_values_keep_control_whitespace_as_references() {
    let xml = format!(
        "<DataRecordSets NextID='2' {DATA_XMLNS}>\
         <DataRecordSet ID='1' NextRowID='2'>\
         <DataColumns>\
         <DataColumn ColumnNameID='Note' Name='_VisDM_Note' Label='Note'/>\
         </DataColumns>\
         <PrimaryKey ColumnNameID='Note'>\
         <RowKeyValue RowID='1' Value='tab&#9;newline&#10;cr&#13;end'/>\
         </PrimaryKey>\
         </DataRecordSet></DataRecordSets>"
    );
    let data = round_trip_data_container(&xml);
    let value = &data.recordsets[0].primary_key.as_ref().unwrap().row_values[0];
    assert_eq!(value.value, "tab\tnewline\ncr\rend");
    let written = crate::write::data_recordsets_xml(&data);
    assert!(
        written.contains("Value=\"tab&#9;newline&#10;cr&#13;end\""),
        "the writer must re-emit the references: {written}"
    );
}

/// A part that is not whole does not parse — the opener's unmodeled
/// fallback — whichever way it is broken: content before the root,
/// content after it, or character data where a container's children
/// belong.
#[test]
fn data_parts_refuse_non_whole_documents() {
    let broken = [
        // Character data among the root's children.
        format!(
            "<DataRecordSets NextID='2' {DATA_XMLNS}>text\
             <DataRecordSet ID='1' NextRowID='2'/></DataRecordSets>"
        ),
        // Content after the root.
        format!("<DataRecordSets NextID='2' {DATA_XMLNS}></DataRecordSets>trailing"),
        // Another root.
        format!("<Other {DATA_XMLNS}/>"),
        // Cut off before the root closes.
        format!("<DataRecordSets NextID='2' {DATA_XMLNS}>"),
    ];
    for xml in &broken {
        assert!(
            crate::parse::parse_data_recordsets_xml(xml).is_err(),
            "{xml} must not parse"
        );
    }
    let broken_caches = [
        "<xml xmlns:s='uuid:s'></xml>tail".to_string(),
        "<not-xml/>".to_string(),
        "<xml xmlns:s='uuid:s'><rs:data>text</rs:data></xml>".to_string(),
    ];
    for xml in &broken_caches {
        assert!(
            crate::parse::parse_ado_cache_xml(xml).is_err(),
            "{xml} must not parse"
        );
    }
}

/// Review round on PR #592 — the `Rel` keeps its WHOLE attribute
/// list: a source that binds the `r` prefix on the element itself
/// (or spells the id with another prefix, or carries extra
/// attributes) re-serializes exactly as read, instead of a
/// synthesized bare `r:id` that would strand the prefix. A `Rel`
/// with nothing readable stays a verbatim unknown child — consuming
/// it would drop it from the save.
#[test]
fn data_rel_keeps_its_whole_attribute_list() {
    let xml = format!(
        "<DataRecordSets NextID='2' {DATA_XMLNS}>\
         <DataRecordSet ID='1' NextRowID='2'>\
         <Rel xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships' \
         r:id='rId7' Vendor='kept'/>\
         <DataColumns>\
         <DataColumn ColumnNameID='id' Name='_VisDM_id' Label='id'/>\
         </DataColumns>\
         </DataRecordSet></DataRecordSets>"
    );
    let data = round_trip_data_container(&xml);
    let rel = data.recordsets[0].rel.as_ref().expect("the Rel is modeled");
    assert_eq!(rel.r_id.as_deref(), Some("rId7"));
    assert!(rel.attrs.contains(&(
        "xmlns:r".to_string(),
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships".to_string()
    )));
    assert!(rel
        .attrs
        .contains(&("Vendor".to_string(), "kept".to_string())));
    let written = crate::write::data_recordsets_xml(&data);
    assert!(
        written.contains("<Rel xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:id=\"rId7\" Vendor=\"kept\"/>"),
        "the Rel replays its whole attribute list: {written}"
    );

    // Another prefix spelling resolves the same way (rid_of reads any
    // `*:id`), and still replays verbatim.
    let xml = "<DataRecordSets NextID='2' xmlns:rel='http://schemas.openxmlformats.org/officeDocument/2006/relationships' xmlns='http://schemas.microsoft.com/office/visio/2012/main'>\
         <DataRecordSet ID='1' NextRowID='2'>\
         <Rel rel:id='rId2'/>\
         </DataRecordSet></DataRecordSets>"
        .to_string();
    let data = round_trip_data_container(&xml);
    assert_eq!(
        data.recordsets[0].rel.as_ref().unwrap().r_id.as_deref(),
        Some("rId2")
    );

    // A Rel with nothing readable is NOT consumed: it stays a verbatim
    // unknown child instead of vanishing from the save.
    let xml = format!(
        "<DataRecordSets NextID='2' {DATA_XMLNS}>\
         <DataRecordSet ID='1' NextRowID='2'>\
         <Rel/>\
         </DataRecordSet></DataRecordSets>"
    );
    let data = round_trip_data_container(&xml);
    assert!(data.recordsets[0].rel.is_none(), "nothing to model");
    assert_eq!(data.recordsets[0].raw[0].1.name, "Rel");
}

/// Review round on PR #592 — a cache whose blocks do not spell the
/// witnessed `s:`/`rs:` prefixes, or that lacks one of them, does not
/// parse: the writer always re-serializes THE witnessed blocks, and
/// modeling such a cache would add containers the source never had
/// (under prefixes it may not even declare). The part stays an
/// unmodeled byte-identical copy instead.
#[test]
fn ado_caches_without_the_witnessed_blocks_do_not_parse() {
    let rejected = [
        // Another prefix for the schema namespace: nothing matches
        // `s:Schema`, so the shape gate refuses.
        "<xml xmlns:s='uuid:s' xmlns:x='uuid:s' xmlns:rs='urn:rs'>\
         <x:Schema id='RowsetSchema'><x:ElementType name='row'/></x:Schema>\
         <rs:data/></xml>",
        // No rs:data block at all.
        "<xml xmlns:s='uuid:s'>\
         <s:Schema id='RowsetSchema'><s:ElementType name='row'/></s:Schema>\
         </xml>",
        // A schema without its element type — the writer would
        // fabricate the ElementType.
        "<xml xmlns:s='uuid:s' xmlns:rs='urn:rs'>\
         <s:Schema id='RowsetSchema'/>\
         <rs:data/></xml>",
        // A self-closing root: no blocks of any kind.
        "<xml xmlns:s='uuid:s'/>",
    ];
    for xml in rejected {
        assert!(
            crate::parse::parse_ado_cache_xml(xml).is_err(),
            "{xml} must not parse — it stays an unmodeled copy"
        );
    }
}

/// Review round on PR #592 — unknown children keep their positions
/// around the cache's `s:extends` and each attribute type's
/// `s:datatype`: the counts include the extends entry, and the
/// attribute-type raws carry a before/after position, so nothing
/// moves to the other side of a known child on save.
#[test]
fn ado_cache_unknown_children_keep_positions_around_known_ones() {
    let xml = "\
<xml xmlns:s='uuid:s' xmlns:rs='urn:rs' xmlns:z='#RowsetSchema'>\
<s:Schema id='RowsetSchema'>\
<s:ElementType name='row'>\
<s:AttributeType name='c0' rs:number='1'>\
<VendorNote where='before-datatype'/>\
<s:datatype dt:type='int'/>\
<VendorNote where='after-datatype'/>\
</s:AttributeType>\
<s:extends type='rs:rowbase'/>\
<VendorNote where='after-extends'/>\
</s:ElementType>\
</s:Schema>\
<rs:data>\
<z:row c0='1'/>\
</rs:data>\
</xml>";
    let cache = round_trip_ado_cache(xml);
    let attribute_type = &cache.attribute_types[0];
    assert_eq!(attribute_type.raw[0].0, 0, "read before the datatype");
    assert_eq!(attribute_type.raw[1].0, 1, "read after the datatype");
    assert_eq!(
        cache.element_type_raw[0].0, 2,
        "read past the attribute type AND the extends entry"
    );
    // And the written order is the read order (the canonical gate
    // above proves it; the substrings pin which side each note is on).
    let written = crate::write::ado_cache_xml(&cache);
    let before = written
        .find("where=\"before-datatype\"")
        .expect("the before note is written");
    let datatype = written.find("<s:datatype").expect("the datatype");
    let after = written
        .find("where=\"after-datatype\"")
        .expect("the after note is written");
    let extends = written.find("<s:extends").expect("the extends entry");
    let after_extends = written
        .find("where=\"after-extends\"")
        .expect("the post-extends note");
    assert!(before < datatype && datatype < after, "{written}");
    assert!(extends < after_extends, "{written}");
}

/// Review round on PR #592 — an attribute value that does not decode
/// (an invalid character reference, an entity XML does not define) is
/// refused at the data parsers' gates: `attrs_of` would silently
/// store `""` for it, and a modeled save would write the empty value
/// in place of the source bytes. Valid references still pass (the
/// control-whitespace test covers `&#9;` and friends).
#[test]
fn data_parts_refuse_undecodable_attribute_values() {
    // An invalid character reference in the container.
    let container = format!(
        "<DataRecordSets NextID='2' {DATA_XMLNS}>\
         <DataRecordSet ID='1' Name='&#xZZ;' NextRowID='2'/></DataRecordSets>"
    );
    assert!(
        crate::parse::parse_data_recordsets_xml(&container).is_err(),
        "the container must refuse the invalid character reference"
    );
    // An entity XML does not define, in the cache's schema block.
    let cache = "<xml xmlns:s='uuid:s' xmlns:rs='urn:rs'>\
         <s:Schema id='RowsetSchema'>\
         <s:ElementType name='row'>\
         <s:AttributeType name='c0' rs:name='&nbsp;' rs:number='1'/>\
         </s:ElementType>\
         </s:Schema>\
         <rs:data/></xml>";
    assert!(
        crate::parse::parse_ado_cache_xml(cache).is_err(),
        "the cache must refuse the unknown entity"
    );
}

/// Review round on PR #592 — cache discovery attempts each distinct
/// cache part at most once: several recordsets pointing at one
/// unparseable cache leave it unmodeled (and every `cache_part`
/// unset) without re-scanning the part per reference.
#[test]
fn cache_discovery_attempts_each_part_once() {
    // A container with three recordsets all pointing rId1, whose
    // target is a cache that cannot parse (another prefix family).
    let container = format!(
        "<DataRecordSets NextID='4' {DATA_XMLNS}>\
         <DataRecordSet ID='1' NextRowID='2'><Rel r:id='rId1'/></DataRecordSet>\
         <DataRecordSet ID='2' NextRowID='2'><Rel r:id='rId1'/></DataRecordSet>\
         <DataRecordSet ID='3' NextRowID='2'><Rel r:id='rId1'/></DataRecordSet>\
         </DataRecordSets>"
    );
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" \
         Type=\"http://schemas.microsoft.com/visio/2010/relationships/recordset\" \
         Target=\"recordset1.xml\"/></Relationships>";
    let broken_cache = "<xml xmlns:x='uuid:s'><x:Schema/></xml>";
    let manifest = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/></Types>";

    // The package: the manifest the opener requires plus the three
    // parts discovery looks at.
    let mut bytes = std::io::Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut bytes);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in [
            ("[Content_Types].xml", manifest),
            ("visio/data/recordsets.xml", container.as_str()),
            ("visio/data/_rels/recordsets.xml.rels", rels),
            ("visio/data/recordset1.xml", broken_cache),
        ] {
            w.start_file(name, opts).unwrap();
            std::io::Write::write_all(&mut w, data.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }
    bytes.set_position(0);
    let pkg = crate::opc::Package::from_reader(bytes).expect("the package opens");

    let mut data = crate::parse::parse_data_recordsets_xml(&container).unwrap();
    crate::parse::resolve_data_caches(&pkg, "visio/data/recordsets.xml", &mut data);
    assert!(
        data.caches.is_empty(),
        "the broken cache stays unmodeled for every reference"
    );
    assert!(
        data.recordsets.iter().all(|rs| rs.cache_part.is_none()),
        "no recordset claims the broken cache"
    );
}

/// Local CodeRabbit round on PR #592 — an element with NO attributes
/// cannot model by type: the serializer's synth-from-typed path
/// exists for elements built in code and would fabricate `ID="0"`,
/// `ColumnNameID=""`, `RowID="0" Value=""`, `RowID/PageID/ShapeID="0"`
/// the source never carried. Such elements stay verbatim unknown
/// children, byte-preserved through the round-trip.
#[test]
fn attributeless_elements_stay_verbatim_not_synthesized() {
    let xml = format!(
        "<DataRecordSets NextID='2' {DATA_XMLNS}>\
         <DataRecordSet ID='1' NextRowID='2'>\
         <DataColumns>\
         <DataColumn/>\
         </DataColumns>\
         <PrimaryKey ColumnNameID='id'>\
         <RowKeyValue/>\
         </PrimaryKey>\
         <RowMap/>\
         </DataRecordSet>\
         <DataRecordSet/>\
         </DataRecordSets>"
    );
    let data = round_trip_data_container(&xml);
    // The attributed recordset models; the attributeless one stays a
    // verbatim root child (nothing fabricated into a typed slot).
    assert_eq!(data.recordsets.len(), 1);
    assert_eq!(data.raw[0].1.name, "DataRecordSet");
    let recordset = &data.recordsets[0];
    let columns = recordset.columns.as_ref().expect("DataColumns");
    assert_eq!(
        columns.columns.len(),
        0,
        "the attributeless DataColumn stays raw"
    );
    assert_eq!(columns.raw[0].1.name, "DataColumn");
    let key = recordset.primary_key.as_ref().expect("PrimaryKey");
    assert_eq!(
        key.row_values.len(),
        0,
        "the attributeless RowKeyValue stays raw"
    );
    assert_eq!(key.raw[0].1.name, "RowKeyValue");
    assert_eq!(
        recordset.row_maps.len(),
        0,
        "the attributeless RowMap stays raw"
    );
    assert_eq!(recordset.raw[0].1.name, "RowMap");
    // And every one of them survives the save (the canonical gate
    // above proves it; the substrings pin it readably).
    let written = crate::write::data_recordsets_xml(&data);
    assert_eq!(written.matches("<DataRecordSet/>").count(), 1, "{written}");
    assert_eq!(written.matches("<DataColumn/>").count(), 1, "{written}");
    assert_eq!(written.matches("<RowKeyValue/>").count(), 1, "{written}");
    assert_eq!(written.matches("<RowMap/>").count(), 1, "{written}");
}

/// Local CodeRabbit round on PR #592 — the blank/ignorable tests walk
/// XML 1.0's four whitespace characters, not Rust's Unicode `trim`:
/// U+00A0 between a container's children is character data the model
/// has no place for, so the part refuses to model (byte-identical
/// passthrough) instead of silently dropping it; inside an
/// attribute-only element it keeps the element verbatim. Ordinary
/// indentation (spaces, tabs, newlines) still parses — every other
/// fixture in this file is indented with it.
#[test]
fn unicode_whitespace_is_character_data_not_formatting() {
    // Between children: character data among a container's elements —
    // the part does not parse, and stays an unmodeled copy.
    let nbsp_between = format!(
        "<DataRecordSets NextID='2' {DATA_XMLNS}>\u{a0}\
         <DataRecordSet ID='1' NextRowID='2'/></DataRecordSets>"
    );
    assert!(
        crate::parse::parse_data_recordsets_xml(&nbsp_between).is_err(),
        "U+00A0 between elements is character data, not formatting"
    );
    // Inside an attribute-only element: not blank, so the element
    // stays verbatim instead of modeling minus its text.
    let nbsp_inside = format!(
        "<DataRecordSets NextID='2' {DATA_XMLNS}>\
         <DataRecordSet ID='1' NextRowID='2'>\
         <RowMap RowID='1' PageID='0' ShapeID='2'>\u{a0}</RowMap>\
         </DataRecordSet></DataRecordSets>"
    );
    let data = round_trip_data_container(&nbsp_inside);
    assert_eq!(data.recordsets[0].row_maps.len(), 0, "not modeled by type");
    assert_eq!(data.recordsets[0].raw[0].1.name, "RowMap");
    let written = crate::write::data_recordsets_xml(&data);
    assert!(
        written.contains(">\u{a0}</RowMap>"),
        "the NBSP text survives verbatim: {written}"
    );
}
