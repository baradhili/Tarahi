//! Shared integration-test fixtures (#97 section 4 dedup): the
//! many-shape .vsdx builder that raster_async and render_perf carried
//! as byte-identical copies (modulo comments and a filename prefix —
//! each suite writes into its own tempdir, so one filename serves),
//! and the shell .vsdx builder (#184 keytips shares shell.rs's).
// Every test binary compiles this module on its own and uses a
// different subset — dead-code is structural, not drift.
#![allow(dead_code)]

use sha2::Digest as _;
use std::sync::OnceLock;

/// Build a kittest [`egui_kittest::Harness`] the way every suite in
/// this crate does, but on ONE process-wide wgpu instance/device
/// instead of a fresh one per harness (chains ending in `build_ui`;
/// see [`kittest_harness_state`] for the `build_ui_state` form).
///
/// Each default harness lazily creates its own wgpu instance, adapter,
/// and device at first render; libtest then runs a binary's tests in
/// parallel, so a suite with several rendering tests brings up several
/// concurrent software-Vulkan (lavapipe) devices in one process. That
/// is the crash class behind the hosted-runner SIGSEGV flakes CI has
/// retried since PR #299 — and on the Ubuntu 26.04 runner image
/// (Mesa 26.2.4) it became near-deterministic: every `test (ubuntu)`
/// attempt since 2026-12-05 died mid-binary with signal 11 (PR #466
/// and main alike, different binaries, no libtest summary). One shared
/// device — the multi-window pattern eframe itself uses — removes the
/// per-test instance churn entirely; each harness still gets its own
/// CPU-side renderer on that device.
pub fn kittest_harness() -> egui_kittest::HarnessBuilder {
    harness_builder(egui_kittest::Harness::builder())
}

/// [`kittest_harness`] for chains that end in `build_ui_state`: the
/// state type parameter must come from the call site (it is inferred
/// from the state argument, exactly as with `Harness::builder()`).
pub fn kittest_harness_state<State>() -> egui_kittest::HarnessBuilder<State> {
    harness_builder(egui_kittest::Harness::<State>::builder())
}

fn harness_builder<State>(
    builder: egui_kittest::HarnessBuilder<State>,
) -> egui_kittest::HarnessBuilder<State> {
    // Fully lazy: nothing GPU-touching runs until a test actually
    // renders, exactly like the default LazyRenderer this replaces.
    builder.renderer(egui_kittest::LazyRenderer::new(|| {
        egui_kittest::wgpu::WgpuTestRenderer::from_setup(harness_wgpu_setup())
    }))
}

/// The wgpu setup every harness renders on: one shared
/// instance/adapter/device/queue per process on the thread-safe
/// native backends (Vulkan/Metal/DX12), or kittest's per-harness
/// default when no such adapter answered (a GL-only machine — GL
/// contexts are not safely concurrent in wgpu, and separate
/// per-harness contexts are exactly the pre-sharing behavior that
/// worked there).
fn harness_wgpu_setup() -> egui_wgpu::WgpuSetup {
    static SHARED: OnceLock<Option<egui_wgpu::WgpuSetupExisting>> = OnceLock::new();
    match SHARED
        .get_or_init(|| {
            // kittest's default setup — CPU-preferring adapter
            // selection, headless, no display handle — narrowed to
            // PRIMARY backends. GL must stay out of the shared
            // instance: egui_wgpu re-enumerates `Backends::all()` per
            // RenderState, and on an instance that carries GL that
            // churns EGL contexts per harness — concurrent
            // eglMakeCurrent on one instance is the race observed
            // locally. An instance built without GL never enumerates
            // GL adapters, so sharing stays Vulkan/Metal/DX12-only.
            let mut setup = egui_kittest::wgpu::default_wgpu_setup();
            if let egui_wgpu::WgpuSetup::CreateNew(create) = &mut setup {
                create.instance_descriptor.backends &= egui_wgpu::wgpu::Backends::PRIMARY;
            }
            // RenderState::create runs the CreateNew path once; its
            // throwaway renderer is dropped unused and only the four
            // Arc-backed GPU handles survive in the shared setup.
            try_create_render_state(setup).map(|state| egui_wgpu::WgpuSetupExisting {
                instance: state.instance.clone(),
                adapter: state.adapter.clone(),
                device: state.device.clone(),
                queue: state.queue.clone(),
            })
        })
        .clone()
    {
        Some(existing) => egui_wgpu::WgpuSetup::Existing(existing),
        None => egui_kittest::wgpu::default_wgpu_setup(),
    }
}

/// kittest's `create_render_state` without the panic: `None` when no
/// adapter answered for the setup's backends (the GL-only fallback
/// signal).
fn try_create_render_state(setup: egui_wgpu::WgpuSetup) -> Option<egui_wgpu::RenderState> {
    let instance = pollster::block_on(setup.new_instance());
    pollster::block_on(egui_wgpu::RenderState::create(
        &egui_wgpu::WgpuConfiguration {
            wgpu_setup: setup,
            ..Default::default()
        },
        &instance,
        None,
        egui_wgpu::RendererOptions::PREDICTABLE,
    ))
    .ok()
}
/// A synthetic document: `n_shapes` text-bearing rectangles on a grid
/// (shape 1 sits at the page center so a center click selects it) and
/// `n_masters` stencil masters, packaged as a minimal .vsdx.
pub fn many_shape_fixture(
    dir: &std::path::Path,
    n_shapes: usize,
    n_masters: usize,
) -> std::path::PathBuf {
    many_shape_fixture_lw(dir, n_shapes, n_masters, None)
}

/// [`many_shape_fixture`] with an explicit per-shape LineWeight (#355
/// perf gates): `None` keeps the style sheet's 1/96-in default — a
/// hairline below every canvas stroke floor, the device-DEPENDENT
/// case whose layers re-serialize at a half-octave crossing; a weight
/// above every floor the gates' zooms reach (0.04 in) makes every
/// layer device-INDEPENDENT, so the parse-once reuse gates measure
/// bucket changes alone.
pub fn many_shape_fixture_lw(
    dir: &std::path::Path,
    n_shapes: usize,
    n_masters: usize,
    line_weight_in: Option<f64>,
) -> std::path::PathBuf {
    let rect = |id: usize, pin_x: f64, pin_y: f64, w: f64, h: f64, text: &str| {
        let (lw, lh) = (w / 2.0, h / 2.0);
        let weight = line_weight_in
            .map(|lw| format!("<Cell N='LineWeight' V='{lw}'/>"))
            .unwrap_or_default();
        format!(
            "<Shape ID='{id}' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>\n\
<Cell N='PinX' V='{pin_x}'/><Cell N='PinY' V='{pin_y}'/>\n\
<Cell N='Width' V='{w}'/><Cell N='Height' V='{h}'/>\n\
<Cell N='LocPinX' V='{lw}'/><Cell N='LocPinY' V='{lh}'/>{weight}\n\
<Section N='Geometry' IX='0'>\n\
<Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>\n\
<Row T='LineTo' IX='2'><Cell N='X' V='{w}'/><Cell N='Y' V='0'/></Row>\n\
<Row T='LineTo' IX='3'><Cell N='X' V='{w}'/><Cell N='Y' V='{h}'/></Row>\n\
<Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='{h}'/></Row>\n\
<Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>\n\
</Section>\n\
<Text>{text}</Text>\n\
</Shape>\n"
        )
    };

    // Shape 1 at the page center (a fat click target); the rest on a
    // 20-column grid filling the 8.5×11 page.
    let mut shapes = String::new();
    shapes.push_str(&rect(1, 4.25, 5.5, 2.0, 1.0, "center"));
    let (cols, cw, ch) = (20usize, 0.4, 0.107);
    for i in 1..n_shapes {
        let (row, col) = (i / cols, i % cols);
        shapes.push_str(&rect(
            i + 1,
            0.25 + col as f64 * cw + cw / 2.0,
            10.7 - row as f64 * ch - ch / 2.0,
            0.3,
            0.08,
            &format!("S{i}"),
        ));
    }

    let document = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets><StyleSheet ID='0' NameU='No Style'>
  <Cell N='LineWeight' V='0.01041666666666667'/><Cell N='LineColor' V='0'/>
  <Cell N='FillForegnd' V='1'/><Cell N='FillPattern' V='1'/>
</StyleSheet></StyleSheets>
</VisioDocument>"#;
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Bench'><PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/><Cell N='PageHeight' V='11'/>
</PageSheet><Rel r:id='rId1'/></Page>
</Pages>"#;
    let page1 = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
{shapes}</Shapes>
</PageContents>"#
    );
    let master_entries: String = (0..n_masters)
        .map(|i| {
            format!(
                "<Master ID='{}' NameU='B{i}'><PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>\
<Cell N='PageHeight' V='1'/></PageSheet><Rel r:id='rId{}'/></Master>\n",
                i + 1,
                i + 1
            )
        })
        .collect();
    let masters = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
{master_entries}</Masters>"#
    );
    // One shared geometry for every master body; ids inside a master
    // part are master-local, so a single template serves them all.
    let master_body = |i: usize| {
        format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<MasterContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>{}</Shapes>
</MasterContents>"#,
            rect(i, 0.5, 0.5, 0.8, 0.6, &format!("M{i}"))
        )
    };
    let master_rels: String = (0..n_masters)
        .map(|i| {
            format!(
                "<Relationship Id='rId{}' Type='http://schemas.microsoft.com/visio/2010/relationships/master' Target='master{}.xml'/>",
                i + 1,
                i + 1
            )
        })
        .collect();
    let master_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{master_rels}</Relationships>"#
    );
    let master_overrides: String = (0..n_masters)
        .map(|i| {
            format!(
                "<Override PartName=\"/visio/masters/master{}.xml\" ContentType=\"application/vnd.ms-visio.master+xml\"/>\n",
                i + 1
            )
        })
        .collect();
    let content_types = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/>
{master_overrides}</Types>"#
    );
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let page_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#;

    let path = dir.join(format!("bench-{n_shapes}.vsdx"));
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    let mut parts: Vec<(String, String)> = vec![
        ("[Content_Types].xml".into(), content_types),
        ("_rels/.rels".into(), root_rels.into()),
        ("visio/document.xml".into(), document.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), pages.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), page_rels.into()),
        ("visio/pages/page1.xml".into(), page1),
        ("visio/masters/masters.xml".into(), masters),
        ("visio/masters/_rels/masters.xml.rels".into(), master_rels),
    ];
    for i in 0..n_masters {
        parts.push((
            format!("visio/masters/master{}.xml", i + 1),
            master_body(i + 1),
        ));
    }
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        std::io::Write::write_all(&mut w, data.as_bytes()).unwrap();
    }
    w.finish().unwrap();
    path
}

// --- render-perf harness helpers (#89; shared with the #221
// wall-clock budget twin `tests/perf_budget.rs` since it drives the
// same scenarios) ---

/// Mount an [`dc_ui::app::App`] the way the perf benches do: sync
/// rasters (fonts NOT pinned — the benches measure the production
/// font path): stage attribution stays deterministic, and
/// `idle_frames_skip_the_page_pipeline` never depends on worker
/// timing (#92).
pub fn mount(app: dc_ui::app::App) -> egui_kittest::Harness<'static, dc_ui::app::App> {
    dc_ui::svgimg::force_sync_raster_for_tests();
    kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut dc_ui::app::App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        )
}

/// Press the primary button at `pos` (arms a drag / selects).
pub fn press(h: &mut egui_kittest::Harness<'_, dc_ui::app::App>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
}

/// Release the primary button at `pos` and pump the commit frame.
pub fn release(h: &mut egui_kittest::Harness<'_, dc_ui::app::App>, pos: egui::Pos2) {
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
}

/// Pump frames until the whole render pipeline goes quiet — six
/// consecutive frames with zero work on ANY stage (page fills and
/// re-buckets, thumbnails, icons; only the always-incrementing frame
/// counter is ignored). A fixed frame count cannot serve as the
/// warm-up: under the sync seam the per-frame post cap does not
/// apply, but kittest's run() drains repaint requests into a varying
/// number of draws, and at n=2000 the first-fill wave outlasts any
/// small count. Six, not two, because of the #124 item 6.2 settle
/// gate: a deferred re-bucket fires on the third stable frame, so a
/// shorter quiet streak can exit while it is still pending. And the
/// check spans every stage because page-quiet frames can still carry
/// stencil-thumbnail landings whose layout shifts re-fit the zoom —
/// a late fit nudge re-buckets the page and would bleed into the
/// measured window.
pub fn pump_settled(h: &mut egui_kittest::Harness<'_, dc_ui::app::App>) {
    const QUIET_FRAMES: usize = 6;
    let mut quiet = 0;
    let mut frames = 0;
    while quiet < QUIET_FRAMES {
        let before = dc_ui::perf::snapshot();
        h.run();
        frames += 1;
        let d = dc_ui::perf::diff(&before, &dc_ui::perf::snapshot());
        let busy = d.iter().any(|s| s.stage != "frame" && s.count > 0);
        quiet = if busy { 0 } else { quiet + 1 };
        assert!(
            frames < 400,
            "the fill/settle never went quiet ({frames} frames)"
        );
    }
}

// --- wall-clock perf-harness helpers (#221/#593; shared by the
// perf_budget and raster_async suites) ---

/// Read a numeric env override, or take the default; a value that
/// does not parse fails loudly rather than silently defaulting.
pub fn env_or<T: std::str::FromStr>(name: &str, default: T) -> T {
    match std::env::var(name) {
        Ok(raw) => raw
            .parse()
            .unwrap_or_else(|_| panic!("{name}={raw:?} does not parse")),
        Err(_) => default,
    }
}

/// The document a #593 scale scenario measures: the `DC_PERF_DOC`
/// drawing when the env points at one — the real network drawings
/// behind #593's numbers are unshareable, so the harness measures
/// them by path, never as a committed fixture — else the many-shape
/// synthetic page at `default_n` shapes (a dense real-size stand-in).
/// Returns the scenario-name label and the path. The label carries a
/// content fingerprint (8 hex of the file's SHA-256), not just the
/// file stem: baseline comparison matches by scenario name alone, so
/// two different drawings that happen to share a stem must not land
/// on one label — a baseline recorded over one document never
/// silently budgets another.
pub fn perf_doc(dir: &std::path::Path, default_n: usize) -> (String, std::path::PathBuf) {
    match std::env::var("DC_PERF_DOC") {
        Ok(raw) => {
            let path = std::path::PathBuf::from(&raw);
            assert!(
                path.is_file(),
                "DC_PERF_DOC={raw:?} is not a readable file — refusing to measure a missing document"
            );
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|e| panic!("DC_PERF_DOC={raw:?} does not read: {e}"));
            let digest: String = sha2::Sha256::digest(&bytes)
                .iter()
                .take(4)
                .map(|b| format!("{b:02x}"))
                .collect();
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("doc");
            (format!("{stem}-{digest}"), path)
        }
        Err(_) => {
            let path = many_shape_fixture(dir, default_n, 4);
            (format!("n{default_n}"), path)
        }
    }
}

// The shell fixture (#184 keytests share it with shell.rs): a one-page
// (or N-page) synthetic .vsdx with one text rectangle and one master.
pub fn shell_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    shell_fixture_pages(dir, &["Page-1"])
}

/// #32 W2.8: a one-page, one-shape package carrying ONE embedded
/// recordset, authored the way `dc data import -o` authors one (W2.2):
/// `rows` rows keyed by `Step_ID` (`100`, `200`, … — the first row's
/// Owner is "Draft", the rest are blank). Returns (package, the
/// source CSV a refresh re-reads).
pub fn recordset_fixture(
    dir: &std::path::Path,
    rows: usize,
) -> (std::path::PathBuf, std::path::PathBuf) {
    use vsdx::model::*;

    let mut csv = String::from("Step_ID,Owner\n");
    for i in 0..rows {
        let owner = if i == 0 { "Draft" } else { "" };
        csv.push_str(&format!("{},{}\n", 100 * (i as i64 + 1), owner));
    }
    let csv_path = dir.join("steps.csv");
    std::fs::write(&csv_path, &csv).unwrap();

    // A minimal one-page, one-shape base package.
    let mut doc = Document::default();
    let mut page_sheet = Sheet::default();
    page_sheet.set_cell("PageWidth", Cell::value("8.5"));
    page_sheet.set_cell("PageHeight", Cell::value("11"));
    let mut shape = Shape {
        id: 1,
        type_: Some("Shape".into()),
        ..Shape::default()
    };
    shape.sheet.set_cell("PinX", Cell::value("4.25"));
    shape.sheet.set_cell("PinY", Cell::value("5.5"));
    shape.sheet.set_cell("Width", Cell::value("2"));
    shape.sheet.set_cell("Height", Cell::value("1"));
    doc.pages.push(Page {
        id: 0,
        name: "Page-1".into(),
        attrs: vec![("ID".into(), "0".into()), ("NameU".into(), "Page-1".into())],
        children: vec![IndexChild::Sheet {
            tag: "PageSheet".into(),
            sheet: page_sheet,
        }],
        shapes: vec![shape],
        part: "visio/pages/page1.xml".into(),
        contents_attrs: vec![(
            "xmlns".to_string(),
            "http://schemas.microsoft.com/office/visio/2012/main".to_string(),
        )],
        ..Page::default()
    });
    let base = dir.join("base.vsdx");
    vsdx::write::save(&doc, &base).unwrap();

    let mut ed = dc_core::Editor::open(&base).unwrap();
    let rs = dc_data::from_csv(&csv_path).unwrap();
    let authored = dc_data::author(&rs, Some("Step_ID"), "2026-12-20T00:00:00").unwrap();
    ed.doc.authored_data = Some(vsdx::AuthoredDataParts {
        recordsets_xml: authored.recordsets_xml,
        cache_xml: authored.cache_xml,
    });
    let package = dir.join("recordset.vsdx");
    ed.save_as(&package).unwrap();
    (package, csv_path)
}

/// #604 W2.9b/c: the link fixtures' base — `rows` shapes whose
/// `Prop.Step_ID` values key the recordset's rows (100, 200, …), plus
/// ONE unmatched shape (999) for the report tests, with the same
/// recordset embedded as [`recordset_fixture`]. Returns the package
/// and its re-readable CSV.
pub fn autolink_fixture(
    dir: &std::path::Path,
    rows: usize,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let mut csv = String::from("Step_ID,Owner\n");
    for i in 0..rows {
        let owner = if i == 0 { "Draft" } else { "" };
        csv.push_str(&format!("{},{}\n", 100 * (i as i64 + 1), owner));
    }
    let csv_path = dir.join("steps.csv");
    std::fs::write(&csv_path, &csv).unwrap();

    // The keyed shapes: rows many keyed 100, 200, … plus the one
    // unmatched "999" (a Step_ID no row keys).
    let keys: Vec<String> = (0..rows)
        .map(|i| (100 * (i as i64 + 1)).to_string())
        .chain([String::from("999")])
        .collect();
    let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    let base = keyed_shapes_package(dir, "autolink-base", &key_refs);

    let mut ed = dc_core::Editor::open(&base).unwrap();
    let rs = dc_data::from_csv(&csv_path).unwrap();
    let authored = dc_data::author(&rs, Some("Step_ID"), "2026-12-20T00:00:00").unwrap();
    ed.doc.authored_data = Some(vsdx::AuthoredDataParts {
        recordsets_xml: authored.recordsets_xml,
        cache_xml: authored.cache_xml,
    });
    let package = dir.join("autolink.vsdx");
    ed.save_as(&package).unwrap();
    (package, csv_path)
}

/// A one-page package of keyed shapes with NO recordset — Quick
/// Import's landing document (#604 W2.9e's start).
pub fn keyed_shapes_package(
    dir: &std::path::Path,
    name: &str,
    keys: &[&str],
) -> std::path::PathBuf {
    use vsdx::model::*;
    let mut doc = Document::default();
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
        shapes: keys
            .iter()
            .enumerate()
            .map(|(i, k)| keyed_shape(i as i64 + 1, k))
            .collect(),
        part: "visio/pages/page1.xml".into(),
        contents_attrs: vec![(
            "xmlns".to_string(),
            "http://schemas.microsoft.com/office/visio/2012/main".to_string(),
        )],
        ..Page::default()
    });
    let path = dir.join(format!("{name}.vsdx"));
    vsdx::write::save(&doc, &path).unwrap();
    path
}

/// One shape carrying `Prop.Step_ID = key` (the W2.9b/c match field).
fn keyed_shape(id: i64, key: &str) -> vsdx::model::Shape {
    use vsdx::model::*;
    let mut shape = Shape {
        id,
        type_: Some("Shape".into()),
        ..Shape::default()
    };
    shape.sheet.set_cell("PinX", Cell::value("2"));
    shape.sheet.set_cell("PinY", Cell::value("8"));
    shape.sheet.set_cell("Width", Cell::value("1"));
    shape.sheet.set_cell("Height", Cell::value("1"));
    shape
        .sheet
        .children
        .push(vsdx::model::SheetChild::Section(Section {
            name: "Prop".into(),
            ix: 0,
            attrs: Vec::new(),
            cells: Vec::new(),
            rows: vec![Row {
                t: None,
                ix: 0,
                n: Some("Step_ID".into()),
                attrs: Vec::new(),
                cells: vec![("Value".into(), Cell::value(key))],
            }],
        }));
    shape
}

/// GitHub #263: the reporter's repro shape — a minimal hand-authored
/// package with ONE master and an EMPTY Pages index (no page parts,
/// no page rels). Saves under the caller's filename, so the same
/// bytes serve as the `.vssx` stencil and the `.vsdx` document twin.
/// Every entry parses; the pages list is simply empty — exactly the
/// package that used to panic the first frame at `pages[0]`.
pub fn no_pages_package(dir: &std::path::Path, file_name: &str) -> std::path::PathBuf {
    let document = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets><StyleSheet ID='0' NameU='No Style'>
  <Cell N='LineWeight' V='0.01041666666666667'/><Cell N='LineColor' V='0'/>
  <Cell N='FillForegnd' V='1'/><Cell N='FillPattern' V='1'/>
</StyleSheet></StyleSheets>
</VisioDocument>"#;
    // Zero <Page> entries — the parse still succeeds (the index part
    // itself must exist; the reader requires the pages relationship).
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
</Pages>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Box'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'><Cell N='PageHeight' V='1'/></PageSheet>
<Rel r:id='rId1'/>
</Master>
</Masters>"#;
    let master1 = r#"<?xml version="1.0" encoding="utf-8"?>
<MasterContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='0.5'/><Cell N='PinY' V='0.5'/>
  <Cell N='Width' V='0.8'/><Cell N='Height' V='0.6'/>
  <Cell N='LocPinX' V='0.4'/><Cell N='LocPinY' V='0.3'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='0.8'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='0.8'/><Cell N='Y' V='0.6'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='0.6'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
</Shape>
</Shapes>
</MasterContents>"#;
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/>
<Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/>
</Types>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;
    let master_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
</Relationships>"#;

    let path = dir.join(file_name);
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    let parts: Vec<(String, String)> = vec![
        ("[Content_Types].xml".into(), content_types.into()),
        ("_rels/.rels".into(), root_rels.into()),
        ("visio/document.xml".into(), document.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), pages.into()),
        ("visio/masters/masters.xml".into(), masters.into()),
        (
            "visio/masters/_rels/masters.xml.rels".into(),
            master_rels.into(),
        ),
        ("visio/masters/master1.xml".into(), master1.into()),
    ];
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        std::io::Write::write_all(&mut w, data.as_bytes()).unwrap();
    }
    w.finish().unwrap();
    path
}

/// The shell fixture with N named pages (#54): identical page bodies,
/// sequential rIds and parts, all through the same zip layout.
pub fn shell_fixture_pages(dir: &std::path::Path, names: &[&str]) -> std::path::PathBuf {
    shell_fixture_pages_bodies(dir, names, None)
}

/// The #130 Slide Show fixture: `shell_fixture_pages` with a custom
/// FIRST page — shape 1 (page center) carries a SubAddress GOTOPAGE
/// hyperlink to the LAST page; shape 2 (lower left) carries an
/// address-only URL row. The remaining pages keep the plain body.
pub fn shell_fixture_pages_hyperlink(dir: &std::path::Path, names: &[&str]) -> std::path::PathBuf {
    let shape = |id: usize, pin_x: f64, pin_y: f64, link: &str| {
        format!(
            "<Shape ID='{id}' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>\n\
<Cell N='PinX' V='{pin_x}'/><Cell N='PinY' V='{pin_y}'/>\n\
<Cell N='Width' V='2'/><Cell N='Height' V='1'/>\n\
<Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>\n\
<Section N='Geometry' IX='0'>\n\
<Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>\n\
<Row T='LineTo' IX='2'><Cell N='X' V='2'/><Cell N='Y' V='0'/></Row>\n\
<Row T='LineTo' IX='3'><Cell N='X' V='2'/><Cell N='Y' V='1'/></Row>\n\
<Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='1'/></Row>\n\
<Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>\n\
</Section>\n\
<Text>shape {id}</Text>\n\
{link}</Shape>\n"
        )
    };
    let link = |addr: &str, sub: &str| {
        format!(
            "<Section N='Hyperlink' IX='0'>\n\
<Row IX='1'><Cell N='Address' V='{addr}'/><Cell N='SubAddress' V='{sub}'/></Row>\n\
</Section>\n"
        )
    };
    let last = names.last().copied().unwrap_or("Page-1");
    let page1 = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>\n\
<Shapes>\n{}{}\n</Shapes>\n\
</PageContents>\n",
        shape(1, 4.25, 8.0, &link("", last)),
        shape(2, 2.0, 2.0, &link("https://example.com/elsewhere", "")),
    );
    shell_fixture_pages_bodies(dir, names, Some(page1))
}

/// The `shell_fixture_pages` package with an optional custom FIRST
/// page body (the #130 hyperlink fixture's seam).
fn shell_fixture_pages_bodies(
    dir: &std::path::Path,
    names: &[&str],
    first_page: Option<String>,
) -> std::path::PathBuf {
    let document = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets><StyleSheet ID='0' NameU='No Style'>
  <Cell N='LineWeight' V='0.01041666666666667'/><Cell N='LineColor' V='0'/>
  <Cell N='FillForegnd' V='1'/><Cell N='FillPattern' V='1'/>
</StyleSheet></StyleSheets>
</VisioDocument>"#;
    let entries: String = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            format!(
                "<Page ID='{i}' NameU='{name}' Name='{name}'>\n\
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>\n  \
<Cell N='PageWidth' V='8.5'/><Cell N='PageHeight' V='11'/>\n\
</PageSheet>\n\
<Rel r:id='rId{}'/>\n\
</Page>\n",
                i + 1
            )
        })
        .collect();
    let pages = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
{entries}</Pages>"#
    );
    let page1 = r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='4.25'/><Cell N='PinY' V='8'/>
  <Cell N='Width' V='2'/><Cell N='Height' V='1'/>
  <Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='2'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='2'/><Cell N='Y' V='1'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='1'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
  <Text>hello visio</Text>
</Shape>
</Shapes>
</PageContents>"#;
    let masters = r#"<?xml version="1.0" encoding="utf-8"?>
<Masters xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Master ID='7' NameU='Box'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'><Cell N='PageHeight' V='1'/></PageSheet>
<Rel r:id='rId1'/>
</Master>
</Masters>"#;
    let master1 = r#"<?xml version="1.0" encoding="utf-8"?>
<MasterContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PinX' V='0.5'/><Cell N='PinY' V='0.5'/>
  <Cell N='Width' V='0.8'/><Cell N='Height' V='0.6'/>
  <Cell N='LocPinX' V='0.4'/><Cell N='LocPinY' V='0.3'/>
  <Section N='Geometry' IX='0'>
    <Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='2'><Cell N='X' V='0.8'/><Cell N='Y' V='0'/></Row>
    <Row T='LineTo' IX='3'><Cell N='X' V='0.8'/><Cell N='Y' V='0.6'/></Row>
    <Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='0.6'/></Row>
    <Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
  </Section>
</Shape>
</Shapes>
</MasterContents>"#;
    let page_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
{}</Relationships>"#,
        names
            .iter()
            .enumerate()
            .map(|(i, _)| format!(
                "<Relationship Id='rId{}' Type='http://schemas.microsoft.com/visio/2010/relationships/page' Target='page{}.xml'/>",
                i + 1,
                i + 1
            ))
            .collect::<String>()
    );
    let master_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/master" Target="master1.xml"/>
</Relationships>"#;
    let page_overrides: String = names
        .iter()
        .enumerate()
        .map(|(i, _)| {
            format!(
                "<Override PartName=\"/visio/pages/page{}.xml\" ContentType=\"application/vnd.ms-visio.pages+xml\"/>\n",
                i + 1
            )
        })
        .collect();
    let content_types = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
{page_overrides}<Override PartName="/visio/masters/masters.xml" ContentType="application/vnd.ms-visio.masters+xml"/>
<Override PartName="/visio/masters/master1.xml" ContentType="application/vnd.ms-visio.master+xml"/>
</Types>"#
    );
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
<Relationship Id="rId2" Type="http://schemas.microsoft.com/visio/2010/relationships/masters" Target="masters/masters.xml"/>
</Relationships>"#;

    let path = dir.join("shell.vsdx");
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    let mut parts: Vec<(String, String)> = [
        ("[Content_Types].xml".to_string(), content_types),
        ("_rels/.rels".to_string(), root_rels.to_string()),
        ("visio/document.xml".to_string(), document.to_string()),
        (
            "visio/_rels/document.xml.rels".to_string(),
            doc_rels.to_string(),
        ),
        ("visio/pages/pages.xml".to_string(), pages),
        ("visio/pages/_rels/pages.xml.rels".to_string(), page_rels),
        ("visio/masters/masters.xml".to_string(), masters.to_string()),
        (
            "visio/masters/_rels/masters.xml.rels".to_string(),
            master_rels.to_string(),
        ),
        ("visio/masters/master1.xml".to_string(), master1.to_string()),
    ]
    .into_iter()
    .collect();
    for i in 0..names.len() {
        let body = match (&first_page, i) {
            (Some(custom), 0) => custom.clone(),
            _ => page1.to_string(),
        };
        parts.insert(6 + i, (format!("visio/pages/page{}.xml", i + 1), body));
    }
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        std::io::Write::write_all(&mut w, data.as_bytes()).unwrap();
    }
    w.finish().unwrap();
    path
}

/// Strip the zero-width bidi isolation marks fluent wraps interpolated
/// values in (#257 item 3, `build.rs`): the marks render nothing but
/// sit inside status strings, so string assertions compare against the
/// stripped form.
pub fn strip_bidi(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '\u{2066}'..='\u{2069}'))
        .collect()
}

/// The #433 tombstone fixture (round 2 review): one page, one shape
/// whose sheet carries a DELETED canonical `Property.Owner` (with a
/// stale cached Value) beside a LIVE legacy `Prop.Owner` — the
/// canonical tombstone must claim the name and suppress the legacy
/// row everywhere (dialog, fields) — plus a live canonical `Title`
/// row proving live canonical rows still display.
pub fn shape_data_tombstone_package(dir: &std::path::Path) -> std::path::PathBuf {
    let shape = r#"<Shape ID='1' Type='Shape' LineStyle='0' FillStyle='0' TextStyle='0'>
<Cell N='PinX' V='4.25'/><Cell N='PinY' V='8'/>
<Cell N='Width' V='2'/><Cell N='Height' V='1'/>
<Cell N='LocPinX' V='1'/><Cell N='LocPinY' V='0.5'/>
<Section N='Geometry' IX='0'>
<Row T='MoveTo' IX='1'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
<Row T='LineTo' IX='2'><Cell N='X' V='2'/><Cell N='Y' V='0'/></Row>
<Row T='LineTo' IX='3'><Cell N='X' V='2'/><Cell N='Y' V='1'/></Row>
<Row T='LineTo' IX='4'><Cell N='X' V='0'/><Cell N='Y' V='1'/></Row>
<Row T='LineTo' IX='5'><Cell N='X' V='0'/><Cell N='Y' V='0'/></Row>
</Section>
<Section N='Property' IX='0'>
<Row N='Owner' Del='1'><Cell N='Value' V='removed'/></Row>
<Row N='Title'><Cell N='Value' V='live title'/></Row>
</Section>
<Section N='Prop' IX='0'>
<Row N='Owner'><Cell N='Value' V='legacy-live'/></Row>
</Section>
<Text>shape 1</Text>
</Shape>"#;
    let page1 = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<PageContents xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Shapes>
{shape}</Shapes>
</PageContents>"#
    );
    let document = r#"<?xml version="1.0" encoding="utf-8"?>
<VisioDocument xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<StyleSheets><StyleSheet ID='0' NameU='No Style'>
  <Cell N='LineWeight' V='0.01041666666666667'/><Cell N='LineColor' V='0'/>
  <Cell N='FillForegnd' V='1'/><Cell N='FillPattern' V='1'/>
</StyleSheet></StyleSheets>
</VisioDocument>"#;
    let pages = r#"<?xml version="1.0" encoding="utf-8"?>
<Pages xmlns='http://schemas.microsoft.com/office/visio/2012/main' xmlns:r='http://schemas.openxmlformats.org/officeDocument/2006/relationships'>
<Page ID='0' NameU='Page-1' Name='Page-1'>
<PageSheet LineStyle='0' FillStyle='0' TextStyle='0'>
  <Cell N='PageWidth' V='8.5'/><Cell N='PageHeight' V='11'/>
</PageSheet>
<Rel r:id='rId1'/>
</Page>
</Pages>"#;
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/visio/document.xml" ContentType="application/vnd.ms-visio.drawing.main+xml"/>
<Override PartName="/visio/pages/pages.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
<Override PartName="/visio/pages/page1.xml" ContentType="application/vnd.ms-visio.pages+xml"/>
</Types>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/document" Target="visio/document.xml"/>
</Relationships>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/pages" Target="pages/pages.xml"/>
</Relationships>"#;
    let page_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.microsoft.com/visio/2010/relationships/page" Target="page1.xml"/>
</Relationships>"#;

    let path = dir.join("tombstone.vsdx");
    let file = std::fs::File::create(&path).unwrap();
    let mut w = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    let parts: Vec<(String, String)> = vec![
        ("[Content_Types].xml".into(), content_types.into()),
        ("_rels/.rels".into(), root_rels.into()),
        ("visio/document.xml".into(), document.into()),
        ("visio/_rels/document.xml.rels".into(), doc_rels.into()),
        ("visio/pages/pages.xml".into(), pages.into()),
        ("visio/pages/_rels/pages.xml.rels".into(), page_rels.into()),
        ("visio/pages/page1.xml".into(), page1),
    ];
    for (name, data) in &parts {
        w.start_file(name.as_str(), opts).unwrap();
        std::io::Write::write_all(&mut w, data.as_bytes()).unwrap();
    }
    w.finish().unwrap();
    path
}
