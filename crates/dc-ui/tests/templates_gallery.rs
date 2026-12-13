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

/// A live, UNCOMMITTED text-edit draft must not cross a New landing:
/// the session is page/shape-ID-scoped, and the starters' shape IDs
/// collide with any document's — a surviving draft would commit its
/// old text into the new drawing. The landing commits the draft
/// against the OUTGOING document (clean or not) and drops the session
/// (CodeRabbit round).
#[test]
fn a_live_draft_does_not_cross_a_starter_landing() {
    let mut h = new_page_harness(backstage_new());

    // First starter: an untitled clean drawing with shapes.
    click_label(&mut h, "Simple flowchart");
    h.run();
    pump_until_landed(&mut h, "the first starter open");

    // An uncommitted draft over shape 1 — the document stays CLEAN
    // until commit, which is exactly the state the leak rode. The
    // session is planted together with the backstage opening: this
    // synthetic session's overlay must not draw (its canvas font
    // registers lazily — see overlay_font), and the regression is the
    // session crossing the LANDING, not the overlay's paint.
    h.state_mut()
        .debug_begin_text_edit_for_test(1, "DRAFT-LEAK");
    assert!(h.state().debug_text_edit().is_some(), "the draft is live");
    assert!(!h.state().debug_dirty(), "the document is still clean");
    h.state_mut().open_backstage_for_test();
    h.state_mut().set_backstage_page_for_test("new");
    h.run();
    click_label(&mut h, "Basic diagram");
    h.run();
    pump_until_landed(&mut h, "the second starter open");
    assert!(
        h.state().debug_text_edit().is_none(),
        "the draft did not survive the landing"
    );
    // Shape 1 exists in both starters (the IDs collide — the leak's
    // vector); the new one carries ITS own label, never the draft.
    let second_text = h
        .state()
        .debug_shape_text(1)
        .expect("the new starter's shape 1 exists");
    assert_ne!(
        second_text, "DRAFT-LEAK",
        "the new starter's shape 1 kept its own label, not the draft"
    );
    assert_eq!(
        second_text, "Main idea",
        "the Basic diagram starter's own first label"
    );
}
