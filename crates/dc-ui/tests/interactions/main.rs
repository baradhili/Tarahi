//! kittest coverage for the Visio 2016 shape paradigm: drag a master from
//! the stencil onto the page, right-click a shape for its context menu,
//! act on it (delete / duplicate), and double-click into text editing
//! (EventDblClick, GitHub #20).

//!
//! The suite is split into thematic section modules along the original
//! flat file's runs; shared harness/gesture/fixture helpers live here and
//! reach every module through `use super::*;`.

#[path = "../common/mod.rs"]
mod common;

use dc_ui::app::App;
use egui::Pos2;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::io::Write;

/// Strip the zero-width bidi isolation marks fluent wraps interpolated
/// values in (#257 item 3, `build.rs`): the marks render nothing but
/// sit inside status strings, so string assertions compare against the
/// stripped form.
fn strip_bidi(s: &str) -> String {
    // The Debug form escapes the marks as literal `\u{206X}` text —
    // strip both the real characters and their escape spellings.
    let real = s
        .chars()
        .filter(|c| !matches!(c, '\u{2066}'..='\u{2069}'))
        .collect::<String>();
    real.replace("\\u{2066}", "")
        .replace("\\u{2067}", "")
        .replace("\\u{2068}", "")
        .replace("\\u{2069}", "")
}

/// Whitespace-collapsed text: a wrapped label breaks its text across
/// lines, so a phrase that spans the break matches only after this.
fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every text the frame carries — a node's label, or a Label's value
/// (where AccessKit stores a Label's text) — bidi marks stripped
/// (`strip_bidi`) and whitespace-collapsed (#32 W2.8's window and
/// Data Selector tests).
fn frame_texts(h: &Harness<'_, App>) -> Vec<String> {
    use egui_kittest::kittest::{NodeT, Queryable};
    h.query_all(egui_kittest::kittest::By::default())
        .filter_map(|n| {
            let a = n.accesskit_node();
            let raw = if a.role() == egui::Role::Label {
                a.value()
            } else {
                a.label()
            };
            let t = collapse_ws(&strip_bidi(&raw?));
            (!t.is_empty()).then_some(t)
        })
        .collect()
}

/// Assert some text on the frame contains `needle` (the whole frame's
/// texts ride the failure message).
#[track_caller]
fn assert_text(h: &Harness<'_, App>, needle: &str) {
    let needle = collapse_ws(needle);
    assert!(
        frame_texts(h).iter().any(|t| t.contains(&needle)),
        "no text contains {needle:?}; the frame carries: {:#?}",
        frame_texts(h)
    );
}

#[track_caller]
fn assert_no_text(h: &Harness<'_, App>, needle: &str) {
    let needle = collapse_ws(needle);
    assert!(
        !frame_texts(h).iter().any(|t| t.contains(&needle)),
        "a text contains {needle:?}: {:#?}",
        frame_texts(h)
    );
}

fn harness_with_blank() -> Harness<'static, App> {
    find_harness_with_width(1280.0)
}

fn find_harness_with_width(w: f32) -> Harness<'static, App> {
    // Goldens/steps must be machine-independent: pin text to the
    // embedded Carlito rather than this machine's installed fonts.
    dc_ui::svgimg::pin_determinism_for_tests();
    common::kittest_harness_state()
        .with_size(egui::vec2(w, 800.0))
        // #203 review: the settle-gate repaint (#124 item 6.2) keeps
        // frames alive until the zoom bucket holds after open — give
        // run() the steps it needs.
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                // The NATIVE missing-glyph policy: egui_kittest defaults
                // to Panic, but the shell is a native app whose default
                // is Tofu — a test that paints arbitrary SYSTEM content
                // (the font combo lists every installed family, and
                // hosted macOS carries family names in scripts the
                // shell's font stack cannot draw) must not panic where
                // the product draws a box (PR #716's macOS CI round).
                ui.ctx()
                    .set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        )
}

/// egui groups a click pair only when the two releases land inside its
/// double-click window (0.3 s of input time), and each kittest step
/// advances that clock by `step_dt` — the default 0.25 s pushes the
/// pair's releases 0.5 s apart, so these tests step at 0.05 s (and may
/// then need more steps to settle the same frames).
fn dblclick_harness_with_blank() -> Harness<'static, App> {
    dc_ui::svgimg::pin_determinism_for_tests();
    common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.05)
        .with_max_steps(30)
        // #203 review: settle-gate repaint budget (see harness_with_blank).
        .build_ui_state(
            |ui, app: &mut App| {
                // The NATIVE missing-glyph policy: egui_kittest defaults
                // to Panic, but the shell is a native app whose default
                // is Tofu — a test that paints arbitrary SYSTEM content
                // (the font combo lists every installed family, and
                // hosted macOS carries family names in scripts the
                // shell's font stack cannot draw) must not panic where
                // the product draws a box (PR #716's macOS CI round).
                ui.ctx()
                    .set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        )
}

/// Click (press + release queued together, then settle — the kittest
/// convention; settling between press and release cancels the click).
fn click_at(h: &mut Harness<'_, App>, pos: Pos2, button: egui::PointerButton) {
    let b = |pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(pos);
    h.event(b(true));
    h.event(b(false));
    h.run();
}

/// Double-click: both press/release pairs queued back-to-back so the
/// releases stay inside egui's double-click window (see the harness
/// builder above for the step timing that makes this deterministic).
fn dbl_click_at(h: &mut Harness<'_, App>, pos: Pos2) {
    let b = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(pos);
    h.event(b(true));
    h.event(b(false));
    h.event(b(true));
    h.event(b(false));
    h.run();
}

// ------------------------------------------------------------------
// GitHub #59: reliable handles, shapesheet guards, 1D line handles.

/// The id of the blank template's 1D Line master (stencil cells expose
/// (id, rect) pairs; see blank.vsdx).
const LINE_MASTER: i64 = 9;

/// One numeric cell of a shape, parsed (avoids closure-borrow fights
/// with the harness in the line tests).
fn cell_of(h: &Harness<'_, App>, page: i64, shape: i64, n: &str) -> f64 {
    h.state()
        .debug_cell(page, shape, n)
        .unwrap()
        .0
        .parse::<f64>()
        .unwrap()
}

/// A natural mouse gesture — press, several small movements across
/// frames, release — exactly the shape of drag that egui's
/// click-vs-drag disambiguation used to swallow (GitHub #59).
fn drag_naturally(h: &mut Harness<'_, App>, from: Pos2, by: egui::Vec2) {
    let b = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(from);
    h.event(b(from, true));
    h.run(); // the press frame arms the drag
    for t in [0.25, 0.5, 0.75, 1.0] {
        h.hover_at(from + by * t);
        h.run();
    }
    h.event(b(from + by, false));
    h.run();
}

/// Drag a guide out of a ruler (#113): press in a ruler band, move
/// across frames, release over the page. `from` must sit inside the
/// ruler band, `to` inside the page.
fn ruler_drag(h: &mut Harness<'_, App>, from: egui::Pos2, to: egui::Pos2) {
    let press = egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    let release = egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(from);
    h.event(press);
    h.run();
    h.hover_at(from + (to - from) * 0.5);
    h.run();
    h.hover_at(to);
    h.run();
    h.event(release);
    h.run();
}

/// Place a master through the stencil's click-to-arm, click-to-place
/// path and return the (page, shape) of the placed instance.
fn place_master(h: &mut Harness<'_, App>, master: i64) -> (i64, i64) {
    // Quick Shapes (#88) added a first entry, so a target master's
    // cell may sit below the fold — wheel the pane until the cell is
    // in the viewport before clicking it.
    let mut wheels = 0;
    let from = loop {
        let cell = h
            .state()
            .debug_master_cells()
            .into_iter()
            .find(|(id, _)| *id == (dc_ui::stencil::StencilId::Document, master))
            .map(|(_, r)| r)
            .unwrap_or_else(|| panic!("master {master} in the stencil"));
        if cell.center().y < 760.0 {
            break cell.center();
        }
        wheels += 1;
        assert!(wheels < 40, "pane never scrolled master {master} into view");
        h.hover_at(egui::pos2(80.0, 400.0));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        h.run_steps(3);
    };
    let to = h.state().debug_canvas_rect().center();
    click_at(h, from, egui::PointerButton::Primary);
    click_at(h, to, egui::PointerButton::Primary);
    h.run();
    h.state().debug_sel().expect("placed shape is selected")
}

fn ctx_menu_snapshot(h: &mut Harness<'_, App>, name: &str) {
    // Tolerances mirror shell.rs: anti-aliasing differs per GPU/driver.
    h.snapshot_options(
        name,
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(10_000),
    );
}

/// A blank-vsdx copy whose Rectangle master (2) carries a Hyperlink
/// row (#139): instances inherit it into the follow list and the
/// dialog. Synthetic content — no Microsoft bits beyond the blank
/// template this repo already ships.
fn hyperlink_master_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../dc-core/assets/blank.vsdx");
    let injection = "  <Section N='Hyperlink'>\
<Row IX='1'><Cell N='Address' V='https://master.example/doc'/><Cell N='Description' V='Inherited link'/></Row>\
</Section>\n</Shape>";
    let path = dir.join("hyperlink-master.vsdx");
    let in_pkg = vsdx::Package::open(&src).unwrap();
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    for name in in_pkg.part_names() {
        let data = in_pkg.part(name).unwrap().to_vec();
        let data = if name == "visio/masters/master2.xml" {
            String::from_utf8(data)
                .unwrap()
                .replacen("</Shape>", injection, 1)
                .into_bytes()
        } else {
            data
        };
        w.start_file(name, opts).unwrap();
        std::io::Write::write_all(&mut w, &data).unwrap();
    }
    w.finish().unwrap();
    path
}

// ---------------------------------------------------------------------------
// Multiple open stencils (GitHub #63 sub-issue 1 / #82)
// ---------------------------------------------------------------------------

/// A synthetic standalone stencil (.vssx) written from an in-code
/// model — Tarahi's own fixture, no Microsoft content. Master
/// ids are caller-chosen so tests can make two stencils collide.
/// Pump the harness until the dialog worker's answer lands in the
/// stencil pane (a FIXED frame count races the worker thread on slow
/// CI runners — the Windows job of PR #159 saw 8 frames not suffice);
/// bounded, and yields a wall-clock slice periodically so the worker
/// can actually finish.
fn wait_for_stencil_entry(h: &mut egui_kittest::Harness<'_, App>) {
    let mut waited = 0;
    while h.state().debug_stencil_entries().is_empty() {
        waited += 1;
        assert!(waited < 20_000, "dialog worker never answered");
        h.run();
        if waited % 500 == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

/// [`synth_stencil`] with extra `Hidden='1'` masters (#88: Quick
/// Shapes excludes them; the pane entry itself still lists them).
fn synth_stencil_opts(
    dir: &std::path::Path,
    stem: &str,
    masters: &[(&str, i64)],
    hidden: &[(&str, i64)],
) -> std::path::PathBuf {
    synth_stencil_full(dir, stem, masters, hidden, &[], &[])
}

#[allow(clippy::too_many_arguments)]
fn synth_stencil_full(
    dir: &std::path::Path,
    stem: &str,
    masters: &[(&str, i64)],
    hidden: &[(&str, i64)],
    conn: &[(i64, f64, f64)],
    sizes: &[(&str, f64, f64)],
) -> std::path::PathBuf {
    use vsdx::model::*;
    let xmlns = || {
        vec![
            (
                "xmlns".to_string(),
                "http://schemas.microsoft.com/office/visio/2012/main".to_string(),
            ),
            (
                "xmlns:r".to_string(),
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships".to_string(),
            ),
        ]
    };
    let mut doc = vsdx::Document {
        root_attrs: xmlns(),
        pages_attrs: xmlns(),
        masters_attrs: xmlns(),
        doc_part: "visio/document.xml".into(),
        pages_part: "visio/pages/pages.xml".into(),
        items: vec![DocItem::StyleSheets],
        ..Document::default()
    };
    let ss_attrs = vec![
        ("ID".into(), "0".into()),
        ("NameU".into(), "No Style".into()),
    ];
    doc.stylesheets.push(StyleSheet {
        id: 0,
        name_u: Some("No Style".into()),
        attrs: ss_attrs.clone(),
        sheet: Sheet {
            attrs: ss_attrs,
            ..Sheet::default()
        },
    });
    let all: Vec<(&str, i64, bool)> = masters
        .iter()
        .map(|(n, i)| (*n, *i, false))
        .chain(hidden.iter().map(|(n, i)| (*n, *i, true)))
        .collect();
    for (i, (name, id, is_hidden)) in all.iter().enumerate() {
        let mut sheet = Sheet::default();
        let (w, h) = sizes
            .iter()
            .find(|(n, _, _)| *n == *name)
            .map(|(_, w, h)| (format!("{w}"), format!("{h}")))
            .unwrap_or_else(|| ("1".into(), "1".into()));
        for (n, v) in [
            ("PinX", "1"),
            ("PinY", "1"),
            ("Width", w.as_str()),
            ("Height", h.as_str()),
        ] {
            sheet.set_cell(n, Cell::value(v));
        }
        let line = |t: &str, ix: i64, x: &str, y: &str| Row {
            t: Some(t.into()),
            ix,
            n: None,
            attrs: vec![("T".into(), t.into()), ("IX".into(), ix.to_string())],
            cells: vec![("X".into(), Cell::value(x)), ("Y".into(), Cell::value(y))],
        };
        sheet.children.push(SheetChild::Section(Section {
            name: "Geometry".into(),
            ix: 0,
            attrs: vec![("N".into(), "Geometry".into()), ("IX".into(), "0".into())],
            cells: vec![],
            rows: vec![
                line("MoveTo", 1, "0", "0"),
                line("LineTo", 2, "1", "0"),
                line("LineTo", 3, "1", "1"),
                line("LineTo", 4, "0", "1"),
                line("LineTo", 5, "0", "0"),
            ],
        }));
        if !conn.is_empty() {
            let fmt = |v: f64| format!("{v}");
            sheet.children.push(SheetChild::Section(Section {
                name: "Connection".into(),
                ix: 0,
                attrs: vec![("N".into(), "Connection".into()), ("IX".into(), "0".into())],
                cells: vec![],
                rows: conn
                    .iter()
                    .map(|(ix, x, y)| Row {
                        t: None,
                        ix: *ix,
                        n: None,
                        attrs: vec![("IX".into(), ix.to_string())],
                        cells: vec![
                            ("X".into(), Cell::value(fmt(*x))),
                            ("Y".into(), Cell::value(fmt(*y))),
                        ],
                    })
                    .collect(),
            }));
        }
        let shape = Shape {
            id: 1,
            type_: Some("Shape".into()),
            line_style: Some(0),
            fill_style: Some(0),
            text_style: Some(0),
            attrs: vec![
                ("ID".into(), "1".into()),
                ("Type".into(), "Shape".into()),
                ("LineStyle".into(), "0".into()),
                ("FillStyle".into(), "0".into()),
                ("TextStyle".into(), "0".into()),
            ],
            sheet,
            ..Shape::default()
        };
        let mut attrs = vec![
            ("ID".into(), id.to_string()),
            ("NameU".into(), name.to_string()),
            ("Name".into(), name.to_string()),
            ("BaseID".into(), format!("{{SYNTH-{stem}-{id}}}")),
        ];
        if *is_hidden {
            attrs.push(("Hidden".into(), "1".into()));
        }
        doc.masters.push(Master {
            id: *id,
            name_u: Some(name.to_string()),
            attrs,
            shapes: vec![shape],
            part: format!("visio/masters/master{}.xml", i + 1),
            contents_attrs: xmlns(),
            ..Master::default()
        });
    }
    let mut page_sheet = Sheet::default();
    page_sheet.set_cell("PageWidth", Cell::value("8.5"));
    page_sheet.set_cell("PageHeight", Cell::value("11"));
    doc.pages.push(Page {
        id: 0,
        name: "Page-1".into(),
        attrs: vec![("ID".into(), "0".into()), ("NameU".into(), "Page-1".into())],
        children: vec![IndexChild::Sheet {
            tag: "PageSheet".into(),
            sheet: page_sheet,
        }],
        part: "visio/pages/page1.xml".into(),
        contents_attrs: xmlns(),
        ..Page::default()
    });
    let path = dir.join(format!("{stem}.vssx"));
    vsdx::write::save(&doc, &path).unwrap();
    path
}

// ---------------------------------------------------------------------------
// Check Spelling (#121): F7 over the page's shape text — the dialog
// flow, one undo per Change, Ignore All, and the custom dictionary.
// ---------------------------------------------------------------------------

fn place_shape_with_text(h: &mut Harness<'_, App>, text: &str) -> i64 {
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(h, from, egui::PointerButton::Primary);
    click_at(h, to, egui::PointerButton::Primary);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    h.state_mut().debug_set_shape_text_for_test(sid, text);
    h.run();
    sid
}

mod align_windows;
mod autoconnect;
mod color_palette;
mod connector_body;
mod connectors;
mod context_menus;
mod data_flow;
mod data_selector;
mod dialogs_data;
mod drag_resize_text;
mod external_data;
mod groups_containers;
mod link_data;
mod open_zoom;
mod options_theme;
mod pages_media;
mod pane_snapshots;
mod panels_find_replace;
mod snap_guides;
mod stencil_pane;
mod text_format;
