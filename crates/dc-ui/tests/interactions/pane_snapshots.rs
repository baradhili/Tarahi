//! Stencil-pane rewrap/resize/snapshot goldens, context-menu light/dark goldens, and backstage pages.

use super::*;

/// GitHub #48: the context menu must derive every color it paints from
/// the theme mapping over the live visuals — hover fill, label,
/// disabled label, shortcut hint, separators and icon tints — so the
/// menu stays readable when the shell runs under dark visuals, not
/// just the installed Visio-light ones.
fn open_menu_harness(dark: bool) -> Harness<'static, App> {
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            move |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                if dark {
                    // install() pins Light (the app is a light app; see
                    // the #48 review — eframe on Linux reports no system
                    // theme and egui falls back to Dark). The dark test
                    // re-switches AFTER it, per frame, to keep the menu's
                    // dark token path exercised.
                    ui.ctx().set_theme(egui::ThemePreference::Dark);
                }
                app.draw(ui);
            },
            App::with_blank(),
        );
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    // High on the canvas so the tall menu fits beside the shape.
    let to = egui::pos2(canvas.center().x, canvas.top() + 80.0);
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    assert!(
        h.state().debug_ctx_menu_rect().is_some(),
        "context menu opened{}",
        if dark { " (dark visuals)" } else { "" }
    );
    h
}

// ------------------------------------------------------------------
// GitHub #53: the stencil grid re-wraps to the live pane width.

/// Drag the stencil panel's resize handle so the panel's outer width
/// becomes `target_x`, moving through intermediate widths with a
/// layout pass at each (the live-resize path, not a jump).
fn drag_stencil_edge_to(h: &mut Harness<'_, App>, target_x: f32) {
    let inner = h.state().debug_stencil_panel_inner_rect();
    // The handle's sense zone is the panel's outer edge (inner right +
    // the 6px frame margin) ±3px. Press 1.5px INSIDE the edge: at the
    // edge itself the canvas (shown after the panel, so on top) wins
    // the pointer and the drag becomes a canvas marquee.
    let start = egui::pos2(inner.right() + 6.0 - 1.5, inner.center().y);
    let b = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(start);
    h.event(b(start, true));
    for t in [0.34, 0.67, 1.0] {
        let x = start.x + (target_x - start.x) * t;
        h.hover_at(egui::pos2(x, start.y));
        h.run();
    }
    h.event(b(egui::pos2(target_x, start.y), false));
    h.run();
}

/// All cells lie inside the pane content rect (nothing clips) and
/// every master has a cell.
fn assert_grid_fits(h: &Harness<'_, App>) {
    let inner = h.state().debug_stencil_panel_inner_rect();
    let cells = h.state().debug_master_cells();
    // #102: the document entry is not pinned — the starter masters
    // appear as Quick Shapes' head cells only.
    assert_eq!(
        cells.len(),
        6,
        "the starter head masters in Quick Shapes only (#102)"
    );
    for (id, r) in &cells {
        assert!(
            r.right() <= inner.right() + 0.5,
            "master {id:?} cell {r:?} exceeds pane content {inner:?}"
        );
        assert!(
            r.left() >= inner.left() - 0.5,
            "master {id:?} clipped at the left edge"
        );
    }
}

/// Harness for the File backstage (#55): same shell builder, app state
/// supplied by the caller.
fn backstage_harness(app: App) -> Harness<'static, App> {
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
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

#[test]
fn stencil_rewraps_to_pane_width_during_resize() {
    let mut h = harness_with_blank();
    h.run();
    h.run(); // settle
    let cols0 = h.state().debug_stencil_cols();
    assert_eq!(cols0, 2, "default 160px pane starts as 2 columns");

    // Widen to ~380px in one live drag; the layout passes at the
    // intermediate widths must already show the wider wraps (masters
    // re-arrange during the drag itself — no settle step).
    let inner = h.state().debug_stencil_panel_inner_rect();
    let start = egui::pos2(inner.right() + 6.0 - 1.5, inner.center().y);
    let target = 380.0f32;
    let mid = start.x + (target - start.x) * 0.5;
    h.hover_at(start);
    h.event(egui::Event::PointerButton {
        pos: start,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(egui::pos2(mid, start.y));
    h.run();
    let cols_mid = h.state().debug_stencil_cols();
    assert!(
        cols_mid > cols0,
        "mid-drag (≈{mid:.0}px pane) still wraps at {cols0} columns"
    );
    h.event(egui::Event::PointerButton {
        pos: egui::pos2(target, start.y),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.run();

    // At the 380px stop the wrap is strictly wider than the 2-column
    // default and everything fits the pane (no mirror of the layout
    // formula here on purpose: a hand-copied twin of columns_for can
    // pass while both copies are wrong — behavior anchors instead).
    let mut cols_380 = 0;
    for _ in 0..3 {
        cols_380 = h.state().debug_stencil_cols();
        assert!(
            cols_380 >= 4,
            "380px pane wraps to 4+ columns, got {cols_380}"
        );
        assert_grid_fits(&h);
        h.run();
    }

    // And back down through the issue's other stops: monotonic
    // narrowing, everything still fitting.
    drag_stencil_edge_to(&mut h, 260.0);
    let cols_260 = h.state().debug_stencil_cols();
    assert!(
        cols_260 > 2 && cols_260 < cols_380,
        "260px pane narrows between the default and 380px: {cols_260}"
    );
    assert_grid_fits(&h);
    drag_stencil_edge_to(&mut h, 160.0);
    let cols_160 = h.state().debug_stencil_cols();
    assert!(
        cols_160 <= cols_260,
        "nominally-160px pane narrows to at most the 260px wrap: {cols_160}"
    );
    // (No exact count here on purpose: dragging the outer edge to
    // 160px lands marginally narrower than the pristine default pane,
    // so the wrap may legitimately be 1 column where the fresh app
    // shows 2. The pristine default is pinned by the cols0 assert.)
    assert_grid_fits(&h);
}

/// The drag-to-place flow reads cell rects from the live layout: right
/// after a resize, dragging a master still places a shape (GitHub #53
/// verification: the drag ghost originates from the new cell).
#[test]
fn stencil_drag_works_right_after_resize() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    drag_stencil_edge_to(&mut h, 380.0);
    h.run();

    let cells = h.state().debug_master_cells();
    assert!(
        h.state().debug_stencil_cols() >= 4,
        "the 380px pane re-wrapped to 4+ columns"
    );
    let from = cells[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    h.hover_at(from);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(from + (to - from) * 0.25);
    h.run();
    for t in [0.5, 0.75, 1.0] {
        h.hover_at(from + (to - from) * t);
        h.run();
    }
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        1,
        "drag from the re-wrapped stencil placed a shape"
    );
}

/// The pane aligned with the Visio 2016 reference (GitHub #53 review):
/// the stencil list entry sits above the grid, and the pane at two
/// widths shows the re-wrapped arrangement.
#[test]
fn stencil_pane_snapshots_two_widths() {
    let mut h = harness_with_blank();
    h.run();
    h.run();
    ctx_menu_snapshot(&mut h, "dc_ui_stencil_default_width");
    drag_stencil_edge_to(&mut h, 380.0);
    h.run();
    h.run();
    assert!(
        h.state().debug_stencil_cols() >= 4,
        "wide pane shows 4+ columns"
    );
    ctx_menu_snapshot(&mut h, "dc_ui_stencil_wide");
}

#[test]
fn context_menu_snapshot_light_visuals() {
    let mut h = open_menu_harness(false);
    ctx_menu_snapshot(&mut h, "dc_ui_ctx_menu_light");
}

#[test]
fn context_menu_snapshot_dark_visuals() {
    let mut h = open_menu_harness(true);
    ctx_menu_snapshot(&mut h, "dc_ui_ctx_menu_dark");
}

/// #55 landing rule: File with a document opens Info; without one (and
/// no recents) it opens the Recent page's welcome state.
#[test]
fn backstage_landing_rule() {
    use egui_kittest::kittest::Queryable;
    // with_blank carries a document (starter masters in the pane).
    let mut with_doc = App::with_blank();
    with_doc.open_backstage_for_test();
    let h = backstage_harness(with_doc);
    assert!(
        h.query_all_by_label_contains("Protect Drawing").count() > 0,
        "with a document the backstage lands on Info"
    );

    let mut no_doc = App::with_doc_opt(None);
    no_doc.open_backstage_for_test();
    let h = backstage_harness(no_doc);
    assert!(
        h.query_all_by_label_contains("New blank drawing").count() > 0,
        "no document + no recents shows the Recent welcome state"
    );
    assert_eq!(
        h.query_all_by_label_contains("Protect Drawing").count(),
        0,
        "Info-only content must not show without a document"
    );
}

/// #55: Esc always returns from the File screen to the document.
#[test]
fn backstage_esc_returns_to_document() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::with_blank();
    app.open_backstage_for_test();
    let mut h = backstage_harness(app);
    assert!(h.state().debug_backstage(), "backstage is open");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        !h.state().debug_backstage(),
        "Esc closed the backstage back to the document"
    );
    assert!(
        h.query_all_by_label_contains("Developer").count() > 0,
        "the shell (tab strip) is back after Esc"
    );
}

/// #55: the New page's search filters the template gallery instantly
/// (elementary/Apple: results as you type).
#[test]
fn backstage_search_filters_templates() {
    use egui_kittest::kittest::Queryable;
    let mut app = App::with_blank();
    app.open_backstage_for_test();
    app.set_backstage_page_for_test("new");
    let mut h = backstage_harness(app);
    assert!(
        h.query_all_by_label_contains("Basic home network").count() > 0,
        "gallery shows the catalog templates unfiltered"
    );

    let edit = h.get_by_role(egui::Role::TextInput);
    edit.set_text_value_accesskit("flow");
    h.run();
    assert!(
        h.query_all_by_label_contains("Basic flowchart").count() > 0,
        "flowchart survives the “flow” query"
    );
    assert_eq!(
        h.query_all_by_label_contains("Basic home network").count(),
        0,
        "network is filtered out by “flow”"
    );

    h.get_by_role(egui::Role::TextInput)
        .set_text_value_accesskit("net");
    h.run();
    assert_eq!(
        h.query_all_by_label_contains("Basic flowchart").count(),
        0,
        "flowchart is filtered out by “net”"
    );
    assert!(
        h.query_all_by_label_contains("Basic home network").count() > 0,
        "network survives the “net” query"
    );
}
