//! The page-theme render resolution (#392): the synthetic fixture
//! rebuilds the witnessed chain — an inline package carrying the
//! Office `<a:clrScheme>`, a page sheet with `ThemeIndex`/
//! `ColorSchemeIndex`, the No Style → Normal → Theme stylesheet chain
//! with `V='Themed' F='THEMEVAL()'` cells, and shapes carrying no
//! fill/line cells of their own — and pins both directions: the
//! themed render carries the scheme colors (`#5B9BD5` fill, lt1
//! `#FEFFFF` labels — the Visio 2021 oracle), the theme-less control
//! stays white/black, and the two-arg `THEMEVAL("Prop", fallback)`
//! resolves each way. Values are the corpus witnesses
//! (`themed-rects-aspose.vsdx` and friends), never Microsoft content:
//! the fixture is built inline through the model, like every synthetic
//! one.

use super::*;
use std::io::Write as _;
use vsdx::model::{IndexChild, StyleSheet};

/// The Office `<a:clrScheme>` every #392 themed sample ships — twelve
/// srgbClr slots plus the `vt:bkgnd` extension, values as witnessed
/// (`lt1` off-by-one white included).
const OFFICE_CLR_SCHEME: &str = r#"<a:theme><a:themeElements><a:clrScheme name="Office">
<a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FEFFFF"/></a:lt1>
<a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2>
<a:accent1><a:srgbClr val="5B9BD5"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2>
<a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4>
<a:accent5><a:srgbClr val="4672C4"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6>
<a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink>
<a:extLst><a:ext uri="{E5AB0F22-1F6E-4C1F-AFAB-0C16D3C8B3D8}">
<vt:bkgnd><a:srgbClr val="FFFFFF"/></vt:bkgnd></a:ext></a:extLst>
</a:clrScheme></a:themeElements></a:theme>"#;

/// An inline package whose only part is `visio/theme/theme1.xml` —
/// enough for [`Document::theme_scheme_colors`] to read the scheme.
fn doc_with_theme_xml(theme_xml: &str) -> Document {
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
        package: Some(vsdx::Package::from_reader(buf).unwrap()),
        ..Document::default()
    }
}

/// A page sheet carrying the theme selector cells (`33` = the Office
/// scheme the samples ship); `None` builds a bare theme-less page.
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

/// The witnessed chain: No Style (white fill / black line) ← Normal ←
/// Theme (`V='Themed' F='THEMEVAL()'` on the fill, line, and first
/// Character row), plus the plain 1×1 shape on `page` with no fill or
/// line cells of its own. Returns (doc, page_id, shape_id).
fn witnessed_doc(theme_index: Option<&str>) -> (Document, i64, i64) {
    let mut doc = doc_with_theme_xml(OFFICE_CLR_SCHEME);
    let themed = |f: &str| Cell {
        v: Some("Themed".into()),
        f: Some(f.into()),
        ..Cell::default()
    };
    let mut no_style = StyleSheet::default();
    no_style.sheet.set_cell("FillForegnd", Cell::value("1"));
    no_style.sheet.set_cell("LineColor", Cell::value("0"));
    no_style.sheet.set_cell("FillPattern", Cell::value("1"));
    let mut normal = StyleSheet {
        id: 3,
        ..Default::default()
    };
    for a in ["LineStyle", "FillStyle", "TextStyle"] {
        normal.attrs.push((a.to_string(), "6".to_string()));
    }
    let mut theme = StyleSheet {
        id: 6,
        ..Default::default()
    };
    theme.sheet.set_cell("FillForegnd", themed("THEMEVAL()"));
    theme.sheet.set_cell("LineColor", themed("THEMEVAL()"));
    let mut char_row = Row::default();
    char_row.cells.push(("Color".into(), themed("THEMEVAL()")));
    theme.sheet.children.push(SheetChild::Section(Section {
        name: "Character".into(),
        rows: vec![char_row],
        ..Section::default()
    }));
    doc.stylesheets.extend([no_style, normal, theme]);
    let mut shape = Shape {
        id: 1,
        fill_style: Some(3),
        line_style: Some(3),
        text_style: Some(3),
        ..Shape::default()
    };
    shape.sheet.set_cell("Width", Cell::value("2"));
    shape.sheet.set_cell("Height", Cell::value("1"));
    shape.sheet.set_cell("PinX", Cell::value("3"));
    shape.sheet.set_cell("PinY", Cell::value("3"));
    shape.sheet.set_cell("LocPinX", Cell::value("1"));
    shape.sheet.set_cell("LocPinY", Cell::value("0.5"));
    // The rectangle outline: a plain MoveTo/LineTo loop in local units.
    let pt = |t: &str, x: &str, y: &str| vsdx::Row {
        t: Some(t.into()),
        cells: vec![("X".into(), Cell::value(x)), ("Y".into(), Cell::value(y))],
        ..Row::default()
    };
    shape.sheet.children.push(SheetChild::Section(Section {
        name: "Geometry".into(),
        cells: vec![("NoFill".into(), Cell::value("0"))],
        rows: vec![
            pt("MoveTo", "0", "0"),
            pt("LineTo", "Width", "0"),
            pt("LineTo", "Width", "Height"),
            pt("LineTo", "0", "Height"),
            pt("LineTo", "0", "0"),
        ],
        ..Section::default()
    }));
    doc.pages.push(themed_page(theme_index));
    let page_id = doc.pages[0].id;
    doc.pages[0].shapes.push(shape);
    (doc, page_id, 1)
}

#[test]
fn themed_page_renders_the_scheme_fill_and_the_control_stays_white() {
    let (doc, _page_id, shape_id) = witnessed_doc(Some("33"));
    let svg = render_page(&doc, &doc.pages[0]).unwrap();
    assert!(
        svg.contains(r##"fill="#5B9BD5""##),
        "the witnessed fill draws accent1: {}",
        svg
    );
    assert!(
        svg.contains(r##"stroke="#5B9BD5""##),
        "the witnessed line draws accent1 (theme blue)"
    );
    // The corpus witness behind the issue: the same drawing with the
    // page theme gone keeps No Style — white fill, black line.
    let (bare, _pid, _sid) = witnessed_doc(None);
    let plain = render_page(&bare, &bare.pages[0]).unwrap();
    assert!(
        plain.contains(r##"fill="#FFFFFF""##),
        "the theme-less control keeps the No Style white fill"
    );
    assert!(
        plain.contains(r##"stroke="#000000""##),
        "the theme-less control keeps the No Style black line"
    );
    assert!(
        !plain.contains("#5B9BD5"),
        "theme-less paint never shows a theme color"
    );
    let _ = shape_id;
}

#[test]
fn themed_text_draws_lt1_and_the_control_stays_black() {
    // The RENDERED label is the oracle (the flowchart witness: four
    // `<text fill="#feffff">` elements): the render walk, not just the
    // resolver, must carry lt1. The resolver assertions stay as the
    // unit-level pins.
    let (mut doc, _page_id, _shape_id) = witnessed_doc(Some("33"));
    doc.pages[0].shapes[0].sheet.text = Some("themed".into());
    let chain = [&doc.pages[0].shapes[0]];
    let tb = resolve_text_block_for_page(&doc, Some(&doc.pages[0]), chain[0], &chain, 2.0, 1.0);
    assert_eq!(tb.color, "#FEFFFF", "the label draws lt1 as stored");
    let svg = render_page(&doc, &doc.pages[0]).unwrap();
    assert!(
        svg.contains(r##"fill="#FEFFFF""##),
        "the rendered label draws lt1: {svg}"
    );
    // Theme-less control: No Style black — resolver and render.
    let (mut bare, _pid, _sid) = witnessed_doc(None);
    bare.pages[0].shapes[0].sheet.text = Some("themed".into());
    let bare_chain = [&bare.pages[0].shapes[0]];
    let plain_tb = resolve_text_block_for_page(&bare, None, bare_chain[0], &bare_chain, 2.0, 1.0);
    assert_eq!(plain_tb.color, "#000000");
    let plain = render_page(&bare, &bare.pages[0]).unwrap();
    assert!(
        plain.contains(r##"fill="#000000""##),
        "the theme-less label stays black"
    );
}

#[test]
fn inherited_instance_color_marker_defers_to_the_master() {
    // An instance Character row carrying `Color V='Themed' F='Inh'` is
    // a marker for the NEXT source, never a value: the block Color
    // lookup skips it (like the run lookup's inherited rejection) and
    // consults the master — whose explicit black wins even on a
    // resolving page. Mapping the marker straight to lt1 would paint
    // white text on the master's say-so black.
    let mut master_root = Shape {
        id: 60,
        ..Shape::default()
    };
    let row = |v: &str, f: Option<&str>| vsdx::Row {
        cells: vec![(
            "Color".into(),
            Cell {
                v: Some(v.into()),
                f: f.map(str::to_string),
                ..Cell::default()
            },
        )],
        ..Row::default()
    };
    master_root
        .sheet
        .children
        .push(SheetChild::Section(Section {
            name: "Character".into(),
            rows: vec![row("#1A1A1A", None)],
            ..Section::default()
        }));
    let (doc, _page_id, _shape_id) = witnessed_doc(Some("33"));
    let mut themed = doc.clone();
    themed.masters.push(vsdx::Master {
        id: 10,
        shapes: vec![master_root],
        ..vsdx::Master::default()
    });
    let mut inst = Shape {
        id: 61,
        master: Some(10),
        ..Shape::default()
    };
    inst.sheet.children.push(SheetChild::Section(Section {
        name: "Character".into(),
        rows: vec![row("Themed", Some("Inh"))],
        ..Section::default()
    }));
    themed.pages[0].shapes.push(inst);
    let chain = [&themed.pages[0].shapes[1]];
    assert_eq!(
        resolve_text_block_for_page(&themed, Some(&themed.pages[0]), chain[0], &chain, 2.0, 1.0)
            .color,
        "#1A1A1A",
        "the master's explicit color wins over the inherited marker"
    );
    // The marker still reaches a THEMED master: drop the master row's
    // explicit color and the skip lands on the master's THEMEVAL cell,
    // which the page maps to lt1.
    // The marker still reaches a THEMED master: a second instance on a
    // master whose Character row carries THEMEVAL resolves lt1 — the
    // skip lands on the themed cell, not past it.
    let mut themed2 = doc.clone();
    themed2.masters.push(vsdx::Master {
        id: 11,
        shapes: vec![{
            let mut root = Shape {
                id: 62,
                ..Shape::default()
            };
            root.sheet.children.push(SheetChild::Section(Section {
                name: "Character".into(),
                rows: vec![row("Themed", Some("THEMEVAL()"))],
                ..Section::default()
            }));
            root
        }],
        ..vsdx::Master::default()
    });
    let mut inst2 = Shape {
        id: 63,
        master: Some(11),
        ..Shape::default()
    };
    inst2.sheet.children.push(SheetChild::Section(Section {
        name: "Character".into(),
        rows: vec![row("Themed", Some("Inh"))],
        ..Section::default()
    }));
    themed2.pages[0].shapes.push(inst2);
    let chain2 = [&themed2.pages[0].shapes[1]];
    assert_eq!(
        resolve_text_block_for_page(
            &themed2,
            Some(&themed2.pages[0]),
            chain2[0],
            &chain2,
            2.0,
            1.0
        )
        .color,
        "#FEFFFF",
        "an inherited marker still reaches a themed master cell"
    );
}

#[test]
fn two_arg_themeval_resolves_both_ways() {
    let (doc, _page_id, _shape_id) = witnessed_doc(Some("33"));
    // The shipped-masters form: `V` caches the theme-less fallback,
    // the formula names the property (`LineColor`/`TextColor` carry
    // plain defaults, `ShadowColor` has no slot in the table and
    // keeps the fallback).
    let master = vsdx::Master {
        id: 7,
        shapes: vec![{
            let mut root = Shape {
                id: 70,
                ..Shape::default()
            };
            root.sheet.set_cell(
                "LineColor",
                Cell {
                    v: Some("#373773".into()),
                    f: Some(r#"THEMEVAL("LineColor",RGB(55,55,115))"#.into()),
                    ..Cell::default()
                },
            );
            root
        }],
        ..vsdx::Master::default()
    };
    let mut themed = doc.clone();
    themed.masters.push(master);
    let inst = Shape {
        id: 90,
        master: Some(7),
        ..Shape::default()
    };
    themed.pages[0].shapes.push(inst.clone());
    let page = &themed.pages[0];
    assert_eq!(
        themed_color_string(&themed, Some(page), &inst, &[], "LineColor"),
        "#5B9BD5",
        "the themed page answers the named property"
    );
    // Theme-less: the cached V stands (the second argument's value, as
    // Visio wrote it).
    let themeless0 = witnessed_doc(None).0;
    let mut themeless = themeless0;
    themeless.masters = themed.masters.clone();
    themeless.pages[0].shapes.push(inst);
    assert_eq!(
        themed_color_string(
            &themeless,
            None,
            &themeless.pages[0].shapes[1],
            &[],
            "LineColor"
        ),
        "#373773",
        "the theme-less page keeps the cached fallback"
    );
    // An unresolvable property with a fallback expression resolves to
    // the fallback even themed — the master's ShadowColor form.
    let m2 = vsdx::Master {
        id: 8,
        shapes: vec![{
            let mut root = Shape {
                id: 71,
                ..Shape::default()
            };
            root.sheet.set_cell(
                "LineColor",
                Cell {
                    v: Some("#dddddd".into()),
                    f: Some(r#"THEMEVAL("ShadowColor",RGB(221,221,221))"#.into()),
                    ..Cell::default()
                },
            );
            root
        }],
        ..vsdx::Master::default()
    };
    themed.masters.push(m2);
    let inst2 = Shape {
        id: 91,
        master: Some(8),
        ..Shape::default()
    };
    themed.pages[0].shapes.push(inst2);
    assert_eq!(
        themed_color_string(
            &themed,
            Some(&themed.pages[0]),
            &themed.pages[0].shapes[2],
            &[],
            "LineColor"
        ),
        "#DDDDDD",
        "a property with no slot falls to its fallback argument"
    );
}

#[test]
fn theme_conditional_gradient_stop_resolves_the_tint() {
    let (doc, _page_id, _shape_id) = witnessed_doc(Some("33"));
    // The netloc-m Cloud stop form: cached theme-less V, the formula
    // guarded between ISTHEMED() branches, TINT over THEMEVAL inside.
    let mut s = Shape {
        id: 2,
        ..Shape::default()
    };
    s.sheet.set_cell("FillGradientEnabled", Cell::value("1"));
    let stop = |ix: i64, v: &str, f: &str| vsdx::Row {
        ix,
        cells: vec![(
            "GradientStopColor".into(),
            Cell {
                v: Some(v.into()),
                f: Some(f.into()),
                ..Cell::default()
            },
        )],
        ..Row::default()
    };
    s.sheet.children.push(SheetChild::Section(Section {
        name: "FillGradient".into(),
        rows: vec![
            stop(
                0,
                "#ffffff",
                r#"GUARD(IF(ISTHEMED(),SETATREFEXPR(TINT(THEMEVAL("FillColor"),20)),SETATREFEXPR(RGB(255,255,255))))"#,
            ),
            stop(
                1,
                "#dfdfdf",
                r#"GUARD(IF(ISTHEMED(),SETATREFEXPR(SHADE(THEMEVAL("FillColor2"),20)),SETATREFEXPR(RGB(223,223,223))))"#,
            ),
        ],
        ..Section::default()
    }));
    let mut themed = doc.clone();
    themed.pages[0].shapes.push(s.clone());
    let stops = gradient_stops(
        &themed,
        Some(&themed.pages[0]),
        &themed.pages[0].shapes[1],
        &[],
        "Fill",
    );
    assert_eq!(stops.len(), 2, "both stops survive the themed page");
    // TINT(accent1, 20) through the formula engine — the same
    // #122-parity arithmetic Visio applies.
    let e = vsdx::formula::Env::new();
    let tinted = vsdx::formula::eval("TINT(RGB(91,155,213),20)", &e)
        .unwrap()
        .as_f64()
        .unwrap() as u32;
    let expected = format!(
        "#{:02X}{:02X}{:02X}",
        tinted >> 16,
        (tinted >> 8) & 0xFF,
        tinted & 0xFF
    );
    assert_eq!(stops[0].0, expected, "stop 0 tints accent1");
    // Theme-less: the cached V stands for every stop.
    let themeless0 = witnessed_doc(None).0;
    let mut themeless = themeless0;
    themeless.pages[0].shapes.push(s);
    let plain = gradient_stops(&themeless, None, &themeless.pages[0].shapes[1], &[], "Fill");
    assert_eq!(
        plain.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(),
        vec!["#ffffff", "#dfdfdf"],
        "the theme-less page keeps the cached stop colors"
    );
}

#[test]
fn unresolvable_themed_stop_drops_instead_of_painting_black() {
    let (doc, _page_id, _shape_id) = witnessed_doc(Some("33"));
    // A stop whose THEMEVAL names a property with no slot and carries
    // no fallback: the theme cannot answer it, so the stop drops —
    // never a black stand-in (the #392 collapse the fix removes).
    let mut s = Shape {
        id: 3,
        ..Shape::default()
    };
    s.sheet.set_cell("FillGradientEnabled", Cell::value("1"));
    s.sheet.children.push(SheetChild::Section(Section {
        name: "FillGradient".into(),
        rows: vec![vsdx::Row {
            ix: 0,
            cells: vec![(
                "GradientStopColor".into(),
                Cell {
                    v: Some("Themed".into()),
                    f: Some(r#"THEMEVAL("UnmodeledProp")"#.into()),
                    ..Cell::default()
                },
            )],
            ..Row::default()
        }],
        ..Section::default()
    }));
    let mut themed = doc.clone();
    themed.pages[0].shapes.push(s);
    let stops = gradient_stops(
        &themed,
        Some(&themed.pages[0]),
        &themed.pages[0].shapes[1],
        &[],
        "Fill",
    );
    assert!(
        stops.is_empty(),
        "the unresolvable themed stop drops: {stops:?}"
    );
}

#[test]
fn unresolvable_themed_stop_falls_to_the_lower_layer() {
    let (doc, _page_id, _shape_id) = witnessed_doc(Some("33"));
    // The row merge walks instance → master → style: an instance stop
    // whose theme resolution FAILS must fall through to the master's
    // explicit color — the stop survives with the lower layer's paint,
    // the way a theme-less page kept it.
    let mut master_root = Shape {
        id: 50,
        ..Shape::default()
    };
    master_root
        .sheet
        .set_cell("FillGradientEnabled", Cell::value("1"));
    let row = |ix: i64, v: &str| vsdx::Row {
        ix,
        cells: vec![(
            "GradientStopColor".into(),
            Cell {
                v: Some(v.into()),
                f: Some(format!("GUARD({ix})")),
                ..Cell::default()
            },
        )],
        ..Row::default()
    };
    master_root
        .sheet
        .children
        .push(SheetChild::Section(Section {
            name: "FillGradient".into(),
            rows: vec![row(0, "#4E8EC2"), row(1, "#C6D1E3")],
            ..Section::default()
        }));
    let mut themed = doc.clone();
    themed.masters.push(vsdx::Master {
        id: 9,
        shapes: vec![master_root],
        ..vsdx::Master::default()
    });
    let mut inst = Shape {
        id: 51,
        master: Some(9),
        ..Shape::default()
    };
    inst.sheet.set_cell("FillGradientEnabled", Cell::value("1"));
    inst.sheet.children.push(SheetChild::Section(Section {
        name: "FillGradient".into(),
        rows: vec![vsdx::Row {
            ix: 0,
            cells: vec![(
                "GradientStopColor".into(),
                Cell {
                    v: Some("Themed".into()),
                    f: Some(r#"THEMEVAL("UnmodeledProp")"#.into()),
                    ..Cell::default()
                },
            )],
            ..Row::default()
        }],
        ..Section::default()
    }));
    themed.pages[0].shapes.push(inst);
    let stops = gradient_stops(
        &themed,
        Some(&themed.pages[0]),
        &themed.pages[0].shapes[1],
        &[],
        "Fill",
    );
    assert_eq!(stops.len(), 2, "both stops survive");
    assert_eq!(stops[0].0, "#4E8EC2", "stop 0 keeps the master's color");
    assert_eq!(stops[1].0, "#C6D1E3", "stop 1 keeps the master's color");
}

#[test]
fn substitution_keeps_expression_grouping() {
    let (doc, _page_id, _shape_id) = witnessed_doc(Some("33"));
    let themed_cell = |f: &str| Cell {
        v: Some("Themed".into()),
        f: Some(f.into()),
        ..Cell::default()
    };
    let mut s = Shape {
        id: 4,
        ..Shape::default()
    };
    // The reviewer's compound forms: an unparenthesized rewrite would
    // let `*2` bind only `1` (`RGB(…)+2*1+2`), and a bare fallback
    // would bind its terms into the host expression (`1+2*8`).
    s.sheet.set_cell(
        "LineColor",
        themed_cell(r#"THEMEVAL("AccentColor")+2*SETATREFEXPR(1+2)"#),
    );
    let chain = [&s];
    assert_eq!(
        themed_color_string(&doc, Some(&doc.pages[0]), chain[0], &chain, "LineColor"),
        "#5B9BDB",
        "the packed color gains the whole 2*(1+2)=6 on its low byte \
         (#112233+2*3=#112239 form); ungrouped 2*1+2 would add 4"
    );
    let _ = chain;
    s.sheet.set_cell(
        "LineColor",
        themed_cell(r#"THEMEVAL("UnmodeledProp",1+2)*8"#),
    );
    let chain = [&s];
    assert_eq!(
        themed_color_string(&doc, Some(&doc.pages[0]), chain[0], &chain, "LineColor"),
        "#000018",
        "the fallback keeps its grouping: (1+2)*8"
    );
}

#[test]
fn integer_selector_themeval_matches_the_quoted_form() {
    let (doc, _page_id, _shape_id) = witnessed_doc(Some("33"));
    let mut s = Shape {
        id: 5,
        ..Shape::default()
    };
    s.sheet.set_cell(
        "LineColor",
        Cell {
            v: Some("Themed".into()),
            f: Some("THEMEVAL(4)".into()),
            ..Cell::default()
        },
    );
    let chain = [&s];
    assert_eq!(
        themed_color_string(&doc, Some(&doc.pages[0]), chain[0], &chain, "LineColor"),
        "#ED7D31",
        "THEMEVAL(4) selects accent2 like \"4\""
    );
    // Selectors are integer VALUES: leading zeros spell the same slot,
    // and an unquoted EXPRESSION evaluates whole — `2+3` is selector
    // 5, never the truncated `2` (accent2).
    for (f, want) in [
        // Selector values select accent(N−2): 3 → accent1, 5 → accent3.
        ("THEMEVAL(03)", "#5B9BD5"),
        ("THEMEVAL(2+3)", "#A5A5A5"),
        // The expression selector separates from its fallback at the
        // first top-level comma: 2+3 selects (accent3), the fallback
        // is reserved for a theme-less page.
        ("THEMEVAL(2+3,RGB(255,0,0))", "#A5A5A5"),
        // A selector with NO slot — the literal 20 and the expression
        // 2+30 alike — falls to its fallback argument; a regression in
        // the Expr path's comma handling lands here (the fallback used
        // to be swallowed into the selector and the call gave up).
        ("THEMEVAL(20,RGB(255,0,0))", "#FF0000"),
        ("THEMEVAL(2+30,RGB(255,0,0))", "#FF0000"),
        // A selector expression carrying its own THEMEVAL rewrites
        // like any formula before the engine sees it: the nested call
        // resolves to RGB(91,155,213) and `1+0*…` selects 1 (dk1).
        (r#"THEMEVAL(1+0*THEMEVAL("AccentColor"))"#, "#000000"),
    ] {
        s.sheet.set_cell(
            "LineColor",
            Cell {
                v: Some("Themed".into()),
                f: Some(f.into()),
                ..Cell::default()
            },
        );
        let chain = [&s];
        assert_eq!(
            themed_color_string(&doc, Some(&doc.pages[0]), chain[0], &chain, "LineColor"),
            want,
            "{f}"
        );
    }
}

#[test]
fn malformed_variant_color_falls_back_without_panicking() {
    // A multibyte `srgbClr val` inside a varColor row passes the
    // parser's byte-length check ("1é345" is 6 BYTES) and used to
    // masquerade as a `#RRGGBB` slot — the substitution's byte slicing
    // then cut mid-character and PANICKED the render. The slot lookup
    // now demands six ASCII hex digits, so the malformed slot falls to
    // the cell's fallback like any other unresolvable property.
    const BAD_VARIANT: &str = r#"<a:theme><a:themeElements><a:clrScheme name="Office">
<a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FEFFFF"/></a:lt1>
<a:extLst><a:ext uri="{E5AB0F22-1F6E-4C1F-AFAB-0C16D3C8B3D8}">
<vt:variationClrSchemeLst><vt:variationClrScheme><vt:varColor1><a:srgbClr val="1é345"/></vt:varColor1></vt:variationClrScheme></vt:variationClrSchemeLst>
<vt:bkgnd><a:srgbClr val="FFFFFF"/></vt:bkgnd></a:ext></a:extLst>
</a:clrScheme></a:themeElements></a:theme>"#;
    let mut doc = doc_with_theme_xml(BAD_VARIANT);
    doc.stylesheets = witnessed_doc(Some("33")).0.stylesheets;
    doc.pages = witnessed_doc(Some("33")).0.pages;
    doc.pages[0].shapes[0].sheet.set_cell(
        "LineColor",
        Cell {
            v: Some("Themed".into()),
            f: Some(r#"THEMEVAL("VariantColor1",RGB(9,8,7))"#.into()),
            ..Cell::default()
        },
    );
    let chain = [&doc.pages[0].shapes[0]];
    assert_eq!(
        themed_color_string(&doc, Some(&doc.pages[0]), chain[0], &chain, "LineColor"),
        "#090807",
        "the malformed variant slot falls to its fallback"
    );
}

#[test]
fn legacy_theme_fill_regression_shape() {
    // The regression shape for the whole fix: the witnessed rects
    // drawing's master instance (fill cells only on the Theme style,
    // nothing local) on a themed page paints accent1; the same
    // instance theme-less paints No Style. A future regression in the
    // cascade, the resolver, or the render threading fails here.
    for (index, fill, line) in [
        (Some("33"), "#5B9BD5", "#5B9BD5"),
        (None, "#FFFFFF", "#000000"),
    ] {
        let (doc, _pid, _sid) = witnessed_doc(index);
        let svg = render_page(&doc, &doc.pages[0]).unwrap();
        assert!(
            svg.contains(&format!(r##"fill="{fill}""##)),
            "index {index:?}: the fill draws {fill}"
        );
        assert!(
            svg.contains(&format!(r##"stroke="{line}""##)),
            "index {index:?}: the line draws {line}"
        );
    }
}

#[test]
fn themed_palette_index_results_render_as_palette_colors() {
    // #657: a formula that EVALUATES to a small number yields a
    // palette INDEX, not a packed literal — `IF(1,1,…)` selects index
    // 1, white; the old packed formatting painted `#000001`. The
    // evaluator's own decoder (`color_channels`) is the one
    // convention: 0–23 indices, ≥24 packed.
    let (doc, _pid, _sid) = witnessed_doc(Some("33"));
    let mut doc = doc;
    let mut s = Shape {
        id: 40,
        ..Shape::default()
    };
    for (formula, expect) in [
        (r#"IF(1,1,THEMEVAL("AccentColor"))"#, "#FFFFFF"),
        (r#"IF(1,0,THEMEVAL("AccentColor"))"#, "#000000"),
    ] {
        s.sheet.set_cell(
            "FillForegnd",
            Cell {
                v: Some("0".into()),
                f: Some(formula.into()),
                ..Cell::default()
            },
        );
        doc.pages[0].shapes.push(s.clone());
        let last = doc.pages[0].shapes.len() - 1;
        let chain = [&doc.pages[0].shapes[last]];
        assert_eq!(
            themed_color_string(&doc, Some(&doc.pages[0]), chain[0], &chain, "FillForegnd"),
            expect,
            "{formula} renders the palette index, not a packed literal"
        );
        doc.pages[0].shapes.pop();
    }
    // The packed range still packs: a direct THEMEVAL result is
    // accent1's 0x5B9BD5, far above the palette.
    s.sheet.set_cell(
        "FillForegnd",
        Cell {
            v: Some("0".into()),
            f: Some(r#"THEMEVAL("AccentColor")"#.into()),
            ..Cell::default()
        },
    );
    doc.pages[0].shapes.push(s);
    let last = doc.pages[0].shapes.len() - 1;
    let chain = [&doc.pages[0].shapes[last]];
    assert_eq!(
        themed_color_string(&doc, Some(&doc.pages[0]), chain[0], &chain, "FillForegnd"),
        "#5B9BD5",
        "a packed result still renders packed"
    );
}

#[test]
fn a_quoted_isthemed_literal_stays_data() {
    // #657: the keyword scan matched inside string literals — the
    // condition `"ISTHEMED()"="1"` compares STRINGS (the evaluator
    // supports it), so the color is the false branch's red; the old
    // rewrite flipped the condition to `"1"="1"` and drew accent1.
    let (doc, _pid, _sid) = witnessed_doc(Some("33"));
    let mut doc = doc;
    let mut s = Shape {
        id: 41,
        ..Shape::default()
    };
    s.sheet.set_cell(
        "FillForegnd",
        Cell {
            v: Some("#00FF00".into()),
            f: Some(r#"IF("ISTHEMED()"="1",THEMEVAL("AccentColor"),RGB(0,255,0))"#.into()),
            ..Cell::default()
        },
    );
    doc.pages[0].shapes.push(s);
    let last = doc.pages[0].shapes.len() - 1;
    let chain = [&doc.pages[0].shapes[last]];
    assert_eq!(
        themed_color_string(&doc, Some(&doc.pages[0]), chain[0], &chain, "FillForegnd"),
        "#00FF00",
        "the string literal keeps its data — the false branch's green"
    );
}

#[test]
fn themeval_selector_requires_an_integral_one_to_eight() {
    // #657: the documented numeric-selector domain is INTEGERS 1–8.
    // A non-integral result (8.4) is the invalid-selector FALLBACK —
    // the old filter rounded it up to accent6; valid arithmetic
    // (2+3 → selector 5, accent3) still selects.
    let (doc, _pid, _sid) = witnessed_doc(Some("33"));
    let mut doc = doc;
    let mut s = Shape {
        id: 42,
        ..Shape::default()
    };
    for (f, expect, note) in [
        (
            r#"THEMEVAL(8.4,RGB(255,0,0))"#,
            "#FF0000",
            "a non-integral selector falls to its fallback",
        ),
        (
            r#"THEMEVAL(0.5,RGB(255,0,0))"#,
            "#FF0000",
            "a fractional low selector falls too",
        ),
        (
            r#"THEMEVAL(2+3)"#,
            "#A5A5A5",
            "valid arithmetic selects — 2+3 is selector 5, accent3",
        ),
    ] {
        s.sheet.set_cell(
            "FillForegnd",
            Cell {
                v: Some("0".into()),
                f: Some(f.into()),
                ..Cell::default()
            },
        );
        doc.pages[0].shapes.push(s.clone());
        let last = doc.pages[0].shapes.len() - 1;
        let chain = [&doc.pages[0].shapes[last]];
        assert_eq!(
            themed_color_string(&doc, Some(&doc.pages[0]), chain[0], &chain, "FillForegnd"),
            expect,
            "{f}: {note}"
        );
        doc.pages[0].shapes.pop();
    }
}

#[test]
fn isthemed_follows_the_shapes_own_theme_row() {
    // #657: ISTHEMED() resolves from the SHAPE's effective theme
    // state. A shape CAN carry its own Theme Properties row (the
    // timeline corpus sample's shape carries the full set): its index
    // 0 is the explicit opt-OUT — the conditional keeps its green —
    // while an opt-in row (33) or no row of its own (the page's
    // theming) draws the theme's accent.
    let formula = r#"IF(ISTHEMED(),THEMEVAL("AccentColor"),RGB(0,255,0))"#;
    for (own_index, expect, note) in [
        (Some("0"), "#00FF00", "an own row of 0 opts the shape out"),
        (Some("33"), "#5B9BD5", "an own row of 33 opts the shape in"),
        (
            None,
            "#5B9BD5",
            "no row of its own inherits the page's theming",
        ),
    ] {
        let (doc, _pid, _sid) = witnessed_doc(Some("33"));
        let mut doc = doc;
        let mut s = Shape {
            id: 43,
            ..Shape::default()
        };
        if let Some(v) = own_index {
            s.sheet.set_cell("ColorSchemeIndex", Cell::value(v));
        }
        s.sheet.set_cell(
            "FillForegnd",
            Cell {
                v: Some("#00FF00".into()),
                f: Some(formula.into()),
                ..Cell::default()
            },
        );
        doc.pages[0].shapes.push(s);
        let last = doc.pages[0].shapes.len() - 1;
        let chain = [&doc.pages[0].shapes[last]];
        assert_eq!(
            themed_color_string(&doc, Some(&doc.pages[0]), chain[0], &chain, "FillForegnd"),
            expect,
            "own ColorSchemeIndex {own_index:?}: {note}"
        );
    }
}

#[test]
fn a_theme_pick_follows_the_scheme_swap() {
    // #454 C13: the palette's theme pick formula re-evaluates against
    // whatever scheme the page carries — the SAME (v, f) pair under
    // two schemes resolves to two different colours, which is the
    // "restyling follows" criterion at the resolver level. The CACHED
    // V does not update itself (the #455 staleness concern, recorded
    // in the C0 note): the renderer reads the formula, the cache
    // trails until the next explicit write.
    let f = r#"THEMEGUARD(TINT(THEMEVAL("AccentColor5"),48))"#;
    let (doc, _pid, _sid) = witnessed_doc(Some("33"));
    let page = &doc.pages[0];
    let sh = &page.shapes[0];
    let under_office =
        resolve_color_cell(&doc, Some(page), sh, &[], "FillForegnd", "#000000", Some(f));

    // The swapped scheme: the same package with accent5 recolored.
    const SWAPPED: &str = r#"<a:theme><a:themeElements><a:clrScheme name="Swapped">
<a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FEFFFF"/></a:lt1>
<a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2>
<a:accent1><a:srgbClr val="5B9BD5"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2>
<a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4>
<a:accent5><a:srgbClr val="7030A0"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6>
<a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink>
<a:extLst><a:ext uri="{E5AB0F22-1F6E-4C1F-AFAB-0C16D3C8B3D8}">
<vt:bkgnd><a:srgbClr val="FFFFFF"/></vt:bkgnd></a:ext></a:extLst>
</a:clrScheme></a:themeElements></a:theme>"#;
    let mut swapped = doc_with_theme_xml(SWAPPED);
    let base = witnessed_doc(Some("33")).0;
    swapped.stylesheets = base.stylesheets.clone();
    swapped.pages = base.pages.clone();
    let spage = &swapped.pages[0];
    let ssh = &spage.shapes[0];
    let under_swapped = resolve_color_cell(
        &swapped,
        Some(spage),
        ssh,
        &[],
        "FillForegnd",
        "#000000",
        Some(f),
    );

    assert_ne!(under_office, under_swapped, "the pick follows the scheme");
    // Each answer is its own scheme's TINT(accent5, +48) through the
    // engine — never a shared or stale value.
    let e = vsdx::formula::Env::new();
    for (resolved, accent5) in [
        (&under_office, (0x46u8, 0x72, 0xC4)), // the Office fixture's accent5
        (&under_swapped, (0x70, 0x30, 0xA0)),  // the swapped scheme's
    ] {
        let tinted = vsdx::formula::eval(
            &format!("TINT(RGB({},{},{}),48)", accent5.0, accent5.1, accent5.2),
            &e,
        )
        .unwrap()
        .as_f64()
        .unwrap() as u32;
        let expected = format!(
            "#{:02X}{:02X}{:02X}",
            tinted >> 16,
            (tinted >> 8) & 0xFF,
            tinted & 0xFF
        );
        assert_eq!(resolved, &expected, "each scheme answers its own tint");
    }
    // And the NAMED resolver — the walk the render takes — follows
    // the same swap on a cell carrying the pick formula.
    let mut pick_doc = doc.clone();
    pick_doc.pages[0].shapes[0].sheet.set_cell(
        "FillForegnd",
        vsdx::Cell {
            v: Some("#facca7".into()),
            f: Some(f.into()),
            ..vsdx::Cell::default()
        },
    );
    assert_eq!(
        resolve_color_cell_named(
            &pick_doc,
            Some(&pick_doc.pages[0]),
            &pick_doc.pages[0].shapes[0],
            &[],
            "FillForegnd"
        ),
        under_office,
        "the named walk resolves the pick formula against the scheme"
    );
}

#[test]
fn resolve_color_cell_answers_hex_index_themed_and_themeval() {
    // #454 C2: the public single-cell resolver answers the four value
    // kinds the palette's current-value bar reads — a hex literal, a
    // palette index, a `Themed` cell (the cell NAME picks the slot),
    // and a THEMEVAL pick formula — and keeps the cached V on a
    // theme-less page byte-for-byte.
    let (doc, _pid, _sid) = witnessed_doc(Some("33"));
    let page = &doc.pages[0];
    let sh = &page.shapes[0];
    // Hex literal: verbatim.
    assert_eq!(
        resolve_color_cell(&doc, Some(page), sh, &[], "FillForegnd", "#1122aB", None),
        "#1122aB"
    );
    // Palette index: the fixed standard palette's entry.
    assert_eq!(
        resolve_color_cell(&doc, Some(page), sh, &[], "LineColor", "2", None),
        "#FF0000"
    );
    // `Themed`: the cell NAME maps the slot — fill/line draw accent1,
    // the Character row's `Color` draws lt1.
    assert_eq!(
        resolve_color_cell(&doc, Some(page), sh, &[], "FillForegnd", "Themed", None),
        "#5B9BD5"
    );
    assert_eq!(
        resolve_color_cell(&doc, Some(page), sh, &[], "Color", "Themed", None),
        "#FEFFFF"
    );
    // A THEMEVAL pick formula evaluates through the same engine the
    // renderer uses: TINT(accent5, +48) — expected computed by eval,
    // never hard-coded.
    let f = r#"THEMEGUARD(TINT(THEMEVAL("AccentColor5"),48))"#;
    let e = vsdx::formula::Env::new();
    let tinted = vsdx::formula::eval("TINT(RGB(70,114,196),48)", &e) // accent5 4672C4
        .unwrap()
        .as_f64()
        .unwrap() as u32;
    let expected = format!(
        "#{:02X}{:02X}{:02X}",
        tinted >> 16,
        (tinted >> 8) & 0xFF,
        tinted & 0xFF
    );
    assert_eq!(
        resolve_color_cell(&doc, Some(page), sh, &[], "FillForegnd", "#000000", Some(f)),
        expected
    );
    // The named resolver answers the sheet cells through the same walk
    // the render takes.
    assert_eq!(
        resolve_color_cell_named(&doc, Some(page), sh, &[], "FillForegnd"),
        "#5B9BD5"
    );
    // Theme-less page: the cached V stands for every kind.
    let (bare, _bpid, _bsid) = witnessed_doc(None);
    let bpage = &bare.pages[0];
    let bsh = &bpage.shapes[0];
    assert_eq!(
        resolve_color_cell(
            &bare,
            Some(bpage),
            bsh,
            &[],
            "FillForegnd",
            "#1122aB",
            Some(f)
        ),
        "#1122aB",
        "the theme-less page keeps the cached V"
    );
    assert_eq!(
        resolve_color_cell(&bare, Some(bpage), bsh, &[], "FillForegnd", "Themed", None),
        "#000000",
        "a theme-less Themed cell is unresolvable at the CELL level — \
         color_value's documented black"
    );
    // The NAMED resolver keeps the walk's law: the theme-less chain
    // skips the unevaluating Themed marker to No Style white.
    assert_eq!(
        resolve_color_cell_named(&bare, Some(bpage), bsh, &[], "FillForegnd"),
        "#FFFFFF"
    );
}

#[test]
fn light2_and_dark2_selectors_resolve_the_scheme_slots() {
    // #454 C2: the palette grid's Text 2 / Background 2 columns pick
    // with `THEMEVAL("Dark2")` / `THEMEVAL("Light2")` — the dk2/lt2
    // slots the scheme parser already carries (chosen, unwitnessed
    // selectors; the C0 note records that). Both must resolve so the
    // columns follow a theme change.
    let (doc, _pid, _sid) = witnessed_doc(Some("33"));
    let page = &doc.pages[0];
    let sh = &page.shapes[0];
    for (f, want) in [
        (r#"THEMEVAL("Dark2")"#, "#44546A"),
        (r#"THEMEVAL("Light2")"#, "#E7E6E6"),
    ] {
        assert_eq!(
            resolve_color_cell(&doc, Some(page), sh, &[], "LineColor", "Themed", Some(f)),
            want,
            "{f}"
        );
    }
}

#[test]
fn isthemed_skips_a_stale_inherited_index_cache_for_the_master_row() {
    // PR #659 round: the index read was LOCAL-ONLY — an instance
    // whose sheet carries the stale `V='0' F='Inh'` cache (the file's
    // theme-less fallback, snapshotted from a different master
    // state) opted the shape out of a theme its own master carries
    // (the root's ColorSchemeIndex 33). The index now rides the same
    // chain-aware resolver the color cell did: the inherited cache
    // is skipped in favor of the master's row, and the ISTHEMED arm
    // draws the accent. An explicit local 0 still opts out — the
    // sibling test above pins that arm.
    let formula = r#"IF(ISTHEMED(),THEMEVAL("AccentColor"),RGB(0,255,0))"#;
    let (doc, _pid, _sid) = witnessed_doc(Some("33"));
    let mut doc = doc;
    // Master 7's root: the theme row the INSTANCE should resolve.
    let mut root = Shape {
        id: 70,
        ..Shape::default()
    };
    root.sheet.set_cell("ColorSchemeIndex", Cell::value("33"));
    doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![root],
        ..vsdx::model::Master::default()
    });
    // The instance: a stale opt-out CACHE under `F='Inh'`, plus the
    // ISTHEMED fill formula.
    let mut inst = Shape {
        id: 43,
        master: Some(7),
        ..Shape::default()
    };
    inst.sheet.set_cell(
        "ColorSchemeIndex",
        Cell {
            v: Some("0".into()),
            f: Some("Inh".into()),
            ..Cell::default()
        },
    );
    inst.sheet.set_cell(
        "FillForegnd",
        Cell {
            v: Some("#00FF00".into()),
            f: Some(formula.into()),
            ..Cell::default()
        },
    );
    doc.pages[0].shapes.push(inst);
    let last = doc.pages[0].shapes.len() - 1;
    let chain = [&doc.pages[0].shapes[last]];
    assert_eq!(
        themed_color_string(&doc, Some(&doc.pages[0]), chain[0], &chain, "FillForegnd"),
        "#5B9BD5",
        "the stale inherited cache loses to the master's theme row"
    );
}
