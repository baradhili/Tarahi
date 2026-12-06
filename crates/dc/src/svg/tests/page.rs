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
                height: &str,
                layer: Option<&str>| {
        let mut sheet = Sheet::default();
        sheet.set_cell("PageWidth", Cell::value("8.5"));
        sheet.set_cell("PageHeight", Cell::value(height));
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
        bg_height.unwrap_or("11"),
        layer_bg,
    );
    let foreground = page(
        0,
        "Page-1",
        vec![("BackPage", "4".into())],
        text_fg,
        "5",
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
