//! Tests for the page render entry points.
use super::*;

/// GitHub #22's no-ghost guarantee: `render_page_no_text` drops
/// exactly the named shape's text and keeps everything else.
#[test]
fn render_page_no_text_suppresses_only_that_shape() {
    let mut a = shape_at(1, (2.0, 8.0), 1.0, 1.0, 0.0);
    a.sheet.text = Some("alpha".into());
    let mut b = shape_at(2, (6.0, 8.0), 1.0, 1.0, 0.0);
    b.sheet.text = Some("beta".into());
    let (doc, page) = page_fixture(vec![a, b]);
    let full = render_page(&doc, &page).unwrap();
    assert!(full.contains("alpha") && full.contains("beta"));
    let skipped = render_page_no_text(&doc, &page, &[], 1).unwrap();
    assert!(!skipped.contains("alpha"), "edited shape's text is gone");
    assert!(skipped.contains("beta"), "other shapes keep their text");
    assert!(skipped.contains("<g transform"), "geometry keeps rendering");
}

/// A foreground page over a `BackPage` (#435 test seam): each page
/// carries one text shape (`text`), the foreground's height is set
/// explicitly, and the background's `PageHeight` is OMITTED when
/// `bg_height` is `None` (the F9 case). Layer member cells attach
/// when given.
fn back_page_doc(
    text_fg: &str,
    text_bg: &str,
    bg_height: Option<&str>,
    layer_fg: Option<&str>,
    layer_bg: Option<&str>,
) -> (Document, Page) {
    let page = |id: i64,
                name: &str,
                attrs: Vec<(&str, String)>,
                text: &str,
                height: Option<&str>,
                layer: Option<&str>| {
        let mut sheet = Sheet::default();
        sheet.set_cell("PageWidth", Cell::value("8.5"));
        // `None` omits the cell — the missing-PageHeight fallback case.
        if let Some(h) = height {
            sheet.set_cell("PageHeight", Cell::value(h));
        }
        let mut s = shape_at(1, (4.0, 8.0), 2.0, 1.0, 0.0);
        s.sheet.text = Some(text.into());
        if let Some(m) = layer {
            s.sheet.set_cell("LayerMember", Cell::value(m));
        }
        vsdx::Page {
            id,
            name: name.into(),
            attrs: attrs.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            children: vec![IndexChild::Sheet {
                tag: "PageSheet".into(),
                sheet,
            }],
            shapes: vec![s],
            part: format!("visio/pages/page{id}.xml"),
            ..vsdx::Page::default()
        }
    };
    let background = page(
        4,
        "VBackground-1",
        vec![("Background", "1".into())],
        text_bg,
        bg_height,
        layer_bg,
    );
    let foreground = page(
        0,
        "Page-1",
        vec![("BackPage", "4".into())],
        text_fg,
        Some("5"),
        layer_fg,
    );
    let doc = Document {
        pages: vec![background, foreground.clone()],
        ..Document::default()
    };
    (doc, foreground)
}

/// Round 2 review (F7): a selection render carries ONLY the selected
/// subtrees — neither the page's background chain nor non-selected
/// shapes may leak into a Copy-as-Picture crop.
#[test]
fn render_page_selection_excludes_backgrounds_and_unselected_shapes() {
    let mut a = shape_at(1, (2.0, 8.0), 1.0, 1.0, 0.0);
    a.sheet.text = Some("sel-a".into());
    let mut b = shape_at(2, (6.0, 8.0), 1.0, 1.0, 0.0);
    b.sheet.text = Some("sel-b".into());
    let (mut doc, mut page) = back_page_doc("sel-a", "BACKGROUND INK", Some("5"), None, None);
    // Two foreground shapes over the background (both ids distinct
    // from the background's shape 1 — the texts disambiguate).
    b.id = 3;
    page.shapes = vec![a, b];
    let idx = doc.pages.iter().position(|p| p.id == page.id).unwrap();
    doc.pages[idx] = page.clone();

    let svg = render_page_selection(&doc, &page, &[1]).unwrap();
    assert!(svg.contains("sel-a"), "the selected shape renders: {svg}");
    assert!(
        !svg.contains("sel-b"),
        "a non-selected shape never leaks into the picture"
    );
    assert!(
        !svg.contains("BACKGROUND INK"),
        "the background chain is not the selection's ink"
    );
    // The full-page render still composes the background (#435).
    let full = render_page(&doc, &page).unwrap();
    assert!(full.contains("BACKGROUND INK") && full.contains("sel-b"));
}

/// CodeRabbit round 4: an EMPTY selection is no picture. The public
/// selection entry point used to fall into `render_page_full`'s
/// empty-slice whole-page sentinel and hand a direct caller the
/// background chain and every shape (the GUI's Copy-as-Picture callers
/// guard the empty selection before calling). The sentinel itself is
/// untouched: the whole-page entry points still read an empty slice
/// as "everything".
#[test]
fn render_page_selection_refuses_an_empty_selection() {
    let (doc, page) = back_page_doc("FOREGROUND INK", "BACKGROUND INK", Some("5"), None, None);
    let err = render_page_selection(&doc, &page, &[])
        .expect_err("an empty selection has no picture to capture");
    assert!(
        err.to_string().contains("empty selection"),
        "the error names the cause: {err}"
    );
    // The whole-page sentinel still composes the background and every
    // shape.
    let full = render_page(&doc, &page).unwrap();
    assert!(
        full.contains("BACKGROUND INK") && full.contains("FOREGROUND INK"),
        "the whole-page render is unchanged"
    );
}

/// Round 2 review (F9): a background omitting `PageHeight` resolves
/// to the renderer's 11" default in BOTH the origin translate and the
/// ink walk — the translate used to fall back to the foreground's
/// height (5"), flattening dy to 0 while the ink flipped around 11,
/// putting background ink outside the foreground entirely.
#[test]
fn background_without_page_height_keeps_one_origin() {
    let (doc, page) = back_page_doc("FG", "BG INK", None, None, None);
    let svg = render_page(&doc, &page).unwrap();
    // dy = 5 − 11 = −6: the background's bottom-left (its origin)
    // realigns with the foreground's.
    assert!(
        svg.contains(r#"<g transform="translate(0, -6)">"#),
        "the default-height background shifts by the heights' delta: {svg}"
    );
    assert!(svg.contains("BG INK"), "the background ink still paints");
}

/// Local review round 3 (the slideshow question, pinned): the
/// composed render carries the background CHAIN exactly once — a
/// background of a background paints one layer each, the deepest
/// paper first, which is what the slideshow's single composed
/// texture and the export both consume.
#[test]
fn background_chain_composes_each_page_once() {
    let mk = |id: i64, name: &str, attrs: Vec<(&str, String)>, text: &str, height: &str| {
        let mut sheet = Sheet::default();
        sheet.set_cell("PageWidth", Cell::value("8.5"));
        sheet.set_cell("PageHeight", Cell::value(height));
        let mut s = shape_at(1, (4.0, 8.0), 2.0, 1.0, 0.0);
        s.sheet.text = Some(text.into());
        vsdx::Page {
            id,
            name: name.into(),
            attrs: attrs.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            children: vec![IndexChild::Sheet {
                tag: "PageSheet".into(),
                sheet,
            }],
            shapes: vec![s],
            part: format!("visio/pages/page{id}.xml"),
            ..vsdx::Page::default()
        }
    };
    let deep = mk(
        7,
        "VBackground-2",
        vec![("Background", "1".into())],
        "DEEP BG",
        "11",
    );
    let mid = mk(
        4,
        "VBackground-1",
        vec![("Background", "1".into()), ("BackPage", "7".into())],
        "MID BG",
        "11",
    );
    let foreground = mk(0, "Page-1", vec![("BackPage", "4".into())], "FG", "11");
    let doc = Document {
        pages: vec![deep, mid, foreground.clone()],
        ..Document::default()
    };
    let svg = render_page(&doc, &foreground).unwrap();
    assert_eq!(
        svg.matches("DEEP BG").count(),
        1,
        "the deepest background paints exactly once: {svg}"
    );
    assert_eq!(
        svg.matches("MID BG").count(),
        1,
        "the middle background once"
    );
    assert_eq!(svg.matches("FG").count(), 1, "the foreground once");
    let deep_pos = svg.find("DEEP BG").expect("deep present");
    let mid_pos = svg.find("MID BG").expect("mid present");
    assert!(deep_pos < mid_pos, "the deepest paper is farthest back");
}

/// Local review round 3: a selection naming a NESTED group member
/// renders that member's subtree at its page position — the ancestor
/// chain's composite transform wraps it — without the group's own
/// ink or the unselected sibling.
#[test]
fn selection_render_places_a_nested_member_at_its_page_position() {
    // A group at PinX=2, PinY=8 (page height 11 → SVG translate
    // y = 3), unrotated, unscaled, with two members side by side.
    let mut group = shape_at(1, (2.0, 8.0), 4.0, 2.0, 0.0);
    group.type_ = Some("Group".into());
    group.sheet.text = Some("GROUP LABEL".into());
    let mut member_a = shape_at(2, (1.0, 1.0), 1.0, 1.0, 0.0);
    member_a.sheet.text = Some("member-a".into());
    let mut member_b = shape_at(3, (3.0, 1.0), 1.0, 1.0, 0.0);
    member_b.sheet.text = Some("member-b".into());
    group.sub_shapes = vec![member_a, member_b];
    let (doc, page) = page_fixture(vec![group]);

    let svg = render_page_selection(&doc, &page, &[2]).unwrap();
    assert!(
        svg.contains("member-a"),
        "the selected member renders: {svg}"
    );
    assert!(
        !svg.contains("member-b"),
        "the unselected sibling stays out"
    );
    assert!(
        !svg.contains("GROUP LABEL"),
        "the group's own ink stays out"
    );
    // Page position: the wrapper is the ancestor chain's composite —
    // the group's own xform, translate(PinX, h−PinY)·…·translate(−LocPinX,
    // LocPinY) = translate(2−2, 3+1) = translate(0, 4) for the unit
    // scale/rotation here. Through it the member's local pin (1, 1)
    // lands at page y-up (1, 8) — exactly where the full group walk
    // paints it.
    assert!(
        svg.contains(r#"matrix(1.000000 0.000000 0.000000 1.000000 0.000000 4.000000)"#),
        "the member ink lands where the full group walk paints it: {svg}"
    );
}

/// Round 2 review (F10): layer visibility never crosses the
/// background chain — the foreground's hidden layer ROW INDEXES are
/// indexes into ITS layer section, and filtering background shapes by
/// them used to hide a background shape whose own LayerMember
/// happened to match a hidden foreground index.
#[test]
fn background_shapes_ignore_foreground_layer_visibility() {
    let (doc, page) = back_page_doc("FG INK", "BG INK", Some("11"), Some("0"), Some("0"));
    let svg = render_page_with(&doc, &page, &[0]).unwrap();
    assert!(
        !svg.contains("FG INK"),
        "the foreground layer member is hidden"
    );
    assert!(
        svg.contains("BG INK"),
        "the background's own layer 0 shape still paints"
    );
}
