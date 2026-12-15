//! Container recognition, page tabs/backgrounds, copy-as-picture, and media part naming.

use super::*;

/// #156: the Container Styles gallery — Design ▸ Containers… wraps a
/// two-shape selection in a master-based Classic container (members
/// #191: a container opened from a real file — the MASTER root carries
/// the SDCONT recognition rows and the page instance carries LOCAL
/// sections (the Visio-authored situation: Geometry snapshots, no
/// membership touched), so effective_sheet's either/or return used to
/// hide `User.msvStructureType` and the container was invisible.
fn container_instance_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("container-instance.vsdx");
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();

    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/>
<Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/>
</Types>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let document = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets><StyleSheet ID='0' NameU='No Style'>
  <Cell N='LineWeight' V='0.01041666666666667'/><Cell N='LineColor' V='0'/>
  <Cell N='FillForegnd' V='1'/><Cell N='FillPattern' V='1'/>
</StyleSheet></StyleSheets>
</VisioDocument>"#;
    let document_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/><Cell N='PageHeight' V='11'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;
    let pages_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#;
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='20' Type='Shape' Master='7' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='5.5'/>
  <Cell N='Width' V='3'/><Cell N='Height' V='2'/>
  <Cell N='LocPinX' V='1.5'/><Cell N='LocPinY' V='1'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='3'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='3'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
</Shape>
</Shapes>
</PageContents>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Classic' r:id='rId1'/>
</Masters>"#;
    let masters_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
</Relationships>"#;
    let master1 = r#"<?xml version="1.0" encoding="utf-8"?>
<MasterContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='3' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='1.5'/><Cell N='PinY' V='1'/>
  <Cell N='Width' V='3'/><Cell N='Height' V='2'/>
  <Cell N='LocPinX' V='1.5'/><Cell N='LocPinY' V='1'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='3'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='3'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='2'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
  <Section N='User'>
    <Row N='msvStructureType'><Cell N='Value' V='Container' U='STR'/><Cell N='Prompt' V=''/></Row>
    <Row N='msvSDContainerNoHighlight'><Cell N='Value' V='0'/><Cell N='Prompt' V=''/></Row>
  </Section>
</Shape>
</Shapes>
</MasterContents>"#;

    for (name, data) in [
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", root_rels),
        ("visio/document.xml", document),
        ("visio/_rels/document.xml.rels", document_rels),
        ("visio/pages/pages.xml", pages),
        ("visio/pages/_rels/pages.xml.rels", pages_rels),
        ("visio/pages/page1.xml", page1),
        ("visio/masters/masters.xml", masters),
        ("visio/masters/_rels/masters.xml.rels", masters_rels),
        ("visio/masters/master1.xml", master1),
    ] {
        w.start_file(name, opts).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap();
    path
}

/// A blank-vsdx copy with a stored media part spelled `IMAGE1.png`:
/// under OPC name equivalence it holds `image1.png`.
fn upper_case_media_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../dc-core/assets/blank.vsdx");
    let path = dir.join("upper-case-media.vsdx");
    let in_pkg = vsdx::Package::open(&src).unwrap();
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for name in in_pkg.part_names() {
        w.start_file(name, opts).unwrap();
        std::io::Write::write_all(&mut w, in_pkg.part(name).unwrap()).unwrap();
    }
    w.start_file("visio/media/IMAGE1.png", opts).unwrap();
    std::io::Write::write_all(&mut w, tiny_png(10).as_slice()).unwrap();
    w.finish().unwrap();
    path
}

/// An 8×8 PNG of one solid colour.
fn tiny_png(red: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([red, 40, 40, 255]));
    let mut b = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png)
        .unwrap();
    b
}

/// A blank-vsdx copy carrying the #486 repro: a stored
/// `visio/media/image2.png`, plus a page image relationship
/// `rId1 → ../media/image1.png` whose target part is NOT stored (a
/// damaged file, or one from a tool that strips media) and a
/// Foreign shape on the page referencing that rid.
fn dangling_media_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../dc-core/assets/blank.vsdx");
    let path = dir.join("dangling-media.vsdx");
    let in_pkg = vsdx::Package::open(&src).unwrap();
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for name in in_pkg.part_names() {
        w.start_file(name, opts).unwrap();
        let bytes = in_pkg.part(name).unwrap();
        let bytes = if name == "[Content_Types].xml" {
            // The png Default a real package with media carries.
            String::from_utf8_lossy(bytes)
                .replace(
                    "</Types>",
                    "<Default Extension=\"png\" ContentType=\"image/png\"/></Types>",
                )
                .into_bytes()
        } else if name == "visio/pages/page1.xml" {
            // A Foreign shape whose picture link dangles: rid rId1
            // gets a page rels entry below but no stored part.
            String::from_utf8_lossy(bytes)
                .replace(
                    "<Shapes/>",
                    "<Shapes><Shape ID='99' Type='Foreign'>\
                     <Cell N='PinX' V='4'/><Cell N='PinY' V='5.5'/>\
                     <Cell N='Width' V='1'/><Cell N='Height' V='1'/>\
                     <Cell N='LocPinX' V='0.5'/><Cell N='LocPinY' V='0.5'/>\
                     <Cell N='Angle' V='0'/><Cell N='FlipX' V='0'/>\
                     <Cell N='FlipY' V='0'/><Cell N='ResizeMode' V='0'/>\
                     <ForeignData Type='Bitmap' ForeignType='Bitmap' \
                     CompressionType='PNG' r:id='rId1'/>\
                     </Shape></Shapes>",
                )
                .into_bytes()
        } else {
            bytes.to_vec()
        };
        std::io::Write::write_all(&mut w, &bytes).unwrap();
    }
    w.start_file("visio/media/image2.png", opts).unwrap();
    std::io::Write::write_all(&mut w, tiny_png(90).as_slice()).unwrap();
    // The page relationship whose target part is missing.
    w.start_file("visio/pages/_rels/page1.xml.rels", opts)
        .unwrap();
    std::io::Write::write_all(
        &mut w,
        br#"<?xml version="1.0" encoding="utf-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/image" Target="../media/image1.png"/></Relationships>"#,
    )
    .unwrap();
    w.finish().unwrap();
    path
}

/// #191: selecting the master-based container raises the Container
/// Tools tab, and the Highlight Members toggle resolves the master
/// root's `msvSDContainerNoHighlight` (default on) and materializes
/// the local row on first edit.
#[test]
fn master_based_container_recognition_and_highlight() {
    let tmp = tempfile::tempdir().unwrap();
    let path = container_instance_fixture(tmp.path());
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            move |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&path),
        );
    h.run();
    h.run();
    let page = h.state().debug_page_ids()[0];

    // The instance has local sections and no membership rows — the
    // exact shape of a real Visio-authored container instance.
    assert!(
        h.state().debug_shape_screen_rect_for_test(20).is_some(),
        "the master instance is on the page"
    );
    let sr = h.state().debug_shape_screen_rect_for_test(20).unwrap();
    click_at(&mut h, sr.center(), egui::PointerButton::Primary);
    h.run();
    assert!(
        h.state().debug_tab_is_container_tools(),
        "the Container Tools tab raises for a master-based container"
    );
    assert_eq!(
        h.state()
            .debug_user_row(page, 20, "msvStructureType")
            .as_deref(),
        Some("Container"),
        "the master root's recognition row resolves"
    );

    // Highlight toggles against the master-root default (on): first
    // click writes off (1) locally, second restores on (0).
    h.get_by_label_contains("Highlight Members").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_user_row(page, 20, "msvSDContainerNoHighlight")
            .as_deref(),
        Some("1"),
        "off materialized on the instance"
    );
    h.get_by_label_contains("Highlight Members").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_user_row(page, 20, "msvSDContainerNoHighlight")
            .as_deref(),
        Some("0"),
        "back on"
    );

    // One undo per toggle.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state()
            .debug_user_row(page, 20, "msvSDContainerNoHighlight")
            .as_deref(),
        Some("1"),
        "undo restores the first toggle"
    );
}

/// re-pointed, one undo); the contextual Container Tools tab raises,
/// restyles via Belt (old container replaced), and the member
/// highlight toggle writes the container's msvSDContainerNoHighlight.
#[test]
fn container_styles_gallery_tab_and_highlight() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    let n0 = h.state().debug_shape_count();

    // Select both (click A, shift-click B).
    let asr2 = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    let bsr = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    click_at(&mut h, asr2.center(), egui::PointerButton::Primary);
    h.run();
    h.hover_at(bsr.center());
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: bsr.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::SHIFT,
        });
    }
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
    assert_eq!(h.state().debug_sel_set_len(), 2, "both selected");

    // Insert ▸ Diagram Parts ▸ Containers… ▸ Classic (#252 moved the
    // gallery from Design to Insert, Visio's placement).
    h.get_by_label_contains("Insert").click();
    h.run();
    h.get_by_label_contains("Containers…").click();
    h.run();
    h.get_by_label("Classic").click();
    h.run();

    // A master-based container wrapped the pair: +1 shape, members
    // re-pointed at it, it is the selection, the contextual tab is up.
    assert_eq!(
        h.state().debug_shape_count(),
        n0 + 1,
        "the container landed"
    );
    let (_, c) = h.state().debug_sel().expect("container selected");
    for m in [a, b] {
        assert_eq!(
            h.state()
                .debug_user_row(page, m, "msvSDContainerShape")
                .as_deref(),
            Some(c.to_string().as_str()),
            "member {m} points at the new container"
        );
    }
    assert!(
        h.state().debug_tab_is_container_tools(),
        "the Container Tools tab raised"
    );

    // Restyle to Belt: the OLD container goes, members re-point at a
    // new one — still n0+1 shapes, still members of a container.
    h.get_by_label_contains("Belt").click();
    h.run();
    assert_eq!(h.state().debug_shape_count(), n0 + 1, "one swap, no leak");
    let (_, c2) = h.state().debug_sel().expect("new container selected");
    assert_ne!(c, c2, "the restyle replaced the container");
    for m in [a, b] {
        assert_eq!(
            h.state()
                .debug_user_row(page, m, "msvSDContainerShape")
                .as_deref(),
            Some(c2.to_string().as_str()),
            "member {m} re-pointed at the restyled container"
        );
    }

    // The member-highlight toggle writes the container's
    // msvSDContainerNoHighlight row (1 = off).
    h.get_by_label_contains("Highlight Members").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_user_row(page, c2, "msvSDContainerNoHighlight")
            .as_deref(),
        Some("1".to_string().into_boxed_str().as_ref()),
        "highlight off lands on the container"
    );

    // One undo per action: back through the toggle, the restyle, the
    // first wrap.
    for _ in 0..3 {
        h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
        h.run();
    }
    assert_eq!(h.state().debug_shape_count(), n0, "undo unwinds everything");
}

/// #113 remainder: the page-tab menu's background mark — Set as
/// Background writes the mark (the Backgrounds gallery then lists the
/// page; an unmarked page never shows as a choice), Remove clears it.
#[test]
fn page_tab_menu_marks_a_background() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Two pages.
    let tab = h.get_by_label("Page-1").rect().center();
    click_at(&mut h, tab, egui::PointerButton::Secondary);
    h.run();
    h.get_all_by_label_contains("Insert Page")
        .into_iter()
        .find(|n| n.rect().height() < 30.0)
        .expect("Insert Page… row")
        .click();
    h.run();
    let pages: Vec<i64> = h.state().debug_page_ids();
    assert_eq!(pages.len(), 2);

    // Mark Page-2 as a background from ITS tab.
    let tab2 = h.get_by_label("Page-2").rect().center();
    click_at(&mut h, tab2, egui::PointerButton::Secondary);
    h.run();
    h.get_by_label_contains("Set as Background").click();
    h.run();
    assert!(
        h.state().debug_page_is_bg(pages[1]),
        "Page-2 carries the mark"
    );
    assert!(
        !h.state().debug_page_is_bg(pages[0]),
        "Page-1 stays foreground"
    );

    // The Backgrounds gallery (on Page-1) now lists Page-2 only.
    h.get_by_label("Page-1").click();
    h.run();
    h.get_by_label_contains("Design").click();
    h.run();
    h.get_by_label_contains("Backgrounds").click();
    h.run();
    let listed = h
        .query_all_by_label_contains("(page")
        .filter(|n| strip_bidi(&format!("{:?}", n)).contains("(page 2)"))
        .count();
    assert_eq!(listed, 1, "the marked page is the gallery entry");
    assert_eq!(
        h.query_all_by_label_contains("(page")
            .filter(|n| strip_bidi(&format!("{:?}", n)).contains("(page 1)"))
            .count(),
        0,
        "a foreground page never lists as a background"
    );

    // Remove the mark; the gallery is empty again.
    let tab2 = h.get_by_label("Page-2").rect().center();
    click_at(&mut h, tab2, egui::PointerButton::Secondary);
    h.run();
    h.get_by_label_contains("Remove Background Mark").click();
    h.run();
    assert!(!h.state().debug_page_is_bg(pages[1]), "mark removed");
}

/// #113 remainder: Copy as Picture's vector flavor — the SVG markup
/// (selection-only viewBox) lands for the clipboard.
#[test]
fn copy_as_picture_svg_vector() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_, a) = place_master(&mut h, 2);
    let _ = a;

    // Right-click ▸ Copy as Picture… ▸ Vector (SVG) ▸ Copy Picture.
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    click_at(&mut h, asr.center(), egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("ctx menu");
    h.get_all_by_label_contains("Copy as Picture")
        .into_iter()
        .find(|n| menu.expand(2.0).contains_rect(n.rect()))
        .expect("Copy as Picture… row")
        .click();
    h.run();
    h.get_by_label_contains("Vector (SVG)").click();
    h.run();
    h.get_by_label("Copy Picture").click();
    h.run();
    let svg = h.state().debug_last_picture_text().expect("SVG copied");
    assert!(svg.starts_with("<svg"), "an SVG document: {}", &svg[..40]);
    assert!(
        svg.contains("viewBox=\""),
        "the viewBox is retargeted to the selection"
    );
    // The rebuilt root is well-formed: the whole document parses
    // (token-stripping the emitted root left orphan viewBox tokens).
    assert!(
        dc_ui::svgimg::parse_svg(&svg, dc_ui::perf::Kind::Thumb).is_ok(),
        "the copied SVG parses: {}",
        &svg[..svg.len().min(160)]
    );
}

/// A picture inserts as a Foreign shape carrying real media: a PNG in,
/// a media part + rel recorded, and the render path sees it.
#[test]
fn picture_inserts_as_foreign_shape_with_media() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    // A 16×16 red PNG.
    let png = {
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([200, 30, 30, 255]));
        let mut b = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png)
            .unwrap();
        b
    };
    h.state_mut().debug_insert_picture_bytes(&png);
    h.run();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "the picture shape landed");
    let media = h.state().debug_media_parts();
    assert_eq!(media.len(), 1, "one media part: {media:?}");
    assert!(media[0].starts_with("visio/media/image"), "{media:?}");
    // Natural size: 16 px / 96 dpi = 1/6 in.
    let (page, pic) = h.state().debug_sel().expect("picture selected");
    let w = cell_of(&h, page, pic, "Width");
    assert!((w - 16.0 / 96.0).abs() < 1e-5, "natural width: {w}");
    // Undo removes it (the media ref rides the model — still present,
    // but the shape is gone).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 0);
}

/// Copy as Picture produces a real PNG of the selection (URS-1200).
#[test]
fn copy_as_picture_encodes_the_selection() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_page, a) = place_master(&mut h, 2);
    // Context menu → Copy as Picture… → Copy.
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    click_at(&mut h, asr.center(), egui::PointerButton::Secondary);
    h.run();
    h.get_by_label_contains("Copy as Picture").click();
    h.run();
    h.get_by_label("Copy Picture").click();
    h.run();
    let len = h.state().debug_last_picture_len().expect("a PNG encoded");
    assert!(len > 100, "a real PNG, {len} bytes");
    assert!(
        h.state().debug_status().contains("picture copied"),
        "status: {}",
        h.state().debug_status()
    );
}

/// Page size: a preset writes PageWidth/PageHeight undoably (URS-1122).
#[test]
fn page_size_preset_applies_and_undoes() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (w0, h0) = h.state().debug_page_size();
    h.get_by_label_contains("Design").click();
    h.run();
    h.get_by_label("Size").click();
    h.run();
    h.get_by_label("A4").click();
    h.run();
    h.run();
    let (w1, h1) = h.state().debug_page_size();
    assert!(
        (w1 - 8.27).abs() < 0.01 && (h1 - 11.69).abs() < 0.01,
        "A4: {w1}×{h1}"
    );
    // Orientation swaps (the dialog is still open — its radio).
    h.get_by_label("Landscape").click();
    h.run();
    let (w2, h2) = h.state().debug_page_size();
    assert!(
        (w2 - h1).abs() < 0.01 && (h2 - w1).abs() < 0.01,
        "swapped: {w2}×{h2}"
    );
    // Two undoes return to the original.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let (w3, h3) = h.state().debug_page_size();
    assert!((w3 - w0).abs() < 0.01 && (h3 - h0).abs() < 0.01);
}

/// Background pages: assign, and the flag persists on the page index
/// attrs (URS-1158) — the underlay raster renders beneath.
#[test]
fn background_page_assignment_and_underlay() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (_page, _a) = place_master(&mut h, 2);
    assert_eq!(h.state().debug_back_page(), None);
    // A second page becomes the background of page 1... actually the
    // CURRENT page gets the background; add a page, put a shape on it,
    // switch back, assign.
    // A second page carries the background content; AddPage switches
    // to it (the tab strip's insert semantics).
    let _page2 = h.state_mut().debug_add_page();
    h.run();
    h.run();
    // The tab: exact label "Page-2" (the dialog row is longer).
    h.get_by_label("Page-2").click();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 0, "fresh page is empty");
    let (p2, b) = place_master(&mut h, 2);
    let _ = (p2, b);
    // #113 remainder: the gallery lists MARKED pages only — mark
    // page 2 as a background from its tab before assigning.
    let tab2 = h.get_by_label("Page-2").rect().center();
    click_at(&mut h, tab2, egui::PointerButton::Secondary);
    h.run();
    h.get_by_label_contains("Set as Background").click();
    h.run();
    // Switch back to page 1 and assign page 2 as its background.
    h.get_by_label_contains("Page-1").click();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "page 1 kept its shape");
    h.get_by_label_contains("Design").click();
    h.run();
    h.get_by_label_contains("Backgrounds").click();
    h.run();
    // The dialog lists the other page; pick it (row text has the id).
    h.get_by_label_contains("(page").click();
    h.run();
    let bp = h.state().debug_back_page();
    assert!(bp.is_some(), "background assigned");
    // The underlay chain renders beneath across repaints without
    // panic, and the flag persists.
    h.run();
    h.run();
    assert_eq!(h.state().debug_back_page(), bp);
}

/// CodeRabbit pass over the branch: a two-shape move where BOTH ends
/// of one connector are glued to moved shapes reroutes the connector
/// once, from both new endpoints (the per-Connect race read stale
/// opposite ends).
#[test]
fn moving_both_glued_shapes_reroutes_once_consistently() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, a) = place_master(&mut h, 2);
    let asr = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    drag_naturally(&mut h, asr.center(), egui::vec2(150.0, 0.0));
    let (_, b) = place_master(&mut h, 2);
    h.get_by_label_contains("Home").click();
    h.run();
    h.get_by_label_contains("Connector").click();
    h.run();
    let press = h
        .state()
        .debug_shape_screen_rect_for_test(a)
        .unwrap()
        .center();
    let release = h
        .state()
        .debug_shape_screen_rect_for_test(b)
        .unwrap()
        .center();
    ruler_drag(&mut h, press, release);
    let conn = h.state().debug_connects()[0].0;

    // Move BOTH shapes as one selection.
    h.get_by_label_contains("Pointer Tool").click();
    h.run();
    let ars = h.state().debug_shape_screen_rect_for_test(a).unwrap();
    let brs = h.state().debug_shape_screen_rect_for_test(b).unwrap();
    click_at(&mut h, ars.center(), egui::PointerButton::Primary);
    h.run();
    h.hover_at(brs.center());
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::SHIFT));
    h.event(egui::Event::PointerButton {
        pos: brs.center(),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::SHIFT,
    });
    h.event(egui::Event::PointerButton {
        pos: brs.center(),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::SHIFT,
    });
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
    assert_eq!(h.state().debug_sel_set_len(), 2);
    // Drag B (a selection member) — both move together.
    drag_naturally(&mut h, brs.center(), egui::vec2(-40.0, 30.0));

    // Both attachments followed their shapes and the frame matches
    // the endpoints: Pin is the midpoint, Width/Height the deltas.
    let ar = h.state().debug_shape_page_rect(a).unwrap();
    let br = h.state().debug_shape_page_rect(b).unwrap();
    let bx = cell_of(&h, page, conn, "BeginX");
    let by = cell_of(&h, page, conn, "BeginY");
    let ex = cell_of(&h, page, conn, "EndX");
    let ey = cell_of(&h, page, conn, "EndY");
    // Begin attaches on A's left edge; end on B's right edge.
    assert!(
        (bx - ar.0).abs() < 1e-5,
        "begin followed A: {bx} vs {}",
        ar.0
    );
    assert!(
        (ex - (br.0 + br.2)).abs() < 1e-5,
        "end followed B: {ex} vs {}",
        br.0 + br.2
    );
    let px = cell_of(&h, page, conn, "PinX");
    let py = cell_of(&h, page, conn, "PinY");
    let w = cell_of(&h, page, conn, "Width");
    let hgt = cell_of(&h, page, conn, "Height");
    assert!((px - (bx + ex) / 2.0).abs() < 1e-5, "frame matches ends");
    assert!((py - (by + ey) / 2.0).abs() < 1e-5);
    assert!((w - (ex - bx)).abs() < 1e-5);
    assert!((hgt - (ey - by)).abs() < 1e-5);
}

/// CodeRabbit pass: a second picture on the same page gets its own
/// relationship id (both render, both persist distinct parts).
#[test]
fn second_picture_gets_a_unique_relationship() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let png = |r: u8| {
        let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([r, 40, 40, 255]));
        let mut b = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut b), image::ImageFormat::Png)
            .unwrap();
        b
    };
    h.state_mut().debug_insert_picture_bytes(&png(30));
    h.run();
    // Deselect so the second insert is independent.
    let deselect = h.state().debug_canvas_rect().left_top() + egui::vec2(40.0, 40.0);
    click_at(&mut h, deselect, egui::PointerButton::Primary);
    h.run();
    h.state_mut().debug_insert_picture_bytes(&png(220));
    h.run();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2, "both pictures landed");
    let media = h.state().debug_media_parts();
    assert_eq!(media.len(), 2, "two distinct parts: {media:?}");
    assert_ne!(media[0], media[1]);
}

/// OPC part names compare ASCII-case-insensitively: a stored
/// `IMAGE1.png` holds the name `image1.png`. The allocator matched
/// `image` case-sensitively and took one past the highest number it
/// saw, so the new picture's part was the stored part's own name.
#[test]
fn a_picture_takes_no_media_name_a_stored_part_holds_under_opc_equivalence() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = upper_case_media_fixture(tmp.path());
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&doc),
        );
    h.run();
    h.run();
    h.state_mut().debug_insert_picture_bytes(&tiny_png(30));
    h.run();
    h.run();
    let media = h.state().debug_media_parts();
    assert_eq!(
        media,
        ["visio/media/image2.png"],
        "the stored part keeps its name"
    );
}

/// With nothing stored or pending, the first picture takes
/// `image1.png` and the next the first name after it.
#[test]
fn pictures_take_the_first_free_media_name() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    h.state_mut().debug_insert_picture_bytes(&tiny_png(30));
    h.run();
    let deselect = h.state().debug_canvas_rect().left_top() + egui::vec2(40.0, 40.0);
    click_at(&mut h, deselect, egui::PointerButton::Primary);
    h.run();
    h.state_mut().debug_insert_picture_bytes(&tiny_png(220));
    h.run();
    h.run();
    let media = h.state().debug_media_parts();
    assert_eq!(
        media,
        ["visio/media/image1.png", "visio/media/image2.png"],
        "the first free names, in order"
    );
}

/// #486: a dangling image relationship still owns its target name.
/// A `rId1 → image1.png` with no stored part, beside a stored
/// `image2.png`, puts a new picture at `image3.png` — and the broken
/// shape stays blank instead of picking up the new picture's bytes
/// through the shared part name.
#[test]
fn a_dangling_image_relationship_keeps_its_media_name() {
    let tmp = tempfile::tempdir().unwrap();
    let doc = dangling_media_fixture(tmp.path());
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&doc),
        );
    h.run();
    h.run();
    // The broken shape renders blank: its target part is missing.
    let before = h.state().debug_page_svg().unwrap_or_default();
    assert!(
        !before.contains("<image"),
        "the dangling link renders blank"
    );
    h.state_mut().debug_insert_picture_bytes(&tiny_png(30));
    h.run();
    h.run();
    let media = h.state().debug_media_parts();
    assert_eq!(
        media,
        ["visio/media/image3.png"],
        "the dangling name and the stored part are both reserved"
    );
    // The substitution the fix removes: only the new picture renders
    // — the old shape's link must not resolve to the new bytes.
    let after = h.state().debug_page_svg().unwrap_or_default();
    assert_eq!(after.matches("<image").count(), 1, "only the new picture");
}
