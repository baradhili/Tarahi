//! #111 — the New-from-template gallery: the curated category index,
//! the My Shapes template cache (disk-first), the user's own
//! templates, the uncached-click degradation, and the New-from-
//! template landing (an untitled copy, not an open). All offline: a
//! planted synthetic `.vstx` stands in for the CDN download, and the
//! no-dir case exercises the graceful failure without any network.

mod common;

use std::time::{Duration, Instant};

use dc_ui::app::App;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

/// The backstage-New harness (the interactions suite's builder).
fn new_page_harness(app: App) -> Harness<'static, App> {
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        // A starter's inline load (the sync seam) repaints through
        // landing, repairs, and the first texture — more settle steps
        // than the default 4 (the interactions harness's cap).
        .with_max_steps(30)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        );
    h.run();
    h
}

fn backstage_new() -> App {
    let mut app = App::with_blank();
    app.open_backstage_for_test();
    app.set_backstage_page_for_test("new");
    app
}

/// A synthetic template on disk (our blank writer — no Microsoft
/// content) planted under a temp templates dir.
fn plant_template(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let path = dir.join(name);
    dc_core::Editor::new_blank().save_as(&path).unwrap();
    path
}

/// Click the first node whose label contains `text` (chips and section
/// headings share labels, so every lookup goes through query_all).
fn click_label(h: &mut Harness<'static, App>, text: &str) {
    h.query_all_by_label_contains(text)
        .next()
        .unwrap_or_else(|| panic!("{text} is on the page"))
        .click();
}

fn count_labels(h: &Harness<'static, App>, text: &str) -> usize {
    h.query_all_by_label_contains(text).count()
}

/// Exact-match count — for strings a longer label also contains (the
/// "Built-in templates" heading vs the new-page note that mentions
/// built-in templates in prose).
fn count_exact_labels(h: &Harness<'static, App>, text: &str) -> usize {
    h.query_all_by_label(text).count()
}

/// Pump until the async new-from-template flight lands (the scrim's
/// minimum display is real time — the shell suite's deadline rule).
fn pump_until_landed(h: &mut Harness<'static, App>, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while h.state().debug_tpl_loading_for_test() {
        assert!(Instant::now() < deadline, "{what} never landed");
        h.run();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The gallery shows the Blank card, every category chip, and the
/// catalog's cards grouped under their categories; a chip filters to
/// its category; the search narrows across everything.
#[test]
fn gallery_lists_categories_and_filters() {
    let mut h = new_page_harness(backstage_new());

    // The category chips: All + the ten populated categories.
    for chip in [
        "All",
        "General",
        "Flowcharts",
        "Networks",
        "Floor Plans",
        "Software and Database",
        "Azure",
        "AWS",
        "Schedules",
        "Business",
        "Engineering",
    ] {
        assert!(
            count_labels(&h, chip) > 0,
            "the {chip} chip is on the New page"
        );
    }
    // The cards: the offline blank plus catalog entries from several
    // categories (offline — no dir configured, so every catalog card
    // shows its not-downloaded affordance).
    for card in [
        "Blank drawing",
        "Computer block diagram",
        "Basic flowchart",
        "Basic home network",
        "Floor plan",
        "Basic electrical",
    ] {
        assert!(count_labels(&h, card) > 0, "{card} is listed");
    }

    // The Flowcharts chip narrows to that category.
    click_label(&mut h, "Flowcharts");
    h.run();
    assert_eq!(h.state().debug_tpl_filter(), Some("flowcharts"));
    assert!(
        count_labels(&h, "Basic flowchart") > 0,
        "the filtered category's cards stay"
    );
    assert_eq!(
        count_labels(&h, "Computer block diagram"),
        0,
        "other categories' cards are filtered out"
    );
    assert_eq!(
        count_labels(&h, "Blank drawing"),
        1,
        "the blank card stays available under a filter"
    );

    // Back to All, then the search narrows across categories (the
    // query is planted through the hook — the box has no queryable
    // label to type into).
    click_label(&mut h, "All");
    h.run();
    assert_eq!(h.state().debug_tpl_filter(), None);
    h.state_mut().set_backstage_search_for_test("uml".into());
    h.run();
    assert!(
        count_labels(&h, "Basic UML sequence") > 0,
        "a matching entry is shown"
    );
    assert_eq!(
        count_labels(&h, "Basic home network"),
        0,
        "non-matching entries are hidden"
    );
    // A query matching nothing shows the miss note and hides the
    // catalog cards (the blank card stays — always available).
    h.state_mut().set_backstage_search_for_test("zzqqxy".into());
    h.run();
    assert!(
        count_labels(&h, "No templates match") > 0,
        "the miss note shows"
    );
    assert_eq!(
        count_labels(&h, "Basic flowchart"),
        0,
        "nothing matched, no catalog cards"
    );

    // Under an active CATEGORY filter, a query that only matches
    // OTHER categories still counts as a miss (review round: the note
    // used to be suppressed by the out-of-filter match).
    h.state_mut().set_backstage_search_for_test(String::new());
    h.run();
    click_label(&mut h, "Flowcharts");
    h.run();
    h.state_mut()
        .set_backstage_search_for_test("property".into());
    h.run();
    assert_eq!(
        count_labels(&h, "Property buying flow"),
        0,
        "the General entry is filtered out by the Flowcharts chip"
    );
    assert!(
        count_labels(&h, "No templates match") > 0,
        "the miss note shows under the active filter"
    );
}

/// Clicking an UNCACHED entry with no configured storage (the headless
/// default — no My Shapes) surfaces the status note and starts no
/// download: the offline degradation is graceful, never a hang.
#[test]
fn uncached_click_without_storage_notes_the_error() {
    let mut h = new_page_harness(backstage_new());
    click_label(&mut h, "Basic flowchart");
    h.run();
    assert!(
        h.state()
            .debug_status()
            .contains("No template storage location"),
        "the storage note landed: {}",
        h.state().debug_status()
    );
    assert!(!h.state().debug_tpl_downloading(), "no download started");
    assert!(h.state().debug_doc_open(), "the document is untouched");
}

/// A CACHED catalog entry opens as a NEW UNTITLED drawing: the
/// template's content with no path (Save asks for a name), no MRU
/// entry, and a status note naming the template. The sync seam builds
/// the card's preview from the cached file — our own renderer, not a
/// hotlinked PNG.
#[test]
fn cached_template_opens_untitled_with_preview() {
    let tmp = tempfile::tempdir().unwrap();
    let tpl = plant_template(tmp.path(), "tf11712902.vstx");

    let mut app = backstage_new();
    app.set_templates_dir_for_test(Some(tmp.path().to_path_buf()));
    let mut h = new_page_harness(app);

    // The preview parse ran inline (the sync seam) for the cached file.
    assert!(
        h.state().debug_tpl_preview_ready(&tpl),
        "the cached file's preview rendered"
    );

    // Click the card: the async new-from-template flight lands.
    click_label(&mut h, "Basic flowchart");
    h.run();
    pump_until_landed(&mut h, "the template open");
    assert!(h.state().debug_doc_open(), "a document landed");
    assert_eq!(
        h.state().debug_doc_path(),
        "",
        "the template copy is untitled — the template is never the document's path"
    );
    assert!(
        h.state().debug_status().contains("Basic flowchart"),
        "the status names the source template: {}",
        h.state().debug_status()
    );
    assert!(
        !h.state().debug_dirty(),
        "a fresh template copy is clean until edited (like the blank New)"
    );
    assert!(
        h.state().debug_recent().is_empty(),
        "a template start records no MRU entry"
    );
}

/// A BUILT-IN starter (#111 S4): the embedded section lists with the
/// other cards (no dir, no network — the always-available floor), its
/// preview renders inline from the bytes, and a click lands the same
/// NEW UNTITLED drawing as a cached file — no path, no MRU entry, a
/// status naming the starter.
#[test]
fn starter_click_opens_untitled_with_preview() {
    let mut h = new_page_harness(backstage_new());

    // The section and its cards are listed offline (no dir planted).
    assert!(
        count_labels(&h, "Built-in templates") > 0,
        "the starters section is headed"
    );
    // Exact captions: contains-matching would also hit the catalog's
    // "Simple cross-functional flowchart" card even with the starter
    // missing.
    for card in [
        "Simple flowchart",
        "Basic diagram",
        "Cross-functional flowchart",
        "Simple org chart",
        "Simple block diagram",
        "Simple network",
    ] {
        assert!(count_exact_labels(&h, card) > 0, "{card} is listed");
    }
    // The sync seam built the embedded package's preview inline.
    assert!(
        h.state()
            .debug_tpl_starter_preview_ready("Simple flowchart"),
        "the starter's preview rendered from the embedded bytes"
    );

    // Click: the bytes flight lands as an untitled copy.
    click_label(&mut h, "Simple flowchart");
    h.run();
    pump_until_landed(&mut h, "the starter open");
    assert!(h.state().debug_doc_open(), "a document landed");
    assert_eq!(
        h.state().debug_doc_path(),
        "",
        "the starter copy is untitled — nothing was written to My Shapes"
    );
    assert!(
        h.state().debug_status().contains("Simple flowchart"),
        "the status names the starter: {}",
        h.state().debug_status()
    );
    assert!(
        !h.state().debug_dirty(),
        "a fresh starter copy is clean until edited"
    );
    assert!(
        h.state().debug_recent().is_empty(),
        "a starter start records no MRU entry"
    );
}

/// A catalog download still in flight when a STARTER starts must not
/// replace the starter when it completes: the newer start revokes the
/// older flight's auto-open, the file still caches, and the landing
/// defers with the back-at-the-gallery note (CodeRabbit round).
#[test]
fn a_started_starter_supersedes_an_in_flight_download() {
    let tmp = tempfile::tempdir().unwrap();
    let landed = plant_template(tmp.path(), "tf56636647.vstx");

    let mut app = backstage_new();
    app.set_templates_dir_for_test(Some(tmp.path().to_path_buf()));
    // A synthetic download in flight for a DIFFERENT catalog entry;
    // the test holds its completion.
    let tx = app.debug_set_tpl_download_for_test("Basic flowchart", landed.clone());
    let mut h = new_page_harness(app);
    assert!(h.state().debug_tpl_downloading(), "the flight is pending");

    // The newer decision: a starter starts (and lands).
    click_label(&mut h, "Simple flowchart");
    h.run();
    pump_until_landed(&mut h, "the starter open");
    assert!(
        h.state().debug_status().contains("Simple flowchart"),
        "the starter landed: {}",
        h.state().debug_status()
    );

    // The older download completes: it defers instead of replacing.
    tx.send(Ok(())).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.state().debug_tpl_downloading() {
        assert!(Instant::now() < deadline, "the download never landed");
        h.run();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        h.state().debug_status().contains("Basic flowchart"),
        "the deferred note names the cached entry: {}",
        h.state().debug_status()
    );
    assert!(
        h.state().debug_status().contains("choose it again"),
        "the note defers instead of opening: {}",
        h.state().debug_status()
    );
    assert!(
        !h.state().debug_tpl_loading_for_test(),
        "no second load flight started"
    );
}

/// The starters join the category chips and the search like every
/// other card: a chip keeps its own category's starters and hides the
/// rest, and a query narrows across the section.
#[test]
fn starters_join_the_search_and_category_filter() {
    let mut h = new_page_harness(backstage_new());

    click_label(&mut h, "Flowcharts");
    h.run();
    assert_eq!(h.state().debug_tpl_filter(), Some("flowcharts"));
    assert!(
        count_labels(&h, "Simple flowchart") > 0,
        "the category's starter stays"
    );
    assert!(
        count_labels(&h, "Simple org chart") == 0,
        "other categories' starters are filtered out"
    );

    click_label(&mut h, "All");
    h.run();
    h.state_mut()
        .set_backstage_search_for_test("network".into());
    h.run();
    assert!(
        count_labels(&h, "Simple network") > 0,
        "a matching starter is shown"
    );
    assert_eq!(
        count_labels(&h, "Simple flowchart"),
        0,
        "non-matching starters are hidden"
    );
    // The section heading does not match the query and is not shown
    // while cards are filtered (exact match — the new-page note
    // mentions "Built-in templates" in prose, contains-matching it
    // would always hit).
    assert_eq!(
        count_exact_labels(&h, "Built-in templates"),
        0,
        "the heading itself does not match the query"
    );

    // The CATEGORY matches too, exactly like the catalog sections'
    // cards: searching "business" keeps the Business starter (on web
    // the translated chip is its only localized handle).
    h.state_mut()
        .set_backstage_search_for_test("business".into());
    h.run();
    assert!(
        count_labels(&h, "Simple org chart") > 0,
        "a category-name query finds that category's starter"
    );
}

/// A dirty document gates the template click behind the unsaved-changes
/// prompt; Discard runs the pending template (the new_target routing),
/// and Cancel drops it — a later blank New must not run the template.
#[test]
fn dirty_document_prompts_then_discard_runs_the_template() {
    let tmp = tempfile::tempdir().unwrap();
    plant_template(tmp.path(), "tf11712902.vstx");

    let mut app = backstage_new();
    app.set_templates_dir_for_test(Some(tmp.path().to_path_buf()));
    app.mark_dirty_for_test();
    let mut h = new_page_harness(app);

    click_label(&mut h, "Basic flowchart");
    h.run();
    assert!(count_labels(&h, "unsaved changes") > 0, "the prompt opened");
    click_label(&mut h, "Discard & New");
    h.run();
    pump_until_landed(&mut h, "the post-discard template open");
    assert!(
        h.state().debug_doc_open(),
        "the template landed after Discard"
    );
    assert_eq!(h.state().debug_doc_path(), "", "untitled copy");

    // Cancel instead: the pending target is dropped, so the next blank
    // New through the same prompt path stays blank.
    let mut app2 = backstage_new();
    app2.set_templates_dir_for_test(Some(tmp.path().to_path_buf()));
    app2.mark_dirty_for_test();
    let mut h2 = new_page_harness(app2);
    click_label(&mut h2, "Basic flowchart");
    h2.run();
    assert!(count_labels(&h2, "unsaved changes") > 0);
    click_label(&mut h2, "Cancel");
    h2.run();
    click_label(&mut h2, "Blank drawing");
    h2.run();
    assert!(
        count_labels(&h2, "unsaved changes") > 0,
        "still dirty — re-prompted for the blank New"
    );
    click_label(&mut h2, "Discard & New");
    h2.run();
    assert!(h2.state().debug_doc_open());
    assert_eq!(
        h2.state().debug_doc_path(),
        "",
        "blank new, not the template"
    );
    assert!(
        !h2.state().debug_status().contains("Basic flowchart"),
        "the cancelled target did not run: {}",
        h2.state().debug_status()
    );
}

/// The user's own templates (a `.vstx` saved into the templates dir,
/// not a catalog slug) list under My Templates and open the same way.
#[test]
fn user_templates_list_and_open() {
    let tmp = tempfile::tempdir().unwrap();
    let mine = plant_template(tmp.path(), "my-design.vstx");
    // A catalog slug file shares the dir but lists under its category,
    // not under My Templates.
    plant_template(tmp.path(), "tf33878858.vstx");

    let mut app = backstage_new();
    app.set_templates_dir_for_test(Some(tmp.path().to_path_buf()));
    let mut h = new_page_harness(app);

    assert!(
        count_labels(&h, "My Templates") > 0,
        "the section heading shows"
    );
    assert!(
        count_labels(&h, "my-design") > 0,
        "the user's template lists"
    );
    assert!(
        h.state().debug_tpl_preview_ready(&mine),
        "the user template's preview rendered"
    );

    click_label(&mut h, "my-design");
    h.run();
    pump_until_landed(&mut h, "the user template open");
    assert!(h.state().debug_doc_open());
    assert_eq!(h.state().debug_doc_path(), "", "untitled copy");
    assert!(
        h.state().debug_status().contains("my-design"),
        "the status names it: {}",
        h.state().debug_status()
    );
}

/// Review round 2 (major): the load scrim blocks the pointer, not the
/// keyboard — a document edited DURING the template parse flight is
/// dirty at the landing. The landing must preserve it (the open path
/// stashes; the New landing must not discard), so the edited drawing
/// survives as an inactive session while the template copy activates.
#[test]
fn edits_during_the_template_flight_are_stashed_not_lost() {
    let tmp = tempfile::tempdir().unwrap();
    plant_template(tmp.path(), "tf11712902.vstx");

    let mut app = backstage_new();
    app.set_templates_dir_for_test(Some(tmp.path().to_path_buf()));
    let mut h = new_page_harness(app);

    click_label(&mut h, "Basic flowchart");
    h.run();
    assert!(
        h.state().debug_tpl_loading_for_test(),
        "the parse flight is up"
    );
    // The keyboard path still ran under the scrim — dirty the
    // document mid-flight (the exact window the finding describes).
    h.state_mut().mark_dirty_for_test();
    pump_until_landed(&mut h, "the template open");
    assert_eq!(
        h.state().debug_open_doc_count(),
        2,
        "the edited drawing survives as an inactive session"
    );
    assert_eq!(
        h.state().debug_doc_path(),
        "",
        "the template copy is the active, untitled document"
    );
    assert!(
        h.state().debug_status().contains("Basic flowchart"),
        "the landing note still names the template"
    );
}

/// Review round 2: consuming the unsaved-changes decision clears the
/// prompt even when the picked target can go no further (no storage
/// location — no download ever starts). No re-prompt, no surprise
/// blank New; the dirty document is untouched.
#[test]
fn discard_consumes_the_prompt_even_when_the_target_stalls() {
    let mut h = new_page_harness(backstage_new()); // no templates dir
    h.state_mut().mark_dirty_for_test();
    click_label(&mut h, "Basic flowchart");
    h.run();
    assert!(
        count_labels(&h, "unsaved changes") > 0,
        "the dirty gate prompted"
    );
    click_label(&mut h, "Discard & New");
    h.run();
    assert_eq!(
        count_labels(&h, "unsaved changes"),
        0,
        "the decision was consumed — the prompt closed with it"
    );
    assert!(
        h.state()
            .debug_status()
            .contains("No template storage location"),
        "the stall surfaced as a status note: {}",
        h.state().debug_status()
    );
    assert!(
        h.state().debug_doc_open() && h.state().debug_dirty(),
        "the dirty document is untouched"
    );
}

/// A live, UNCOMMITTED draft makes the New decision PROMPT, not
/// silently open: the gates (the template click, File → New) commit
/// the draft before the dirty check, so in-progress typing reaches
/// the unsaved-changes flow instead of going out with the abandoned
/// editor (greptile P1 — the flight-side gate got the same hoist).
/// The landing also drops the session itself: it is page/shape-ID
/// scoped and the starters' IDs collide with any document's — a
/// surviving draft would commit its text into the new drawing.
#[test]
fn a_live_draft_prompts_before_a_starter_opens() {
    let mut h = new_page_harness(backstage_new());

    click_label(&mut h, "Simple flowchart");
    h.run();
    pump_until_landed(&mut h, "the first starter open");

    // A draft over a CLEAN document — the state the silent path rode.
    h.state_mut()
        .debug_begin_text_edit_for_test(1, "DRAFT-KEEP");
    assert!(!h.state().debug_dirty());
    h.state_mut().open_backstage_for_test();
    h.state_mut().set_backstage_page_for_test("new");
    h.run();

    click_label(&mut h, "Basic diagram");
    h.run();
    assert!(
        count_labels(&h, "Discard & New") > 0,
        "the unsaved-changes prompt is up over the committed draft"
    );
    assert!(
        h.state().debug_text_edit().is_none(),
        "the gate committed the draft"
    );
    click_label(&mut h, "Discard & New");
    h.run();
    pump_until_landed(&mut h, "the second starter open");
    assert_eq!(
        h.state().debug_shape_text(1).as_deref(),
        Some("Main idea"),
        "Discard ran the parked starter target"
    );
}

/// A blank New during a starter's load window keeps the blank: the
/// landing drops the older New-flight instead of letting its worker
/// replace the newer drawing (greptile P1 / CodeRabbit — the
/// shortcuts run before the loading poll).
#[test]
fn a_blank_new_during_a_starter_flight_keeps_the_blank() {
    let mut h = new_page_harness(backstage_new());

    // A synthetic New-flight in flight; holding the sender keeps its
    // worker "alive" (it never completes).
    let _tx = h
        .state_mut()
        .debug_set_tpl_newflight_for_test("Simple flowchart");
    assert!(h.state().debug_tpl_loading_for_test());

    click_label(&mut h, "Blank drawing");
    h.run();
    assert!(
        !h.state().debug_tpl_loading_for_test(),
        "the landing invalidated the older New-flight"
    );
    assert!(h.state().debug_doc_open(), "the blank landed");
    assert_eq!(
        h.state().debug_shape_count(),
        0,
        "the newer blank is the active drawing, not the older starter"
    );
}

/// Open ShapeSheet windows are shape-ID-scoped and do not survive a
/// New landing — the clean path used to leave the old sheet
/// resolving against the starter's shapes (CodeRabbit).
#[test]
fn shapesheets_do_not_survive_a_starter_landing() {
    let mut h = new_page_harness(backstage_new());

    click_label(&mut h, "Simple flowchart");
    h.run();
    pump_until_landed(&mut h, "the starter open");
    h.state_mut().debug_toggle_shapesheet_for_test(1);
    h.run();
    assert!(h.state().debug_shapesheet_open(), "the sheet is open");

    h.state_mut().open_backstage_for_test();
    h.state_mut().set_backstage_page_for_test("new");
    h.run();
    click_label(&mut h, "Basic diagram");
    h.run();
    pump_until_landed(&mut h, "the second starter open");
    assert!(
        !h.state().debug_shapesheet_open(),
        "the outgoing document's sheet closed with it"
    );
}

/// Greptile P1: an uncommitted draft started DURING a native starter
/// load leaves `dirty` false until commit — `finish_load` must commit
/// the draft BEFORE its dirty check so the outgoing drawing is stashed
/// as an inactive session instead of discarded silently.
#[test]
fn a_live_draft_during_a_starter_flight_is_stashed_not_lost() {
    let mut h = new_page_harness(backstage_new());

    click_label(&mut h, "Simple flowchart");
    h.run();
    pump_until_landed(&mut h, "the first starter open");

    // Bootstrap the canvas overlay font on an empty draft first so a
    // non-empty draft does not hit the pre-existing mid-pass `add_font`
    // crash (#559); the test still keeps `dirty` false with a live
    // non-empty draft on the canvas while the New-flight lands. The
    // bootstrap session is ABANDONED before the real one opens (#648:
    // a second begin commits the first — the bootstrap's empty draft
    // must not commit over the starter's text).
    h.state_mut().debug_begin_text_edit_for_test(1, "");
    h.run();
    h.state_mut().debug_end_text_edit_for_test(false);
    h.run();

    let tx = h
        .state_mut()
        .debug_set_tpl_newflight_for_test("Basic diagram");
    h.state_mut()
        .debug_begin_text_edit_for_test(1, "MID-FLIGHT-DRAFT");
    assert!(!h.state().debug_dirty(), "draft leaves dirty false");

    let incoming = vsdx::parse::parse_bytes(
        dc_ui::templates::starter_by_name("Basic diagram")
            .unwrap()
            .bytes,
    )
    .unwrap();
    tx.send((Ok(incoming), Vec::new())).unwrap();
    pump_until_landed(&mut h, "the second starter open");

    assert_eq!(
        h.state().debug_open_doc_count(),
        2,
        "the mid-flight draft made the outgoing drawing dirty and stashed it"
    );
    assert!(
        h.state().debug_text_edit().is_none(),
        "the draft did not survive the swap"
    );
    assert_eq!(
        h.state().debug_shape_text(1).as_deref(),
        Some("Main idea"),
        "the incoming starter was not overwritten by the outgoing draft"
    );
}

/// A starter starts an untitled DRAWING: saving it as `.vsdx` writes
/// `drawing.main+xml` (not the source `.vstx`'s template kind), and
/// Save As `.vstx` writes `template.main+xml` (PR #558 review).
#[test]
fn saving_a_starter_writes_drawing_for_vsdx_and_template_for_vstx() {
    let tmp = tempfile::tempdir().unwrap();
    let mut h = new_page_harness(backstage_new());

    click_label(&mut h, "Simple flowchart");
    h.run();
    pump_until_landed(&mut h, "the starter open");

    for (file, want) in [
        ("out.vsdx", vsdx::opc::CT_DRAWING_MAIN),
        ("out.vstx", vsdx::opc::CT_TEMPLATE_MAIN),
    ] {
        let dest = tmp.path().join(file);
        h.state_mut().preset_save_as_for_test(Some(dest.clone()));
        h.state_mut().open_backstage_for_test();
        h.run();
        click_label(&mut h, "Save As");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !dest.is_file() {
            assert!(Instant::now() < deadline, "{file} was never written");
            std::thread::sleep(Duration::from_millis(20));
            h.run();
        }
        let doc = vsdx::parse::parse(&dest).unwrap();
        assert_eq!(
            doc.main_content_type.as_deref(),
            Some(want),
            "{file} must declare {want}"
        );
    }
}

/// PR #558 review: an older in-flight starter must not dismiss a pending
/// blank-New confirmation (`confirm_new`) or its Save As continuation.
/// Cancel resumes the older starter; Discard & New or a completed Save &
/// New invalidates it so the newer blank drawing lands.
#[test]
fn blank_new_confirmation_defers_older_starter_until_resolved() {
    let basic_doc = || {
        vsdx::parse::parse_bytes(
            dc_ui::templates::starter_by_name("Basic diagram")
                .unwrap()
                .bytes,
        )
        .unwrap()
    };

    // Leg A: Cancel resumes the deferred starter (and stashes the dirty doc).
    let mut h = new_page_harness(backstage_new());
    click_label(&mut h, "Simple flowchart");
    h.run();
    pump_until_landed(&mut h, "initial starter");
    h.state_mut().mark_dirty_for_test();
    h.state_mut()
        .debug_set_tpl_newflight_ready_for_test("Basic diagram", basic_doc());
    h.state_mut().debug_do_new_for_test();
    h.run();
    assert!(
        count_labels(&h, "Discard & New") > 0,
        "confirm_new stayed up instead of being cleared by the ready starter"
    );
    assert_eq!(
        h.state().debug_shape_text(1).as_deref(),
        Some("Start"),
        "older starter did not land while confirm_new was pending"
    );
    click_label(&mut h, "Cancel");
    h.run();
    pump_until_landed(&mut h, "resumed starter after Cancel");
    assert_eq!(
        h.state().debug_shape_text(1).as_deref(),
        Some("Main idea"),
        "Cancel resumed the deferred starter"
    );
    assert_eq!(
        h.state().debug_open_doc_count(),
        2,
        "dirty outgoing drawing was stashed when the resumed starter landed"
    );

    // Leg B: Discard & New invalidates the older starter and lands blank.
    let mut h2 = new_page_harness(backstage_new());
    click_label(&mut h2, "Simple flowchart");
    h2.run();
    pump_until_landed(&mut h2, "initial starter");
    h2.state_mut().mark_dirty_for_test();
    h2.state_mut()
        .debug_set_tpl_newflight_ready_for_test("Basic diagram", basic_doc());
    h2.state_mut().debug_do_new_for_test();
    h2.run();
    assert!(count_labels(&h2, "Discard & New") > 0);
    click_label(&mut h2, "Discard & New");
    h2.run();
    assert!(
        !h2.state().debug_tpl_loading_for_test(),
        "Discard & New invalidated the older starter flight"
    );
    assert!(
        h2.state().debug_doc_open(),
        "a blank drawing is active (an absent editor must not satisfy the check)"
    );
    assert_eq!(
        h2.state().debug_shape_count(),
        0,
        "the newer blank drawing opened"
    );

    // Leg C: Save & New (untitled -> Save As continuation) keeps the older
    // starter deferred through the picker, saves the ORIGINAL drawing, and
    // lands the blank drawing with the older starter invalidated.
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("saved_before_blank.vsdx");
    let mut h3 = new_page_harness(backstage_new());
    click_label(&mut h3, "Simple flowchart");
    h3.run();
    pump_until_landed(&mut h3, "initial starter");
    h3.state_mut().mark_dirty_for_test();
    h3.state_mut()
        .debug_set_tpl_newflight_ready_for_test("Basic diagram", basic_doc());
    h3.state_mut().debug_do_new_for_test();
    h3.run();
    h3.state_mut().preset_save_as_for_test(Some(out.clone()));
    click_label(&mut h3, "Save & New");
    let deadline = Instant::now() + Duration::from_secs(5);
    while !out.is_file() || !h3.state().debug_doc_open() || h3.state().debug_shape_count() != 0 {
        assert!(Instant::now() < deadline, "Save & New never finished");
        std::thread::sleep(Duration::from_millis(10));
        h3.run();
    }
    assert!(
        h3.state().debug_doc_open(),
        "a blank drawing is active after Save & New (an absent editor must not satisfy the check)"
    );
    assert!(
        !h3.state().debug_tpl_loading_for_test(),
        "Save & New invalidated the older starter flight"
    );
    let saved = vsdx::parse::parse(&out).unwrap();
    let saved_text = saved.pages[0]
        .shapes
        .iter()
        .find(|s| s.id == 1)
        .and_then(|s| s.sheet.text.as_deref())
        .unwrap_or_default();
    assert_eq!(
        saved_text, "Start",
        "Save & New wrote the original drawing, not the deferred starter"
    );
}

/// PR #558 review: a pending Save As picker must write the editor that
/// was active when Save As opened — a ready starter flight stays deferred
/// until the picker resolves, then lands cleanly as an untitled drawing.
#[test]
fn save_as_during_starter_flight_writes_original_not_starter() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("original.vsdx");
    let basic_doc = vsdx::parse::parse_bytes(
        dc_ui::templates::starter_by_name("Basic diagram")
            .unwrap()
            .bytes,
    )
    .unwrap();

    let mut h = new_page_harness(backstage_new());
    click_label(&mut h, "Simple flowchart");
    h.run();
    pump_until_landed(&mut h, "initial starter");
    assert_eq!(h.state().debug_shape_text(1).as_deref(), Some("Start"));

    // Ready starter flight + open Save As picker held across frames.
    h.state_mut()
        .debug_set_tpl_newflight_ready_for_test("Basic diagram", basic_doc);
    let resolve_picker = h.state_mut().debug_set_save_as_dialog_for_test();
    h.run();
    h.run();
    assert_eq!(
        h.state().debug_shape_text(1).as_deref(),
        Some("Start"),
        "starter stayed deferred while the Save As picker was open"
    );

    // Picker returns a path: poll_dialog writes the original drawing, then
    // the deferred starter lands as a new untitled drawing.
    resolve_picker(Some(out.clone()));
    h.run();
    pump_until_landed(&mut h, "starter landing after Save As");

    let saved = vsdx::parse::parse(&out).unwrap();
    let saved_text = saved.pages[0]
        .shapes
        .iter()
        .find(|s| s.id == 1)
        .and_then(|s| s.sheet.text.as_deref())
        .unwrap_or_default();
    assert_eq!(
        saved_text, "Start",
        "chosen file received the original drawing, not the incoming starter"
    );
    assert_eq!(
        h.state().debug_shape_text(1).as_deref(),
        Some("Main idea"),
        "deferred starter landed after Save As completed"
    );
    assert_eq!(
        h.state().debug_doc_path(),
        "",
        "landed starter stays untitled, not renamed to the Save As target"
    );
}

/// PR #558 review (CodeRabbit, ff9793d round): a Window-menu activation
/// while a Save As picker is open is dropped — the picker's result must
/// stay tied to the document that opened it, so the chosen file receives
/// that drawing even if the user tries to switch documents mid-picker.
#[test]
fn window_activation_is_blocked_while_a_save_as_picker_is_open() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("original.vsdx");
    let basic_doc = vsdx::parse::parse_bytes(
        dc_ui::templates::starter_by_name("Basic diagram")
            .unwrap()
            .bytes,
    )
    .unwrap();

    // Two open documents: active "Basic diagram" and stashed "Simple
    // flowchart" as Window row 0 (marking the flowchart dirty makes the
    // second starter landing stash it instead of discarding it).
    let mut h = new_page_harness(backstage_new());
    click_label(&mut h, "Simple flowchart");
    h.run();
    pump_until_landed(&mut h, "first starter");
    h.state_mut().mark_dirty_for_test();
    h.state_mut()
        .debug_set_tpl_newflight_ready_for_test("Basic diagram", basic_doc);
    h.run();
    pump_until_landed(&mut h, "second starter stashing the dirty flowchart");
    assert_eq!(h.state().debug_shape_text(1).as_deref(), Some("Main idea"));
    assert_eq!(
        h.state().debug_inactive_doc_count(),
        1,
        "the flowchart is stashed as the one inactive document"
    );

    // Open Save As on the active drawing, then arm a Window-menu pick of
    // the inactive flowchart and run frames — the pick is dropped while
    // the picker is up.
    let resolve_picker = h.state_mut().debug_set_save_as_dialog_for_test();
    h.state_mut().debug_activate_doc_for_test(0);
    h.run();
    h.run();
    assert_eq!(
        h.state().debug_shape_text(1).as_deref(),
        Some("Main idea"),
        "the activation was blocked while the Save As picker was open"
    );
    assert_eq!(
        h.state().debug_doc_path(),
        "",
        "the active untitled drawing kept its identity"
    );

    // The picker resolves: the file receives the ACTIVE drawing (the one
    // that opened the picker), not the blocked switch target.
    resolve_picker(Some(out.clone()));
    h.run();
    assert!(out.is_file(), "the Save As write completed");
    let saved = vsdx::parse::parse(&out).unwrap();
    let saved_text = saved.pages[0]
        .shapes
        .iter()
        .find(|s| s.id == 1)
        .and_then(|s| s.sheet.text.as_deref())
        .unwrap_or_default();
    assert_eq!(
        saved_text, "Main idea",
        "the chosen file received the drawing that opened the picker"
    );
    assert_eq!(
        h.state().debug_shape_text(1).as_deref(),
        Some("Main idea"),
        "the same drawing is still active after the save"
    );
}

/// PR #558 review: reopening Backstage while a starter is loading and
/// picking a second starter replaces the older New-flight so the newly
/// chosen starter opens; when an ordinary File → Open flight owns the
/// loading slot, the gallery stays open and the Open guard stays intact.
#[test]
fn backstage_starter_replaces_older_new_flight_and_keeps_open_guard() {
    // Leg A: newer starter replaces an older in-flight New load.
    let mut h = new_page_harness(backstage_new());
    let _old_new = h
        .state_mut()
        .debug_set_tpl_newflight_for_test("Simple flowchart");
    assert!(h.state().debug_backstage());
    click_label(&mut h, "Basic diagram");
    h.run();
    pump_until_landed(&mut h, "replacement starter");
    assert!(!h.state().debug_backstage(), "gallery closed on start");
    assert_eq!(
        h.state().debug_shape_text(1).as_deref(),
        Some("Main idea"),
        "the newer starter opened instead of the older in-flight one"
    );

    // Leg B: an ordinary File → Open flight blocks the starter and leaves
    // the gallery open.
    let mut h2 = new_page_harness(backstage_new());
    let _open_tx = h2
        .state_mut()
        .debug_set_open_flight_for_test(std::path::PathBuf::from("existing.vsdx"));
    assert!(h2.state().debug_backstage());
    click_label(&mut h2, "Basic diagram");
    h2.run();
    assert!(
        h2.state().debug_backstage(),
        "gallery stayed open when an ordinary Open flight blocked the starter"
    );
    assert!(
        h2.state().debug_tpl_loading_for_test(),
        "the ordinary Open flight remained intact"
    );
}
