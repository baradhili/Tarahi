//! Headless shell snapshot (egui_kittest): renders the full desktop
//! shell — title band, ribbon, stencil pane, canvas, page tabs, status
//! bar — over a synthetic package (no Microsoft content) and writes
//! PNGs for review under target/kittest-snapshots/.

use dc_ui::app::App;
use egui_kittest::Harness;

mod common;
use common::{shell_fixture as fixture, shell_fixture_pages as fixture_pages};

fn run_shell(name: &str, app: App) {
    run_shell_mode(name, app, false);
}

/// Snapshot the shell in one visual mode. Light keeps the exact
/// existing goldens; dark installs the same both-slot theme and
/// selects Dark, exercising the OS-dark path end-to-end (GitHub #52).
fn run_shell_mode(name: &str, app: App, dark: bool) {
    let mut app = app;
    // Goldens must render identically on every machine: pin text to
    // the embedded Carlito rather than this machine's installed fonts.
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui(move |ui| {
            dc_ui::theme::install_for(
                ui.ctx(),
                if dark {
                    egui::ThemePreference::Dark
                } else {
                    egui::ThemePreference::Light
                },
            );
            app.draw(ui);
        });
    harness.run();
    harness.run(); // second pass: textures and fit settle
                   // Tolerances: anti-aliasing differs per GPU/driver (CI runners use
                   // software adapters), which kittest's own README calls out — accept
                   // small per-pixel deltas and a small budget of failed pixels while
                   // still catching real layout regressions.
    harness.snapshot_options(
        name,
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(10_000),
    );
}

#[test]
fn shell_snapshot_home() {
    let tmp = tempfile::tempdir().unwrap();
    // #454 C15: the fixture shape selected — the colour buttons are
    // enabled and carry their carets and current-value bars.
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.debug_select_shape_for_test(1);
    run_shell("dc_ui_shell_home", app);
}

/// #62: tiered ruler ticks at a second density — zoomed in 2×, the
/// major steps halve and quarter subdivisions stay legible (the fit-
/// mode goldens above cover the default density).
#[test]
fn shell_snapshot_rulers_zoomed() {
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.set_zoom_for_test(2.0);
    run_shell("dc_ui_shell_rulers_zoom", app);
}

/// GitHub #52: the same home shell under the dark mode the OS watcher
/// selects when the desktop is dark — dark chrome (ribbon, rulers,
/// desk, tabs, status), white page paper, brand-green bands.
#[test]
fn shell_snapshot_home_dark() {
    let tmp = tempfile::tempdir().unwrap();
    // #454 C15: the selection, as the light-mode home golden.
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.debug_select_shape_for_test(1);
    run_shell_mode("dc_ui_shell_home_dark", app, true);
}

/// GitHub #52: the blank drawing (stencil pane + empty page) in dark
/// mode — covers the stencil pane and page-tab strip counterparts.
#[test]
fn shell_snapshot_blank_dark() {
    run_shell_mode("dc_ui_shell_blank_dark", App::with_blank(), true);
}

#[test]
fn shell_snapshot_view_tab() {
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.set_tab_for_test(dc_ui::ribbon::Tab::View);
    run_shell("dc_ui_shell_view", app);
}

/// #209 step 7: Presentation Mode — ribbon, tab strip, page tabs and
/// the docked panes hide; the status bar (with its restore button)
/// stays and the fit-mode view re-fills the freed space.
#[test]
fn shell_snapshot_presentation_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.set_chrome_hidden_for_test(true);
    run_shell("dc_ui_shell_presentation", app);
}

#[test]
fn shell_snapshot_selected_shapesheet() {
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.select_shape_for_test(0, 1);
    app.set_tab_for_test(dc_ui::ribbon::Tab::Developer);
    run_shell("dc_ui_shell_shapesheet", app);
}

/// #212: the Developer tab's DS-014…DS-017 contract surface with no
/// selection — the reworked Code/Add-ins/Controls/Shape Design/
/// Stencil/Show/Hide groups, every not-yet-backed command disabled,
/// the Show ShapeSheet dropdown caret, the checkbox tier and the
/// trailing divider.
#[test]
fn shell_snapshot_developer_tab() {
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.set_tab_for_test(dc_ui::ribbon::Tab::Developer);
    run_shell("dc_ui_shell_developer", app);
}

/// #452 (A1): the baseline golden of the OPEN Show ShapeSheet flyout
/// on today's whole-face dropdown path. The pixel referee for the
/// control-kind refactor: A2 and A7 end with this golden
/// byte-identical, which is the proof the refactor changed no pixels.
/// The row assertions pin that the golden really shows an open flyout
/// (a closed-flyout golden would referee nothing).
#[test]
fn shell_snapshot_shapesheet_flyout_open() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.set_tab_for_test(dc_ui::ribbon::Tab::Developer);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        );
    harness.run();
    harness.run();
    harness.get_by_label("Show ShapeSheet").click();
    harness.run();
    harness.run(); // the popup paints one frame after the click
    for row in ["Shape", "Page", "Document"] {
        assert!(
            harness.query_by_label(row).is_some(),
            "the flyout's {row:?} row renders"
        );
    }
    harness.snapshot_options(
        "dc_ui_ribbon_flyout_shapesheet",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(10_000),
    );
}

/// #212 (FS-044/DS-019): the Drawing Explorer open on the Developer
/// tab — the left-docked tree with its rotated blue title, the
/// file-path root, the seven folders, and the footer pin + close.
/// The path is pinned: the root row shows the file's FULL path and
/// must not embed this run's random tempdir (the backstage golden's
/// rule — CodeRabbit local review).
#[test]
fn shell_snapshot_developer_explorer() {
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.set_path_for_test(std::path::PathBuf::from("/golden/shell.vsdx"));
    app.set_tab_for_test(dc_ui::ribbon::Tab::Developer);
    app.set_drawing_explorer_for_test(true);
    run_shell("dc_ui_shell_developer_explorer", app);
}

#[test]
fn shell_snapshot_backstage() {
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    // The #55 landing rule: with a document the File screen opens on
    // Info (2010 three-band rail: commands, destinations, Options).
    // The path is pinned: the Info page shows the file's Location and
    // goldens must not embed this run's random tempdir (that made the
    // snapshot differ per OS/runner — the Windows/macOS CI failures).
    app.set_path_for_test(std::path::PathBuf::from("/golden/shell.vssx"));
    app.open_backstage_for_test();
    run_shell("dc_ui_shell_backstage", app);
}

#[test]
fn info_thumbnail_refreshes_after_edit() {
    // #58: the Info page carries a live page thumbnail keyed by
    // (page, version) — an edit must re-rasterize it (new texture id).
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.set_path_for_test(std::path::PathBuf::from("/golden/shell.vssx"));
    app.open_backstage_for_test();
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        );
    harness.run();
    harness.run(); // second pass: the raster settles
    let id1 = harness.state().info_thumb_tex_id_for_test();
    assert!(
        id1.is_some(),
        "Info page should have rasterized a thumbnail"
    );
    // What every editing command does: dirty + version bump.
    harness.state_mut().simulate_edit_for_test();
    harness.run();
    let id2 = harness.state().info_thumb_tex_id_for_test();
    assert!(id2.is_some());
    assert_ne!(id1, id2, "an edit must invalidate the thumbnail cache");
}

#[test]
fn info_thumbnail_placeholder_on_render_failure() {
    // #58: a failed render leaves the neutral card (no error text, no
    // texture) and must not panic.
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.set_path_for_test(std::path::PathBuf::from("/golden/shell.vssx"));
    app.force_info_render_failure_for_test(true);
    app.open_backstage_for_test();
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        );
    harness.run();
    harness.run();
    assert!(harness.state().info_thumb_tex_id_for_test().is_none());
}

#[test]
fn shell_snapshot_backstage_recent() {
    // No document → the Recent page, with its recents list.
    let tmp = tempfile::tempdir().unwrap();
    let doc = fixture(tmp.path());
    let ghost = tmp.path().join("moved-away.vsdx");
    let mut app = App::with_doc_opt(None);
    app.set_recent_for_test(vec![doc, ghost]);
    app.open_backstage_for_test();
    run_shell("dc_ui_shell_backstage_recent", app);
}

#[test]
fn shell_snapshot_backstage_export() {
    // The #35 Export page: format cards, page scope, options, path row
    // and the Export… action. The path is pinned like the Info golden —
    // the pane's suggestion derives from the document path.
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.set_path_for_test(std::path::PathBuf::from("/golden/shell.vssx"));
    app.open_backstage_for_test();
    app.set_backstage_page_for_test("export");
    run_shell("dc_ui_shell_backstage_export", app);
}

#[test]
fn shell_snapshot_backstage_new() {
    // The search-first New page (gallery + search box, #55).
    let mut app = App::with_blank();
    app.open_backstage_for_test();
    app.set_backstage_page_for_test("new");
    run_shell("dc_ui_shell_backstage_new", app);
}

/// #268: the Options dialog over the File screen, one golden per
/// page with controls (#396 spec 1: every category is now a live row;
/// the framework-only pages' headers ride these three goldens). The
/// path is pinned like the Info golden.
fn run_options_shell(name: &str, page: &'static str) {
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture(tmp.path()));
    app.set_path_for_test(std::path::PathBuf::from("/golden/shell.vssx"));
    app.open_backstage_for_test();
    app.open_options_for_test();
    app.set_options_page_for_test(page);
    run_shell(name, app);
}

#[test]
fn shell_snapshot_options_general() {
    run_options_shell("dc_ui_shell_options_general", "general");
}

#[test]
fn shell_snapshot_options_save() {
    run_options_shell("dc_ui_shell_options_save", "save");
}

#[test]
fn shell_snapshot_options_language() {
    run_options_shell("dc_ui_shell_options_language", "language");
}

#[test]
fn shell_snapshot_blank_drawing() {
    // File → New: empty page with the starter shape masters in the pane.
    run_shell("dc_ui_shell_blank", App::with_blank());
}

#[test]
fn shell_snapshot_start_recent() {
    // Start screen with a populated MRU: one live entry, one ghosted
    // (its file is gone — Visio keeps it listed, grayed).
    let tmp = tempfile::tempdir().unwrap();
    let doc = fixture(tmp.path());
    let ghost = tmp.path().join("moved-away.vsdx");
    let mut app = App::with_doc_opt(None);
    app.set_recent_for_test(vec![doc, ghost]);
    run_shell("dc_ui_shell_start_recent", app);
}

#[test]
fn recent_entry_click_reopens() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let doc = fixture(tmp.path());
    let mut app = App::with_doc_opt(None);
    app.set_recent_for_test(vec![doc.clone()]);
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        );
    harness.run();
    assert_eq!(harness.state().debug_shape_count(), 0, "no document yet");
    // Click the MRU entry (labeled with the file name) on the start
    // screen; the document opens.
    harness.get_by_label_contains("shell.vsdx").click();
    harness.run();
    // #242: the open rides the async flight (parse worker + the scrim's
    // minimum display + the first render) — pump until the editor
    // lands.
    // Wall-clock deadline, sleeping every iteration (#218 review
    // round 3): the scrim holds LOADING_MIN_SECS of real time, and
    // 20,000 iterations of a fast runner finish before it — and spin
    // the CPU while at it.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while harness.state().debug_shape_count() == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "the recent reopen never landed"
        );
        harness.run();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        harness.state().debug_shape_count(),
        1,
        "clicking a recent entry reopened the document"
    );
    assert_eq!(harness.state().debug_recent(), &[doc]);
}

/// GitHub #56: the painted controls — the File tab block, the Tell-Me
/// box, the QAT icon buttons, the ribbon galley captions — carry
/// accessible names on their responses, so kittest finds them by label
/// (and screen readers announce them).
#[test]
fn painted_shell_controls_carry_accessible_labels() {
    use egui_kittest::kittest::Queryable;
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        );
    harness.run();

    // File tab: a painted green block; the label must exist and the
    // click must still open the backstage.
    let file = harness.get_by_label("File");
    assert!(
        file.rect().height() > 20.0,
        "the File tab block carries the label"
    );
    file.click();
    harness.run();
    assert!(
        harness.state().backstage,
        "clicking the labeled File tab opens the backstage"
    );
    harness.state_mut().backstage = false;
    harness.run();

    // Tell-Me box: painted placeholder + lightbulb icon.
    harness.get_by_label("Tell Me");

    // QAT buttons: painted icons, names without the shortcut hint.
    for name in ["Save", "Undo", "Redo"] {
        assert!(
            harness.query_by_label(name).is_some(),
            "QAT button {name} is labeled"
        );
    }

    // Ribbon hero caption: painted galley text.
    assert!(
        harness.query_by_label("Paste").is_some(),
        "the ribbon Paste button is labeled"
    );
}

/// #204 step 3: clicking the Tell Me box opens the results panel
/// (spec 3.1); Esc closes it and returns the keys to the canvas.
/// (The typed-query walk — type, arrows, Enter dispatch — rides step
/// 4's real input field; this pins the open/close wiring.)
#[test]
fn tellme_click_opens_panel_esc_closes() {
    use egui_kittest::kittest::Queryable;
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        );
    harness.run();
    assert!(
        !harness.state().debug_tellme_open(),
        "the panel starts closed"
    );
    harness.get_by_label("Tell Me").click();
    harness.run();
    assert!(
        harness.state().debug_tellme_open(),
        "clicking the box opened the panel"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().debug_tellme_open(), "Esc closed the panel");
}

// ---------------------------------------------------------------------------
// Multi-page tabs (GitHub #54)
// ---------------------------------------------------------------------------

/// Pointer click at a position (the `click_at` convention in
/// `interactions/main.rs`: press + release queued together, then settle).
fn click_at(h: &mut Harness<'_, App>, pos: egui::Pos2, button: egui::PointerButton) {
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

/// Right-click the named tab and pick a context-menu row (the short
/// node — the menu container's aggregated label also matches).
fn tab_menu_pick(h: &mut Harness<'_, App>, tab: &str, item: &str) {
    use egui_kittest::kittest::Queryable;
    let pos = h.get_by_label(tab).rect().center();
    click_at(h, pos, egui::PointerButton::Secondary);
    let row = h
        .get_all_by_label_contains(item)
        .into_iter()
        .find(|n| n.rect().height() < 30.0)
        .unwrap_or_else(|| panic!("no {item} row in the tab context menu"));
    row.click();
    h.run();
}

#[test]
fn shell_snapshot_multi_page_tabs() {
    // #54: three tabs in the shipped strip look, the second one active.
    let tmp = tempfile::tempdir().unwrap();
    let mut app = App::with_doc(&fixture_pages(tmp.path(), &["Overview", "Detail", "Notes"]));
    app.select_shape_for_test(0, 1); // exercise a non-empty selection render
    run_shell("dc_ui_shell_pages", app);
}

#[test]
fn page_tabs_switch_restore_selection_and_name_status() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let doc = fixture_pages(tmp.path(), &["One", "Two", "Three"]);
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
    assert_eq!(h.state().debug_page_names(), vec!["One", "Two", "Three"]);
    assert_eq!(h.state().debug_active_page_name(), "One");

    // Selection is per-page (#54): set on One, cleared on Two, restored
    // when One comes back.
    h.state_mut().select_shape_for_test(0, 1);
    h.run();
    assert!(h.state().debug_sel().is_some());
    h.get_by_label("Two").click();
    h.run();
    assert_eq!(h.state().debug_active_page_name(), "Two");
    assert!(h.state().debug_sel().is_none(), "selection is per-page");
    assert!(
        h.query_all_by_label_contains("Two of 3").count() > 0,
        "status bar names the active page"
    );
    h.get_by_label("One").click();
    h.run();
    assert!(
        h.state().debug_sel().is_some(),
        "switching back restores the page's selection"
    );

    // The Visio 2010 nav cluster (#54, owner-confirmed): >> last,
    // << first, < > step.
    h.get_by_label(">>").click();
    h.run();
    assert_eq!(h.state().debug_active_page_name(), "Three");
    h.get_by_label("<<").click();
    h.run();
    assert_eq!(h.state().debug_active_page_name(), "One");
    h.get_by_label(">").click();
    h.run();
    assert_eq!(h.state().debug_active_page_name(), "Two");
    h.get_by_label("<").click();
    h.run();
    assert_eq!(h.state().debug_active_page_name(), "One");
}

#[test]
fn page_tab_context_menu_manages_pages() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let doc = fixture_pages(tmp.path(), &["One", "Two", "Three"]);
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

    // Duplicate lands the copy right after the source and activates it.
    tab_menu_pick(&mut h, "Two", "Duplicate Page");
    assert_eq!(
        h.state().debug_page_names(),
        vec!["One", "Two", "Page-4", "Three"]
    );
    assert_eq!(h.state().debug_active_page_name(), "Page-4");

    // Delete removes the duplicate and leaves the active page valid.
    tab_menu_pick(&mut h, "Page-4", "Delete Page");
    assert_eq!(h.state().debug_page_names(), vec!["One", "Two", "Three"]);

    // Reorder Pages… is Visio's dialog mechanism: Move Down on row 2
    // (Two), then Close.
    tab_menu_pick(&mut h, "Three", "Reorder Pages");
    assert!(
        h.query_all_by_label_contains("Reorder Pages").count() > 0,
        "the Reorder Pages dialog opened"
    );
    h.get_all_by_label("Move Down")
        .nth(1)
        .expect("row 2 Move Down")
        .click();
    h.run();
    assert_eq!(h.state().debug_page_names(), vec!["One", "Three", "Two"]);
    assert_eq!(
        h.state().debug_active_page_name(),
        "Three",
        "the active page follows its position, not the moved row"
    );
    h.get_by_label("Close").click();
    h.run();

    // Undo rolls the reorder back (everything went through the
    // command layer).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_page_names(), vec!["One", "Two", "Three"]);

    // The last page can never be deleted.
    tab_menu_pick(&mut h, "One", "Delete Page");
    assert_eq!(h.state().debug_page_names(), vec!["Two", "Three"]);
    tab_menu_pick(&mut h, "Two", "Delete Page");
    assert_eq!(h.state().debug_page_names(), vec!["Three"]);
    tab_menu_pick(&mut h, "Three", "Delete Page");
    assert_eq!(
        h.state().debug_page_names(),
        vec!["Three"],
        "the last page cannot be deleted"
    );

    // Insert adds a page after the active one and activates it.
    tab_menu_pick(&mut h, "Three", "Insert Page");
    assert_eq!(h.state().debug_page_names(), vec!["Three", "Page-2"]);
    assert_eq!(h.state().debug_active_page_name(), "Page-2");
}

/// #68: an inserted page carries the source page's sheet setup — the
/// tab menu's Insert Page on a letter blank produces a full letter
/// page, not the 0.1-in missing-cell sliver `page_geom` clamps to.
#[test]
fn inserted_page_carries_the_source_page_size() {
    use egui_kittest::kittest::Queryable;
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        );
    h.run();
    h.run();
    let (w0, h0) = h.state().debug_page_geom_for_test();
    assert!(
        (w0 - 8.5).abs() < 1e-9 && (h0 - 11.0).abs() < 1e-9,
        "the blank's page is letter: {w0}×{h0}"
    );

    tab_menu_pick(&mut h, "Page-1", "Insert Page");
    h.run();
    assert_eq!(
        h.state().debug_active_page_name(),
        "Page-2",
        "insert activates the new page"
    );
    let (w1, h1) = h.state().debug_page_geom_for_test();
    assert!(
        (w1 - w0).abs() < 1e-9 && (h1 - h0).abs() < 1e-9,
        "#68: the inserted page keeps the source's sheet size: {w1}×{h1}"
    );

    // The ribbon's New Page button (Action::NewPage, on the Insert
    // tab) seeds the same way — from the now-active Page-2.
    h.state_mut().set_tab_for_test(dc_ui::ribbon::Tab::Insert);
    h.run();
    let add = h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("New Page"),
    );
    add.click();
    h.run();
    assert_eq!(h.state().debug_active_page_name(), "Page-3");
    let (w2, h2) = h.state().debug_page_geom_for_test();
    assert!(
        (w2 - w0).abs() < 1e-9 && (h2 - h0).abs() < 1e-9,
        "#68: the New Page button's page also carries the source size: {w2}×{h2}"
    );
}

/// #67 (option D): the OS window carries the document title — the
/// app-drawn band is gone, and the tracked title (what gets pushed to
/// the viewport) follows the document name and dirty marker.
#[test]
fn window_title_tracks_document_and_dirty_state() {
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        );
    h.run();
    h.run();
    // The RAW tracked title asserts clean (#280): the title is a
    // NATIVE surface — the WM's font paints Fluent's bidi-isolation
    // marks as tofu — so `sync_window_title` strips them via
    // `i18n::to_native_surface` before pushing. (The old test-side
    // strip_bidi here masked the bug: the shipped title carried
    // tofu either side of the 1 while the test passed.)
    assert_eq!(
        h.state().debug_window_title_for_test(),
        "Drawing1 - Tarahi",
        "an unsaved blank drawing titles the OS window, no isolation marks"
    );

    // Any edit flips the dirty marker into the title; undoing it all
    // clears the marker again (the document is clean).
    tab_menu_pick(&mut h, "Page-1", "Insert Page");
    h.run();
    assert_eq!(
        h.state().debug_window_title_for_test(),
        "Drawing1 - Tarahi *",
        "the dirty marker reaches the OS window title"
    );
    // (Undo keeps the dirty flag under the current save-point
    // semantics — undo-to-clean clearing it is separate behavior,
    // not #67's surface.)
}

#[test]
fn page_tab_rename_edits_inline() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().unwrap();
    let doc = fixture_pages(tmp.path(), &["One", "Two"]);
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

    tab_menu_pick(&mut h, "One", "Rename Page");
    // The tab becomes an inline editor (the only TextInput whose value
    // is the old name — the shell carries other text fields); type a
    // new name and Enter.
    let editor = h
        .query_all_by_role(egui::Role::TextInput)
        .into_iter()
        .find(|n| n.value().as_deref() == Some("One"))
        .expect("rename editor holds the old name");
    editor.set_text_value_accesskit("Alpha");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().debug_page_names(), vec!["Alpha", "Two"]);
    // The rename is one undoable command.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_page_names(), vec!["One", "Two"]);
}

/// #204 step 5: execution + context sync ride the existing `Action`
/// path for free — typing filters, Enter dispatches the selected row
/// through the same dispatch the ribbon buttons use (asserted on view
/// state), ArrowDown moves the selection, and Enter on a faded
/// (disabled) row dispatches nothing. Result rows carry a11y names.
#[test]
fn tellme_type_arrow_enter_dispatches() {
    use egui_kittest::kittest::Queryable;
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        );
    harness.run();
    // The grid is on by default; the fixture's dynamic grid rides its
    // DocumentSettings, so the arrow test asserts the TOGGLE against
    // the captured start state rather than an assumed default.
    assert!(harness.state().debug_show_grid());
    let dyn0 = harness.state().debug_dynamic_grid();

    // Type "grid": the top hit is View ▸ Grid; Enter runs it through
    // the Action path and closes the panel.
    harness.get_by_label("Tell Me").click();
    harness.run();
    assert!(
        harness.state().debug_tellme_open(),
        "focusing the field opened the panel"
    );
    harness.get_by_label("Tell Me").type_text("grid");
    harness.run();
    assert!(
        harness.query_by_label("Grid").is_some(),
        "a result row carries its a11y name"
    );
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(
        !harness.state().debug_show_grid(),
        "Enter dispatched the top hit (View \u{25b8} Grid toggled off)"
    );
    assert!(
        !harness.state().debug_tellme_open(),
        "the panel closed after the run"
    );

    // Again with ArrowDown first: the SECOND row (Dynamic Grid) runs
    // — the grid itself stays on.
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Tell Me").type_text("grid");
    harness.run();
    harness.key_press(egui::Key::ArrowDown);
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(
        !harness.state().debug_show_grid(),
        "the top hit did not run this time (the grid stayed off)"
    );
    assert_eq!(
        harness.state().debug_dynamic_grid(),
        !dyn0,
        "the arrow-walked second row ran"
    );

    // "paste" only matches disabled clipboard stubs: Enter does
    // nothing and the panel stays open (the acceptance's faded-row
    // rule).
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Tell Me").type_text("paste");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(
        harness.state().debug_tellme_open(),
        "Enter on a faded row dispatched nothing"
    );
}

/// #204 step 6: the idle panel opens with the "Try" list (spec 3.1) —
/// curated from real delivered commands only. Enter (and a click)
/// drills an intent into the query and its results show; picking the
/// grid intent all the way through dispatches the Grid command.
#[test]
fn tellme_try_list_drills_down() {
    use egui_kittest::kittest::Queryable;
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        );
    harness.run();
    assert!(harness.state().debug_show_grid());

    // The empty-query panel is the Try list, under its header.
    harness.get_by_label("Tell Me").click();
    harness.run();
    assert!(
        harness.state().debug_tellme_open(),
        "focusing the field opened the panel"
    );
    assert!(
        harness.query_by_label("Try").is_some(),
        "the Try header is labeled"
    );

    // Enter on the first Try intent (page orientation) drills the
    // query; the command's result row shows.
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(
        harness.query_by_label("Orientation").is_some(),
        "the intent drilled into its results"
    );

    // The click path: back to the Try list, click the grid intent,
    // run the result — the Grid command dispatches through Action.
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Turn the grid on or off").click();
    // Move the pointer off the panel in the SAME batch as the click:
    // the taller results panel (help footer) reaches the click
    // position, and the stationary pointer's hover would legitimately
    // own the selection there — a keyboard user's Enter starts from
    // the drill's reset row.
    harness.hover_at(egui::Pos2::new(200.0, 400.0));
    harness.run();
    assert!(
        harness.query_by_label("Grid").is_some(),
        "the grid intent drilled into its results"
    );
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(
        !harness.state().debug_show_grid(),
        "the drilled result dispatched the Grid command"
    );
    assert!(
        !harness.state().debug_tellme_open(),
        "the panel closed after the run"
    );
}

/// #204 step 7 / #416: an unmatched query shows the explicit "No
/// matching commands" row (with the help footer below it), and the
/// Get-Help footer opens the Find dialog pre-filled with the query
/// when a document is open (the #416 reroute) — Esc closes it.
#[test]
fn tellme_no_results_and_get_help() {
    use egui_kittest::kittest::Queryable;
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        );
    harness.run();

    // An unmatched query: the explicit row, plus the footer.
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Tell Me").type_text("zzqqxy");
    harness.run();
    assert!(
        harness.query_by_label("No matching commands").is_some(),
        "the unmatched query shows the explicit row"
    );
    // Fluent isolates the inserted query with Unicode bidi marks
    // (invisible, direction-safe) — match by prefix, not joined text.
    assert!(
        harness.query_by_label_contains("Get help on").is_some(),
        "the help footer is present"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(!harness.state().debug_tellme_open());

    // The footer opens the Find dialog pre-filled with the query
    // (#416 — a document is open); Esc closes it.
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Tell Me").type_text("grid");
    harness.run();
    harness.get_by_label_contains("Get help on").click();
    harness.hover_at(egui::Pos2::new(200.0, 400.0));
    harness.run();
    assert!(
        !harness.state().debug_tellme_open(),
        "picking help closed the panel"
    );
    assert!(harness.state().debug_find_open(), "the Find dialog opened");
    assert_eq!(
        harness.state().debug_find_query(),
        "grid".to_string(),
        "the Find dialog opened pre-filled with the query"
    );
    assert_eq!(
        harness.state().debug_tellme_help_query(),
        None,
        "the help stub did not open — Find carries the query"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(
        !harness.state().debug_find_open(),
        "Esc closed the Find dialog"
    );
}

/// #204 (CodeRabbit review): egui raises a freshly-shown window to
/// the top, so Esc closes the most recently OPENED of About and the
/// Tell Me help stub — About opened after Help takes the first Esc,
/// Help the second (and vice versa). #416 moved the panel footer to
/// the Find dialog, so the stub now opens from the Find dialog's own
/// Help button — the walk rides that path.
#[test]
fn tellme_help_esc_ordering_with_about() {
    use egui_kittest::kittest::Queryable;
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_blank(),
        );
    harness.run();
    // The footer opens the Find dialog (#416); its Help button opens
    // the stub with the command's name.
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Tell Me").type_text("grid");
    harness.run();
    harness.get_by_label_contains("Get help on").click();
    harness.hover_at(egui::Pos2::new(200.0, 400.0));
    harness.run();
    assert!(harness.state().debug_find_open());
    harness.get_by_label("Help").click();
    harness.run();
    assert_eq!(
        harness.state().debug_tellme_help_query(),
        Some("Find".to_string())
    );
    // Close the Find window first — the fixed-order Esc chain would
    // otherwise take it before the epoch walk below.
    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(!harness.state().debug_find_open());
    // About opens AFTER Help — egui raises it above; it owns Esc.
    harness.state_mut().debug_open_about_for_test();
    harness.run();
    assert!(harness.query_by_label("About Tarahi").is_some());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(
        harness.query_by_label("About Tarahi").is_none(),
        "the first Esc closed About, the frontmost window"
    );
    assert_eq!(
        harness.state().debug_tellme_help_query(),
        Some("Find".to_string()),
        "Help kept its state under About's Esc"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(
        harness.state().debug_tellme_help_query(),
        None,
        "the second Esc closed Help"
    );
}

/// #416: a live query matches document objects too (the Microsoft
/// 365 Search tradition) — the panel shows the "In this document"
/// section under the command matches, picking a row navigates to the
/// shape, and with no COMMAND match at all the empty-state row stays
/// suppressed because document rows count as results.
#[test]
fn tellme_document_rows_match_and_navigate() {
    use egui_kittest::kittest::Queryable;
    dc_ui::svgimg::pin_determinism_for_tests();
    let tmp = tempfile::tempdir().unwrap();
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&fixture(tmp.path())),
        );
    harness.run();

    // A query that matches the fixture shape's text ("hello visio")
    // and no command: the section header + the document row show,
    // and the "No matching commands" empty state stays suppressed.
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Tell Me").type_text("visio");
    harness.run();
    assert!(
        harness.query_by_label("In this document").is_some(),
        "the document section header is present"
    );
    assert!(
        harness.query_by_label("hello visio").is_some(),
        "the shape's text is a document row"
    );
    assert!(
        harness.query_by_label("No matching commands").is_none(),
        "document rows are results — no empty state"
    );
    assert!(
        harness.query_by_label_contains("Get help on").is_some(),
        "the footer is present"
    );

    // Picking the row navigates: the panel closes and the owning
    // shape (fixture page 0, shape 1) is selected.
    harness.get_by_label("hello visio").click();
    harness.hover_at(egui::Pos2::new(200.0, 400.0));
    harness.run();
    assert!(!harness.state().debug_tellme_open(), "the panel closed");
    assert_eq!(
        harness.state().debug_selection(),
        Some((0, 1)),
        "the document row navigated to its shape"
    );

    // The footer still carries the query into the Find dialog.
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Tell Me").type_text("hello");
    harness.run();
    harness.get_by_label_contains("Get help on").click();
    harness.hover_at(egui::Pos2::new(200.0, 400.0));
    harness.run();
    assert!(!harness.state().debug_tellme_open());
    assert!(harness.state().debug_find_open());
    assert_eq!(
        harness.state().debug_find_query(),
        "hello".to_string(),
        "the footer pre-filled the Find dialog with the query"
    );
}

/// PR #630's CodeRabbit round 3: Tell Me activating Select opens the
/// selection dropdown — the SelectMenu command-activation route —
/// instead of the macro-placeholder. Needs a document: the Select
/// control is doc-gated. (The keytip route does not reach Select: the
/// Home letter pool exhausts before the Editing group — Find carries
/// no keytip either — so Tell Me is the activation surface.)
#[test]
fn tellme_select_entry_opens_the_selection_menu() {
    use egui_kittest::kittest::Queryable;
    dc_ui::svgimg::pin_determinism_for_tests();
    let tmp = tempfile::tempdir().unwrap();
    let doc = common::shell_fixture(tmp.path());
    let mut harness = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&doc),
        );
    harness.run();
    harness.get_by_label("Tell Me").click();
    harness.run();
    harness.get_by_label("Tell Me").type_text("select");
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert!(
        !harness.state().debug_tellme_open(),
        "Enter dispatched the top hit and closed the panel"
    );
    for row in [
        "Select All",
        "Select by Type…",
        "Lasso Select",
        "Area Select",
    ] {
        assert!(
            harness.query_all_by_label_contains(row).count() > 0,
            "the Select dropdown's {row:?} row did not render"
        );
    }
}
