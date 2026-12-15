//! Page/document shapesheets, the drawing explorer, size & position, layout & routing, find/replace, and the shape-data tombstone.

use super::*;

/// The Find/Replace dialog tests' harness: the Editing group clips
/// off a 1280px ribbon (#115 phase 4's FS 1 layout is wider), and
/// their flows drive the real ribbon dropdown.
fn find_harness() -> Harness<'static, App> {
    find_harness_with_width(1680.0)
}

// ---------------------------------------------------------------------------
// Find (#115 phase 2): the ribbon dropdown opens the modeless dialog,
// Find Next cycles the matches (selecting the owning shape), and a
// miss reports in the status area.
// ---------------------------------------------------------------------------

/// Open the Find dialog through the real ribbon path — the Editing
/// group's Find dropdown (FS 1 §3.2), then its Find… entry.
fn open_find_dialog(h: &mut Harness<'_, App>) {
    use egui_kittest::kittest::Queryable;
    h.get_by_label("Find").click();
    h.run();
    h.get_by_label("Find…").click();
    h.run();
}

// ---------------------------------------------------------------------------
// Replace (#115 phase 3): the dialog flow through the real ribbon
// menu, one undo per Replace, one undo per Replace All sweep.
// ---------------------------------------------------------------------------

/// Open the Replace dialog through the Editing group's Find dropdown
/// (FS 1 §3.2's Replace… entry).
fn open_replace_dialog(h: &mut Harness<'_, App>) {
    use egui_kittest::kittest::Queryable;
    h.get_by_label("Find").click();
    h.run();
    h.get_by_label("Replace…").click();
    h.run();
}

fn fill_replace_fields(h: &mut Harness<'_, App>, find: &str, with: &str) {
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit(find);
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Replace with:"),
    )
    .set_text_value_accesskit(with);
    h.run();
}

/// #272: Visio's Show ShapeSheet has three targets. A right-click on
/// the empty page offers Show ShapeSheet for the page's sheet; the
/// Developer tab opens the document's sheet and toggles the page's.
#[test]
fn page_and_document_shapesheets_open_from_the_page_and_the_ribbon() {
    use dc_ui::shapesheet::SheetTarget;
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let page = h.state().debug_page_ids()[0];
    let c = h.state().debug_canvas_rect().center();
    click_at(&mut h, c, egui::PointerButton::Secondary);
    assert!(h.query_by_label_contains("Show ShapeSheet").is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.query_by_label_contains("Show ShapeSheet").is_none());
    click_at(&mut h, c, egui::PointerButton::Secondary);
    h.get_by_label_contains("Show ShapeSheet").click();
    h.run();
    assert_eq!(
        h.state().debug_sheet_targets(),
        vec![SheetTarget::Page(page)]
    );
    assert!(
        h.query_all_by_label_contains("ShapeSheet —").count() >= 1,
        "the page's sheet window is up"
    );
    h.get_by_label("Developer").click();
    h.run();
    // #212 (FS-048): the big Show ShapeSheet button opens the dropdown
    // — "Shape" needs a selection, so it is disabled on the empty page,
    // while "Page" and "Document" route the existing sheet toggles.
    h.get_by_label("Show ShapeSheet").click();
    h.run();
    assert!(h.query_by_label("Page").is_some());
    assert!(h.query_by_label("Document").is_some());
    h.get_by_label("Document").click();
    h.run();
    assert_eq!(
        h.state().debug_sheet_targets(),
        vec![SheetTarget::Page(page), SheetTarget::Document]
    );
    h.get_by_label("Show ShapeSheet").click();
    h.run();
    h.get_by_label("Page").click();
    h.run();
    assert_eq!(h.state().debug_sheet_targets(), vec![SheetTarget::Document]);
    // Esc on an open page menu dismisses only the menu; the open
    // sheet window stays (CodeRabbit). Home first: the Developer tab
    // carries its own Show ShapeSheet button.
    h.get_by_label("Home").click();
    h.run();
    assert!(h.query_by_label_contains("Show ShapeSheet").is_none());
    // Clear of the Document sheet window, which now covers the centre.
    let cr = h.state().debug_canvas_rect();
    let free = egui::pos2(cr.left() + 40.0, cr.bottom() - 40.0);
    click_at(&mut h, free, egui::PointerButton::Secondary);
    assert!(h.query_by_label_contains("Show ShapeSheet").is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.query_by_label_contains("Show ShapeSheet").is_none());
    assert_eq!(h.state().debug_sheet_targets(), vec![SheetTarget::Document]);
}

/// #212 (FS-044/DS-019): the Drawing Explorer checkbox opens the
/// left-docked tree; the spec's seven folders render, Foreground
/// Pages expands to the page list, and the footer close dismisses
/// the panel. Read-only navigation — no selection sync (out of
/// contract).
#[test]
fn drawing_explorer_panel_lists_folders_and_closes() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    h.run();
    h.get_by_label("Developer").click();
    h.run();
    // No panel yet — the checkbox is unchecked.
    assert!(h.query_by_label("Foreground Pages").is_none());
    h.get_by_label("Drawing Explorer").click();
    h.run();
    assert!(h.query_by_label("Foreground Pages").is_some());
    assert!(h.query_by_label("Background Pages").is_some());
    assert!(h.query_by_label("Masters").is_some());
    assert!(h.query_by_label("Line Ends").is_some());
    // The page TAB also says Page-1 — the tree's page row is the
    // SECOND control by that label once the folder expands.
    let pages_before = h.query_all_by_label("Page-1").count();
    h.get_by_label("Foreground Pages").click();
    h.run();
    assert_eq!(
        h.query_all_by_label("Page-1").count(),
        pages_before + 1,
        "the expanded folder lists the foreground page"
    );
    // The root row names the document (the blank drawing has no file
    // yet — the Untitled fallback).
    assert!(h.query_by_label("Untitled").is_some());
    // The footer close dismisses the panel.
    h.get_by_label("Close the Drawing Explorer").click();
    h.run();
    assert!(h.query_by_label("Foreground Pages").is_none());
}

/// #210: the Size & Position window edits the primary selection — a
/// typed Width resizes the shape in one undo step; a guarded Width is
/// grayed and never written.
#[test]
fn size_position_window_edits_width_with_undo_and_guard() {
    use egui_kittest::kittest::{By, Queryable};
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, sid) = place_master(&mut h, 2);
    let width_in = |h: &Harness<'_, App>| {
        h.state()
            .debug_cell(page, sid, "Width")
            .and_then(|(v, _)| v.parse::<f64>().ok())
            .unwrap()
    };
    let before = width_in(&h);
    h.get_by_label("View").click();
    h.run();
    // #211: Visio lists Size & Position under Task Panes — the #210
    // standalone button retired with the menu.
    h.get_by_label("Task Panes").click();
    h.run();
    h.get_by_label("Size & Position").click();
    h.run();
    let field = |h: &Harness<'_, App>| {
        h.get(
            By::default()
                .role(egui::Role::TextInput)
                .label("Shape width"),
        )
        .rect()
        .center()
    };
    let at = field(&h);
    click_at(&mut h, at, egui::PointerButton::Primary);
    h.get(
        By::default()
            .role(egui::Role::TextInput)
            .label("Shape width"),
    )
    .set_text_value_accesskit("50");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    let after = width_in(&h);
    assert!(
        (after - 50.0 / 25.4).abs() < 1e-3,
        "Width is 50 mm: {after}"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        (width_in(&h) - before).abs() < 1e-6,
        "one undo step restores the width"
    );

    // A guarded Width: the field is disabled, nothing is written.
    h.state_mut()
        .set_cell_for_test(page, sid, "Width", "1", Some("GUARD(1)"));
    h.run();
    h.run();
    let node = h.get(
        By::default()
            .role(egui::Role::TextInput)
            .label("Shape width"),
    );
    assert!(
        format!("{node:?}").contains("disabled: true"),
        "a guarded Width is grayed"
    );
}

/// #210: a 1-D selection swaps to Begin/End, Length and Angle; a typed
/// Length keeps the begin point and moves the end along the line.
#[test]
fn size_position_window_edits_a_line_length() {
    use egui_kittest::kittest::{By, Queryable};
    let mut h = harness_with_blank();
    h.run();
    h.run();
    let (page, sid) = place_master(&mut h, 2);
    // Make it 1-D: a horizontal line from (1, 2) to (3, 2) in.
    for (n, v) in [
        ("BeginX", "1"),
        ("BeginY", "2"),
        ("EndX", "3"),
        ("EndY", "2"),
    ] {
        h.state_mut().set_cell_for_test(page, sid, n, v, None);
    }
    h.run();
    h.get_by_label("View").click();
    h.run();
    // #211: Visio lists Size & Position under Task Panes — the #210
    // standalone button retired with the menu.
    h.get_by_label("Task Panes").click();
    h.run();
    h.get_by_label("Size & Position").click();
    h.run();
    assert!(
        h.query(
            By::default()
                .role(egui::Role::TextInput)
                .label("X position")
        )
        .is_none(),
        "the 2-D rows gave way"
    );
    let at = h
        .get(
            By::default()
                .role(egui::Role::TextInput)
                .label("Line length"),
        )
        .rect()
        .center();
    click_at(&mut h, at, egui::PointerButton::Primary);
    h.get(
        By::default()
            .role(egui::Role::TextInput)
            .label("Line length"),
    )
    .set_text_value_accesskit("101.6");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    let cell = |n: &str| {
        h.state()
            .debug_cell(page, sid, n)
            .and_then(|(v, _)| v.parse::<f64>().ok())
            .unwrap()
    };
    assert!((cell("BeginX") - 1.0).abs() < 1e-6, "begin stays");
    assert!(
        (cell("EndX") - 5.0).abs() < 1e-3,
        "4 in long: {}",
        cell("EndX")
    );
    assert!((cell("EndY") - 2.0).abs() < 1e-3, "same direction");
}

// #324 phase 5: the Page Setup ▸ Layout and Routing section — the
// line-jump dropdowns write the PageSheet cells through one undo step
// each with the stored-hop reconcile riding the same macro, and the
// Routing group paints Visio's controls disabled (routing proper is
// #225's deferred bulk).
#[test]
fn layout_and_routing_dialog_writes_jump_cells() {
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::debug_page_setup_with_crossing_for_test(),
        );
    h.run();
    assert!(
        h.state()
            .debug_page_sheet_cell_for_test("LineJumpStyle")
            .is_none(),
        "the blank page carries no style cell"
    );
    // The style dropdown shows "Arc  ›"; open it and pick Gap.
    let btn = h
        .get_all_by_label_contains("Arc")
        .filter(|n| n.rect().width() < 120.0)
        .max_by_key(|n| n.rect().min.y as i64)
        .expect("the line jump style dropdown");
    btn.click();
    h.run();
    h.get_by_label("Gap").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_page_sheet_cell_for_test("LineJumpStyle")
            .as_deref(),
        Some("2"),
        "the dropdown wrote LineJumpStyle = 2 (Gap)"
    );
    // The reconcile rode the macro: the stored rows are the gap form.
    assert_eq!(
        h.state().debug_geometry_row_types_for_test(5),
        vec!["MoveTo", "LineTo", "MoveTo", "LineTo"],
        "the gap form landed"
    );
    // One undo restores the absent cell and the straight rows.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        h.state()
            .debug_page_sheet_cell_for_test("LineJumpStyle")
            .is_none(),
        "one undo removed the style cell"
    );
    assert_eq!(
        h.state().debug_geometry_row_types_for_test(5),
        vec!["MoveTo", "LineTo"],
        "the route is back"
    );
    // "Add line jumps to: None" hides the page's jumps — LineJumpCode
    // 0, one more undo step back to shown.
    let btn = h
        .get_all_by_label_contains("Horizontal Lines")
        .filter(|n| n.rect().width() < 140.0)
        .max_by_key(|n| n.rect().min.y as i64)
        .expect("the add-line-jumps-to dropdown");
    btn.click();
    h.run();
    h.get_by_label("None").click();
    h.run();
    assert_eq!(
        h.state()
            .debug_page_sheet_cell_for_test("LineJumpCode")
            .as_deref(),
        Some("0"),
        "None wrote the off switch"
    );
    // The Routing group paints disabled: the Style row's button exists
    // and writes nothing (routing proper is deferred).
    let disabled = h
        .get_all_by_label_contains("Right Angle")
        .max_by_key(|n| n.rect().min.y as i64);
    assert!(disabled.is_some(), "the routing Style control paints");
    assert!(
        h.state()
            .debug_page_sheet_cell_for_test("RouteStyle")
            .is_none(),
        "no routing cell was written"
    );
}

#[test]
fn find_dialog_cycles_matches_and_reports_the_location() {
    use egui_kittest::kittest::Queryable;
    let mut h = find_harness();
    let first = place_shape_with_text(&mut h, "alpha widget");
    let second = place_shape_with_text(&mut h, "beta widget");

    open_find_dialog(&mut h);
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit("widget");
    h.run();

    // Find Next selects the owning shape, in match order, wrapping.
    h.get_by_label("Find Next").click();
    h.run();
    let (page, sel1) = h.state().debug_sel().expect("first match selected");
    assert_eq!(sel1, first, "match order is shape-tree order");
    let (found_page, found_shape) = h
        .state()
        .debug_find_found_in()
        .expect("the status line reports the location");
    // The unnamed-shape fallback (Fluent isolates the number arg —
    // U+2068/9 — so assert the prefix and digit, not the isolation).
    assert!(
        found_shape.starts_with("Sheet.") && found_shape.contains('1'),
        "an unnamed shape shows the fallback: {found_shape:?}"
    );
    assert!(!found_page.is_empty(), "the page name rides along");

    h.get_by_label("Find Next").click();
    h.run();
    assert_eq!(h.state().debug_sel().map(|(_, s)| s), Some(second));

    // Past the last match, Find Next WRAPS to the first.
    h.get_by_label("Find Next").click();
    h.run();
    assert_eq!(h.state().debug_sel().map(|(_, s)| s), Some(first));
    assert_eq!(page, h.state().debug_sel().unwrap().0);

    // Cancel closes the modeless window.
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().debug_find_found_in().is_some(), "state survives");
}

#[test]
fn find_dialog_reports_a_miss_in_the_status_area() {
    use egui_kittest::kittest::Queryable;
    // The standard 1280px harness ON PURPOSE (the PR review round):
    // the Editing group sits past the row's edge at this width — the
    // scroll arrows (observed Visio: the row scrolls once it no
    // longer fits) must walk it into reach.
    let mut h = find_harness_with_width(1280.0);
    place_shape_with_text(&mut h, "nothing to see");

    // Walk the row right until the Editing group is on screen.
    for _ in 0..10 {
        // Walk the row right until the Editing group is on screen.
        // (Click-by-position: the query's borrow outlives the
        // click.)
        let pos = h
            .query_all_by_label_contains("Scroll right")
            .next()
            .map(|a| a.rect().center());
        match pos {
            Some(p) => {
                click_at(&mut h, p, egui::PointerButton::Primary);
                h.run();
            }
            None => break,
        }
    }
    open_find_dialog(&mut h);
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit("see");
    h.run();
    h.get_by_label("Find Next").click();
    h.run();
    assert!(
        h.state().debug_find_found_in().is_some(),
        "the hit lands first"
    );

    // A query nothing matches reports in the status area.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit("absent");
    h.run();
    h.get_by_label("Find Next").click();
    h.run();
    assert!(h.state().debug_find_not_found());
    assert!(h.state().debug_find_found_in().is_none());
}

/// Selection scope keeps the selection the search started from: Find
/// Next's own navigation must not re-scope the search to the single
/// shape it just selected (the cycle reaches every selected shape).
#[test]
fn find_dialog_selection_scope_cycles_all_selected_shapes() {
    use egui_kittest::kittest::Queryable;
    let mut h = find_harness();
    let first = place_shape_with_text(&mut h, "alpha token");
    // The second shape lands clear of the first (the helper always
    // drops at the canvas center, where it would cover shape one).
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center() + egui::vec2(150.0, 0.0);
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, second) = h.state().debug_sel().expect("placed shape selected");
    h.state_mut()
        .debug_set_shape_text_for_test(second, "beta token");
    h.run();
    // Multi-select both: click the first, shift-click the second.
    let fc = h.state().debug_shape_screen_rect(first).unwrap().center();
    click_at(&mut h, fc, egui::PointerButton::Primary);
    h.run();
    let sc = h.state().debug_shape_screen_rect(second).unwrap().center();
    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    h.event(egui::Event::ModifiersChanged(shift));
    h.hover_at(sc);
    h.event(egui::Event::PointerButton {
        pos: sc,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: shift,
    });
    h.event(egui::Event::PointerButton {
        pos: sc,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: shift,
    });
    h.run();
    assert_eq!(
        h.state().debug_sel_set_len(),
        2,
        "both shapes selected before the search"
    );

    open_find_dialog(&mut h);
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit("token");
    h.run();
    h.get_by_label("Selection").click();
    h.run();

    h.get_by_label("Find Next").click();
    h.run();
    assert_eq!(h.state().debug_sel().map(|(_, s)| s), Some(first));
    h.get_by_label("Find Next").click();
    h.run();
    assert_eq!(
        h.state().debug_sel().map(|(_, s)| s),
        Some(second),
        "the cycle reaches the second SELECTED shape despite the first Find Next selecting only the first"
    );
}

#[test]
fn replace_dialog_replaces_the_current_match_then_advances() {
    use egui_kittest::kittest::Queryable;
    let mut h = find_harness();
    let first = place_shape_with_text(&mut h, "alpha token");
    let second = place_shape_with_text(&mut h, "beta token");

    open_replace_dialog(&mut h);
    fill_replace_fields(&mut h, "token", "mark");

    // Find Next highlights the first match; Replace then replaces it
    // and automatically finds the next (the selection advances).
    h.get_by_label("Find Next").click();
    h.run();
    assert_eq!(h.state().debug_sel().map(|(_, s)| s), Some(first));
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Replace"),
    )
    .click();
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(first).as_deref(),
        Some("alpha mark"),
        "the current match was replaced"
    );
    assert_eq!(
        h.state().debug_sel().map(|(_, s)| s),
        Some(second),
        "Replace advanced to the next match"
    );
    // Replacing the last match reports no further match (spec 3 has
    // no status area; the status bar carries it).
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Replace"),
    )
    .click();
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(second).as_deref(),
        Some("beta mark")
    );

    // One undo per Replace: two undos restore both texts exactly.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(second).as_deref(),
        Some("beta token")
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(first).as_deref(),
        Some("alpha token")
    );
}

#[test]
fn replace_all_sweeps_every_match_in_one_undo_step() {
    use egui_kittest::kittest::Queryable;
    let mut h = find_harness();
    let first = place_shape_with_text(&mut h, "token one token");
    let second = place_shape_with_text(&mut h, "token two");

    open_replace_dialog(&mut h);
    fill_replace_fields(&mut h, "token", "mark");
    h.get_by_label("Replace All").click();
    h.run();

    assert_eq!(
        h.state().debug_shape_plain_text(first).as_deref(),
        Some("mark one mark"),
        "both spans inside one text replace"
    );
    assert_eq!(
        h.state().debug_shape_plain_text(second).as_deref(),
        Some("mark two")
    );
    // The sweep's count reports on the status bar (spec 3 has no
    // dialog status area).
    assert!(
        h.state().debug_status().contains("3"),
        "{}",
        h.state().debug_status()
    );

    // ONE undo restores the exact prior state of every shape.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(first).as_deref(),
        Some("token one token")
    );
    assert_eq!(
        h.state().debug_shape_plain_text(second).as_deref(),
        Some("token two")
    );
}

/// The review round's stale-current and resume regressions
/// (CodeRabbit on phase 3): a query change never splices the old
/// match's span, and replacing a shape's only match continues
/// FORWARD to the next shape instead of wrapping to the first.
#[test]
fn replace_dialog_stale_current_and_forward_resume() {
    use egui_kittest::kittest::Queryable;
    let mut h = find_harness();
    let a = place_shape_with_text(&mut h, "alpha token");
    // The second shape lands clear of the first (the helper drops at
    // the canvas center, where it would cover shape one).
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center() + egui::vec2(150.0, 0.0);
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    let (_, b) = h.state().debug_sel().expect("placed shape selected");
    h.state_mut().debug_set_shape_text_for_test(b, "beta token");
    let to2 = h.state().debug_canvas_rect().center() + egui::vec2(-150.0, 60.0);
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to2, egui::PointerButton::Primary);
    let (_, c) = h.state().debug_sel().expect("placed shape selected");
    h.state_mut()
        .debug_set_shape_text_for_test(c, "gamma token");
    h.run();

    open_replace_dialog(&mut h);
    fill_replace_fields(&mut h, "token", "mark");

    // A: Find Next highlights, Replace rewrites and advances to B.
    h.get_by_label("Find Next").click();
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Replace"),
    )
    .click();
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(a).as_deref(),
        Some("alpha mark")
    );
    assert_eq!(h.state().debug_sel().map(|(_, s)| s), Some(b));

    // B: replacing its ONLY match must continue FORWARD to C — not
    // wrap back to A's already-replaced text.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Replace"),
    )
    .click();
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(b).as_deref(),
        Some("beta mark")
    );
    assert_eq!(
        h.state().debug_sel().map(|(_, s)| s),
        Some(c),
        "the resume continues to the next shape after the replaced one"
    );

    // Stale current: change the QUERY to something absent — the next
    // Replace click may not splice the previous match's span; it
    // behaves as Find Next and reports the miss.
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::TextInput)
            .label("Find what:"),
    )
    .set_text_value_accesskit("absent");
    h.run();
    h.get(
        egui_kittest::kittest::By::default()
            .role(egui::Role::Button)
            .label("Replace"),
    )
    .click();
    h.run();
    assert_eq!(
        h.state().debug_shape_plain_text(c).as_deref(),
        Some("gamma token"),
        "a stale current match never splices after a query change"
    );
}

/// Round 2 review (F3): a DELETED canonical `Property.Owner` claims
/// its name ahead of a live legacy `Prop.Owner` — the Shape Data
/// dialog's effective view shows no Owner field (the tombstone is
/// terminal, exactly as Find's claim order treats it), while a LIVE
/// canonical row keeps displaying.
#[test]
fn shape_data_tombstone_claims_its_name_over_a_live_legacy_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = common::shape_data_tombstone_package(dir.path());
    let app = App::with_doc(&path);
    assert!(app.debug_doc_open(), "the fixture document opens");
    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            app,
        );
    h.run();
    assert_eq!(
        h.state().debug_prop_value_for_test(1, "Owner"),
        None,
        "the canonical tombstone suppresses the live legacy row (and its own cache)"
    );
    assert_eq!(
        h.state().debug_prop_value_for_test(1, "Title"),
        Some("live title".into()),
        "a live canonical row still displays"
    );
}
