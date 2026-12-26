//! kittest coverage for native table shapes (#475, #135 wave 1) — the
//! grid-coherence guards at the real gesture sites. Opens at S4 with
//! the drag-arm guard (`pointer.rs`): a member drag-move refuses at
//! ARM time with its status note and changes nothing, a multi-drag
//! whose set contains a cell never arms either, and the whole table
//! keeps its ordinary group move (the group is not its own member).
//! S5 adds the member-delete guard (`editops.rs`): a cell delete —
//! single or inside a multi-delete — refuses with its note and
//! changes nothing, while the whole table still deletes as a group.
//! S6 adds the member-resize guard (`resize_core`): a cell resize —
//! corner handle or Size & Position panel, one commit for both —
//! refuses with its note, while the whole table still resizes as a
//! group with its members scaling along. S7 adds the mixed-selection
//! note (a drag set holding a cell AND an outside shape gets the
//! deselect-first note) and the container-carry partition: a table in
//! a carry set moves whole with its members riding the frame, while
//! grid-owned cells never ride a container move. S8 adds the one-way
//! break: ungrouping a table flattens it into bare cell rectangles
//! and reports it, while an ordinary group keeps the plain label.
//! S9 adds the corner-resize re-sync: the whole-table resize — and a
//! resize of any ordinary group holding a table — scales the members
//! AND recomputes the grid's lane rows to the same factors, one undo
//! step reverting frame, members and metadata together. S10 adds the
//! effective-lock cancellation: an axis an EFFECTIVE `LockWidth` /
//! `LockHeight` guards (on the table or any member, local or
//! inherited) keeps its lanes verbatim — scaled metadata would
//! describe a grid the locked geometry cannot match.

mod common;

use dc_ui::app::App;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

fn table_harness() -> Harness<'static, App> {
    dc_ui::svgimg::pin_determinism_for_tests();
    common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        // #203 review: the settle-gate repaint (#124 item 6.2) keeps
        // frames alive until the zoom bucket holds — the fit-settle
        // after the insert trips it, so give run() the steps it needs.
        .with_max_steps(16)
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            // `with_blank` builds the document synchronously (File →
            // New's headless path), so the insert has its page right
            // away — `with_doc(path)` opens asynchronously.
            App::with_blank(),
        )
}

/// A blank shell with a centred 2×3 table inserted (and selected —
/// the plain insert selects it). Returns (page_id, table_id).
fn harness_with_table() -> (Harness<'static, App>, i64, i64) {
    let mut h = table_harness();
    h.run();
    h.run();
    h.state_mut().debug_insert_table_for_test(2, 3);
    h.run();
    let (page_id, tid) = h
        .state()
        .debug_sel()
        .expect("the plain insert selects the table");
    (h, page_id, tid)
}

fn shape_center(h: &Harness<'_, App>, sid: i64) -> egui::Pos2 {
    h.state()
        .debug_shape_screen_rect_for_test(sid)
        .map(|r| r.center())
        .unwrap_or_else(|| panic!("screen rect for shape {sid}"))
}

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

/// Shift-click (multi-select, GitHub #26's idiom).
fn shift_click_at(h: &mut Harness<'_, App>, pos: egui::Pos2) {
    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    h.event(egui::Event::ModifiersChanged(shift));
    h.hover_at(pos);
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: shift,
    });
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: shift,
    });
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
}

/// A natural press-drag-release across frames (the #59 gesture shape;
/// see `drag_naturally` in `interactions/main.rs`).
fn drag_naturally(h: &mut Harness<'_, App>, from: egui::Pos2, by: egui::Vec2) {
    let b = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.hover_at(from);
    h.event(b(from, true));
    h.run();
    for t in [0.25, 0.5, 0.75, 1.0] {
        h.hover_at(from + by * t);
        h.run();
    }
    h.event(b(from + by, false));
    h.run();
}

/// Menu rows carry their label with leading padding (`ctx_item`
/// prefixes "  "), so queries match by containment. The Group ▸ flyout
/// row is the topmost chevron row inside the menu; the submenu opens
/// beside it, so an item is a matching node OUTSIDE the menu and below
/// its top (the same shape `group_edit.rs` walks). The TOPMOST such
/// node is the item: the flyout lists Group, Ungroup, Open — a
/// needle like "Group" also matches the Open row below it.
fn click_group_flyout_item(h: &mut Harness<'static, App>, tid: i64, needle: &str) {
    let center = shape_center(h, tid);
    click_at(h, center, egui::PointerButton::Secondary);
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    let row = h
        .get_all_by_label_contains("›")
        .filter(|n| n.rect().height() < 30.0)
        .find(|n| menu.expand(2.0).contains_rect(n.rect()))
        .expect("Group ▸ flyout row inside the menu");
    row.click();
    h.run();
    let leaked: &'static str = Box::leak(needle.to_string().into_boxed_str());
    h.get_all_by_label_contains(leaked)
        .filter(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .min_by_key(|n| n.rect().min.y as i64)
        .unwrap_or_else(|| panic!("{needle} flyout item"))
        .click();
    h.run();
}

/// Enter group-edit mode on `tid` through the real menu gesture.
fn open_group_edit(h: &mut Harness<'static, App>, tid: i64) {
    click_group_flyout_item(h, tid, &format!("Group.{tid}"));
}

fn cell_of(h: &Harness<'_, App>, page_id: i64, sid: i64, name: &str) -> f64 {
    h.state()
        .debug_cell(page_id, sid, name)
        .and_then(|(v, _)| v.parse::<f64>().ok())
        .unwrap_or_else(|| panic!("{name} resolves on shape {sid}"))
}

/// A table group's lane row Value by name (`RowH.<i>` / `ColW.<j>`),
/// as its written string (S9's undo assertions compare it verbatim).
fn lane_row(h: &Harness<'_, App>, page_id: i64, sid: i64, row: &str) -> String {
    h.state()
        .debug_user_row(page_id, sid, row)
        .unwrap_or_else(|| panic!("lane row {row} reads on shape {sid}"))
}

#[test]
fn dragging_a_table_cell_refuses_at_arm_time() {
    let (mut h, page_id, tid) = harness_with_table();
    open_group_edit(&mut h, tid);
    assert_eq!(
        h.state().debug_group_edit(),
        vec![tid],
        "the table is open for editing"
    );

    // Member (0,0) is the first row-major id after the group.
    let cell = tid + 1;
    let (px0, py0) = (
        cell_of(&h, page_id, cell, "PinX"),
        cell_of(&h, page_id, cell, "PinY"),
    );
    let undo0 = h.state().debug_undo_len();

    let from = shape_center(&h, cell);
    drag_naturally(&mut h, from, egui::vec2(60.0, 40.0));

    let status = h.state().debug_status().to_string();
    assert!(
        status.contains("cell move refused"),
        "the member drag raises its refusal note: {status}"
    );
    assert_eq!(
        (
            cell_of(&h, page_id, cell, "PinX"),
            cell_of(&h, page_id, cell, "PinY")
        ),
        (px0, py0),
        "the cell's grid-owned position is untouched"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0,
        "the refused drag commits nothing"
    );
}

#[test]
fn undo_mid_drag_cannot_move_a_restored_tables_cell() {
    // S12 closing round: the commit rechecks membership — undo runs
    // MID-GESTURE (`do_undo` never cancels a live drag) and can
    // restore a table around a shape whose press cleared it (an
    // undone ungroup), so the release refuses exactly like the arm
    // would have.
    let (mut h, page_id, tid) = harness_with_table();
    let cell = tid + 1;
    let undo0 = h.state().debug_undo_len();
    // Flatten the table first: the press must clear the arm check.
    click_group_flyout_item(&mut h, tid, "Ungroup");
    assert!(
        h.state().debug_shape_page_rect(tid).is_none(),
        "the table is flattened for the press to clear"
    );

    // Press a former cell (a free top-level shape now), move, and —
    // with the pointer still held — undo the ungroup.
    let from = shape_center(&h, cell);
    let b = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let by = egui::vec2(60.0, 40.0);
    h.hover_at(from);
    h.event(b(from, true));
    h.run();
    for t in [0.25, 0.5, 0.75] {
        h.hover_at(from + by * t);
        h.run();
    }
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        h.state().debug_shape_page_rect(tid).is_some(),
        "the mid-drag undo restored the table around the dragged shape"
    );
    // The restored member's grid-owned (group-local) pin — the
    // baseline the refusal must leave untouched (the flatten had
    // rewritten it into the page frame, so the pre-ungroup value is
    // not the comparison).
    let (px1, py1) = (
        cell_of(&h, page_id, cell, "PinX"),
        cell_of(&h, page_id, cell, "PinY"),
    );

    // Release: the commit re-resolves membership and refuses.
    h.event(b(from + by, false));
    h.run();

    let status = h.state().debug_status().to_string();
    assert!(
        status.contains("cell move refused"),
        "the restored member's drag refuses at commit: {status}"
    );
    assert_eq!(
        (
            cell_of(&h, page_id, cell, "PinX"),
            cell_of(&h, page_id, cell, "PinY")
        ),
        (px1, py1),
        "nothing moved — the grid owns the restored cell's position"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0,
        "the refusal commits nothing (the ungroup's undo already ran)"
    );
}

#[test]
fn multi_drag_containing_a_cell_never_arms() {
    let (mut h, page_id, tid) = harness_with_table();
    open_group_edit(&mut h, tid);

    // Select two cells: the drag set contains a cell, so the press on
    // the first must not arm a move of either.
    let (a, b) = (tid + 1, tid + 2);
    let (at, bt) = (shape_center(&h, a), shape_center(&h, b));
    click_at(&mut h, at, egui::PointerButton::Primary);
    shift_click_at(&mut h, bt);
    assert_eq!(h.state().debug_sel_set_len(), 2, "both cells selected");

    let pins0: Vec<(f64, f64)> = [a, b]
        .iter()
        .map(|&s| {
            (
                cell_of(&h, page_id, s, "PinX"),
                cell_of(&h, page_id, s, "PinY"),
            )
        })
        .collect();
    let undo0 = h.state().debug_undo_len();

    let from = shape_center(&h, a);
    drag_naturally(&mut h, from, egui::vec2(50.0, 35.0));

    let status = h.state().debug_status().to_string();
    assert!(
        status.contains("cell move refused"),
        "the multi-drag raises the same refusal note: {status}"
    );
    let pins1: Vec<(f64, f64)> = [a, b]
        .iter()
        .map(|&s| {
            (
                cell_of(&h, page_id, s, "PinX"),
                cell_of(&h, page_id, s, "PinY"),
            )
        })
        .collect();
    assert_eq!(pins1, pins0, "no cell in the set moved");
    assert_eq!(
        h.state().debug_undo_len(),
        undo0,
        "the unarmed drag commits nothing"
    );
}

#[test]
fn the_whole_table_still_moves_as_a_group() {
    // Negative control for the guard's predicate: the table group is
    // not its own member, so a page-level drag of it stays an
    // ordinary group move (the representation's inherited semantics).
    let (mut h, _page_id, tid) = harness_with_table();
    let member = tid + 1;
    let undo0 = h.state().debug_undo_len();
    let rect0 =
        |h: &Harness<'_, App>, s: i64| h.state().debug_shape_page_rect(s).expect("page rect");
    let (t0, m0) = (rect0(&h, tid), rect0(&h, member));

    // The page-level hit walk never descends into groups: pressing
    // the table's centre hits the GROUP. Members live in the group's
    // local frame, so the comparison is page space, not cell pins.
    let from = shape_center(&h, tid);
    drag_naturally(&mut h, from, egui::vec2(70.0, 45.0));

    let (tdx, tdy) = (rect0(&h, tid).0 - t0.0, rect0(&h, tid).1 - t0.1);
    let (mdx, mdy) = (rect0(&h, member).0 - m0.0, rect0(&h, member).1 - m0.1);
    assert!(tdx.abs() > 1e-4 && tdy.abs() > 1e-4, "the table moved");
    assert!(
        (tdx - mdx).abs() < 1e-6 && (tdy - mdy).abs() < 1e-6,
        "the members moved with the frame: table ({tdx:.4},{tdy:.4}) vs member ({mdx:.4},{mdy:.4})"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0 + 1,
        "the whole-table move is one undo step"
    );
    let status = h.state().debug_status().to_string();
    assert!(
        !status.contains("cell move refused"),
        "the whole-table move is not refused: {status}"
    );
}

#[test]
fn deleting_a_table_cell_refuses_with_its_note() {
    let (mut h, page_id, tid) = harness_with_table();
    open_group_edit(&mut h, tid);

    // Member (0,0) is the first row-major id after the group; the
    // click selects it, then Del arrives at `delete_selection`.
    let cell = tid + 1;
    let cell_center = shape_center(&h, cell);
    click_at(&mut h, cell_center, egui::PointerButton::Primary);
    assert_eq!(
        h.state().debug_sel(),
        Some((page_id, cell)),
        "the click selects the cell"
    );
    let (px0, py0) = (
        cell_of(&h, page_id, cell, "PinX"),
        cell_of(&h, page_id, cell, "PinY"),
    );
    let undo0 = h.state().debug_undo_len();

    h.key_press(egui::Key::Delete);
    h.run();

    let status = h.state().debug_status().to_string();
    assert!(
        status.contains("cell delete refused"),
        "the member delete raises its refusal note: {status}"
    );
    assert_eq!(
        (
            cell_of(&h, page_id, cell, "PinX"),
            cell_of(&h, page_id, cell, "PinY")
        ),
        (px0, py0),
        "the cell survives untouched"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0,
        "the refused delete commits nothing"
    );
    assert_eq!(
        h.state().debug_sel(),
        Some((page_id, cell)),
        "a refused delete keeps the selection"
    );
}

#[test]
fn multi_delete_containing_a_cell_refuses_wholesale() {
    let (mut h, _page_id, tid) = harness_with_table();
    open_group_edit(&mut h, tid);

    // Two cells selected: the delete must not strip some shapes and
    // leave the grid half-intact — nothing in the set goes.
    let (a, b) = (tid + 1, tid + 2);
    let (at, bt) = (shape_center(&h, a), shape_center(&h, b));
    click_at(&mut h, at, egui::PointerButton::Primary);
    shift_click_at(&mut h, bt);
    assert_eq!(h.state().debug_sel_set_len(), 2, "both cells selected");
    let undo0 = h.state().debug_undo_len();

    h.key_press(egui::Key::Delete);
    h.run();

    let status = h.state().debug_status().to_string();
    assert!(
        status.contains("cell delete refused"),
        "the multi-delete raises the same refusal note: {status}"
    );
    for s in [a, b] {
        assert!(
            h.state().debug_shape_page_rect(s).is_some(),
            "cell {s} survives the refused multi-delete"
        );
    }
    assert_eq!(
        h.state().debug_undo_len(),
        undo0,
        "the refused multi-delete commits nothing"
    );
}

#[test]
fn the_whole_table_still_deletes_as_a_group() {
    // Negative control for the guard's predicate: the table group is
    // not its own member, so a page-level Del on it stays an ordinary
    // group delete — the whole table goes in one undo step.
    let (mut h, _page_id, tid) = harness_with_table();
    let undo0 = h.state().debug_undo_len();

    // The page-level hit walk never descends into groups: pressing
    // the table's centre hits the GROUP (the S4 control's premise).
    let table_center = shape_center(&h, tid);
    click_at(&mut h, table_center, egui::PointerButton::Primary);
    h.key_press(egui::Key::Delete);
    h.run();

    assert!(
        h.state().debug_shape_page_rect(tid).is_none(),
        "the whole-table delete removed the group"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0 + 1,
        "the whole-table delete is one undo step"
    );
    let status = h.state().debug_status().to_string();
    assert!(
        !status.contains("cell delete refused"),
        "the whole-table delete is not refused: {status}"
    );
}

#[test]
fn resizing_a_table_cell_refuses_with_its_note() {
    let (mut h, page_id, tid) = harness_with_table();
    open_group_edit(&mut h, tid);

    // Member (0,0) selected in the mode, then its bottom-right
    // handle drags — the gesture lands in `resize_core`, which the
    // Size & Position panel shares, so one refusal covers both arms.
    let cell = tid + 1;
    let cell_center = shape_center(&h, cell);
    click_at(&mut h, cell_center, egui::PointerButton::Primary);
    assert_eq!(
        h.state().debug_sel(),
        Some((page_id, cell)),
        "the click selects the cell"
    );
    let (w0, h0) = (
        cell_of(&h, page_id, cell, "Width"),
        cell_of(&h, page_id, cell, "Height"),
    );
    let undo0 = h.state().debug_undo_len();

    let br = h
        .state()
        .debug_sel_br_corner()
        .expect("the cell has resize handles in the mode");
    drag_naturally(&mut h, br, egui::vec2(40.0, 30.0));

    let status = h.state().debug_status().to_string();
    assert!(
        status.contains("cell resize refused"),
        "the member resize raises its refusal note: {status}"
    );
    assert_eq!(
        (
            cell_of(&h, page_id, cell, "Width"),
            cell_of(&h, page_id, cell, "Height")
        ),
        (w0, h0),
        "the cell's grid-owned size is untouched"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0,
        "the refused resize commits nothing"
    );
    assert_eq!(
        h.state().debug_sel(),
        Some((page_id, cell)),
        "a refused resize keeps the selection"
    );
}

#[test]
fn the_whole_table_still_resizes_as_a_group() {
    // Negative control for the guard's predicate: the table group is
    // not its own member, so a page-level corner drag on it stays an
    // ordinary group resize — the frame grows and the members scale
    // with it (the lane re-sync S9's own cases below assert).
    let (mut h, page_id, tid) = harness_with_table();
    let member = tid + 1;
    let table_center = shape_center(&h, tid);
    click_at(&mut h, table_center, egui::PointerButton::Primary);
    let (w0, h0, mw0) = (
        cell_of(&h, page_id, tid, "Width"),
        cell_of(&h, page_id, tid, "Height"),
        cell_of(&h, page_id, member, "Width"),
    );
    let undo0 = h.state().debug_undo_len();

    let br = h
        .state()
        .debug_sel_br_corner()
        .expect("the table has resize handles");
    drag_naturally(&mut h, br, egui::vec2(60.0, 45.0));

    let (w1, h1, mw1) = (
        cell_of(&h, page_id, tid, "Width"),
        cell_of(&h, page_id, tid, "Height"),
        cell_of(&h, page_id, member, "Width"),
    );
    assert!(
        w1 > w0 * 1.1 && h1 > h0 * 1.1,
        "the table grew: {w0:.3}x{h0:.3} -> {w1:.3}x{h1:.3}"
    );
    assert!(
        mw1 > mw0 * 1.1,
        "the members scale with the frame: {mw0:.3} -> {mw1:.3}"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0 + 1,
        "the whole-table resize is one undo step"
    );
    let status = h.state().debug_status().to_string();
    assert!(
        !status.contains("cell resize refused"),
        "the whole-table resize is not refused: {status}"
    );
}

#[test]
fn mixed_selection_names_the_deselect_first_note() {
    // S7: a drag set holding a cell AND shapes outside every table
    // gets its own deselect-first note — the plain grid-owned note is
    // for cell-only drags. The mixed state arises for real: a cell
    // selected in group edit survives the exit (the exit never
    // touches the selection), and a shift-click adds a page shape.
    let (mut h, page_id, tid) = harness_with_table();
    open_group_edit(&mut h, tid);
    let cell = tid + 1;
    let cell_center = shape_center(&h, cell);
    click_at(&mut h, cell_center, egui::PointerButton::Primary);
    assert_eq!(
        h.state().debug_sel(),
        Some((page_id, cell)),
        "the click selects the cell"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.state().debug_group_edit().is_empty(),
        "group edit closed; the cell selection survives"
    );

    let rect = h
        .state_mut()
        .debug_add_rect_for_test((1.0, 1.0), (0.5, 0.5));
    h.run();
    let rect_center = shape_center(&h, rect);
    shift_click_at(&mut h, rect_center);
    assert_eq!(
        h.state().debug_sel_set_len(),
        2,
        "the cell and the rect are both selected"
    );

    let (rx0, ry0) = (
        cell_of(&h, page_id, rect, "PinX"),
        cell_of(&h, page_id, rect, "PinY"),
    );
    let (px0, py0) = (
        cell_of(&h, page_id, cell, "PinX"),
        cell_of(&h, page_id, cell, "PinY"),
    );
    let undo0 = h.state().debug_undo_len();

    // Drag the RECT (a selected non-member): the retained cell leaks
    // into the drag set, so the press refuses with the deselect-first
    // note.
    let from = shape_center(&h, rect);
    drag_naturally(&mut h, from, egui::vec2(60.0, 40.0));

    let status = h.state().debug_status().to_string();
    assert!(
        status.contains("deselect"),
        "the mixed selection raises the deselect-first note: {status}"
    );
    assert!(
        !status.contains("cell move refused"),
        "the plain cell note is for cell-only drags: {status}"
    );
    assert_eq!(
        (
            cell_of(&h, page_id, rect, "PinX"),
            cell_of(&h, page_id, rect, "PinY")
        ),
        (rx0, ry0),
        "the rect did not move"
    );
    assert_eq!(
        (
            cell_of(&h, page_id, cell, "PinX"),
            cell_of(&h, page_id, cell, "PinY")
        ),
        (px0, py0),
        "the cell's grid-owned position is untouched"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0,
        "the refused drag commits nothing"
    );
}

#[test]
fn container_move_carries_a_whole_table_without_touching_the_grid() {
    // S7 negative control for the carry partition: a container whose
    // carry set holds the TABLE (not a cell) moves it whole — the
    // members ride their group frame, their grid-local pins never
    // change, and no skip note fires. The membership row is the state
    // a wrap or an opened file materializes.
    let (mut h, page_id, tid) = harness_with_table();
    let cont = h
        .state_mut()
        .debug_add_rect_for_test((1.0, 1.0), (0.5, 0.5));
    h.run();
    h.state_mut()
        .debug_set_container_membership_for_test(page_id, tid, cont);
    h.run();
    assert_eq!(
        h.state().debug_container_members_for_test(cont),
        vec![tid],
        "the table is the container's member"
    );

    let member = tid + 1;
    let rect0 =
        |h: &Harness<'_, App>, s: i64| h.state().debug_shape_page_rect(s).expect("page rect");
    let (t0, m0) = (rect0(&h, tid), rect0(&h, member));
    let (px0, py0) = (
        cell_of(&h, page_id, member, "PinX"),
        cell_of(&h, page_id, member, "PinY"),
    );
    let undo0 = h.state().debug_undo_len();

    let from = shape_center(&h, cont);
    drag_naturally(&mut h, from, egui::vec2(70.0, 45.0));

    let (tdx, tdy) = (rect0(&h, tid).0 - t0.0, rect0(&h, tid).1 - t0.1);
    let (mdx, mdy) = (rect0(&h, member).0 - m0.0, rect0(&h, member).1 - m0.1);
    assert!(tdx.abs() > 1e-4 && tdy.abs() > 1e-4, "the table carried");
    assert!(
        (tdx - mdx).abs() < 1e-6 && (tdy - mdy).abs() < 1e-6,
        "the members rode the frame: table ({tdx:.4},{tdy:.4}) vs member ({mdx:.4},{mdy:.4})"
    );
    assert_eq!(
        (
            cell_of(&h, page_id, member, "PinX"),
            cell_of(&h, page_id, member, "PinY")
        ),
        (px0, py0),
        "grid-local member pins are untouched"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0 + 1,
        "the carry commits as one undo step"
    );
    let status = h.state().debug_status().to_string();
    assert!(
        status.contains("move container and members"),
        "the carry commits under its own label: {status}"
    );
    assert!(
        !status.contains("skipped"),
        "no cells in the carry set, no skip note: {status}"
    );
}

#[test]
fn ungrouping_a_table_flattens_it_with_the_one_way_note() {
    // S8: the break is one-way — `UngroupShape` removes the group
    // sheet, and the grid's `User` rows go with it, leaving bare cell
    // rectangles; the note reports it, and only on success. The flatten
    // itself is the plain group semantics (the negative control below
    // keeps ordinary groups on the plain label).
    let (mut h, _page_id, tid) = harness_with_table();
    let members: Vec<i64> = (tid + 1..=tid + 6).collect();
    let undo0 = h.state().debug_undo_len();

    click_group_flyout_item(&mut h, tid, "Ungroup");

    let status = h.state().debug_status().to_string();
    assert!(
        status.contains("table ungrouped"),
        "the one-way note reports the flatten: {status}"
    );
    assert!(
        h.state().debug_shape_page_rect(tid).is_none(),
        "the table group is gone — its grid rows with it"
    );
    for m in &members {
        assert!(
            h.state().debug_shape_page_rect(*m).is_some(),
            "cell {m} survives as a bare rectangle"
        );
    }
    assert_eq!(
        h.state().debug_undo_len(),
        undo0 + 1,
        "the break is one undo step"
    );
    // One-way forward only: the undo machinery is intact, and one
    // Ctrl+Z restores the group verbatim (members re-nested).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert!(
        h.state().debug_shape_page_rect(tid).is_some(),
        "undo restores the table whole"
    );
}

#[test]
fn ungrouping_an_ordinary_group_keeps_the_plain_label() {
    // S8 negative control: the note keys on `is_table` — an ordinary
    // group breaks with its plain label and no table note, while a
    // table sits elsewhere on the page (the predicate is about the
    // ungrouped shape, never about the page).
    let (mut h, _page_id, _tid) = harness_with_table();
    // Two plain rectangles clear of the centred table.
    let r1 = h
        .state_mut()
        .debug_add_rect_for_test((1.0, 1.0), (0.5, 0.5));
    h.run();
    let r2 = h
        .state_mut()
        .debug_add_rect_for_test((2.0, 1.0), (0.5, 0.5));
    h.run();
    let (r1c, r2c) = (shape_center(&h, r1), shape_center(&h, r2));
    click_at(&mut h, r1c, egui::PointerButton::Primary);
    shift_click_at(&mut h, r2c);
    assert_eq!(h.state().debug_sel_set_len(), 2, "both rects selected");

    click_group_flyout_item(&mut h, r1, "Group");
    let (_, gid) = h.state().debug_sel().expect("the group is selected");
    assert!(
        h.state().debug_shape_page_rect(gid).is_some(),
        "the ordinary group landed"
    );
    let undo0 = h.state().debug_undo_len();

    click_group_flyout_item(&mut h, gid, "Ungroup");

    let status = h.state().debug_status().to_string();
    assert!(
        !status.contains("table ungrouped"),
        "an ordinary group breaks with no table note: {status}"
    );
    assert!(
        h.state().debug_shape_page_rect(gid).is_none(),
        "the ordinary group is gone"
    );
    for r in [r1, r2] {
        assert!(
            h.state().debug_shape_page_rect(r).is_some(),
            "rect {r} is back top-level"
        );
    }
    assert_eq!(
        h.state().debug_undo_len(),
        undo0 + 1,
        "the break is one undo step"
    );
}

#[test]
fn corner_resizing_the_whole_table_scales_lanes_with_the_frame() {
    // S9: the whole-table resize re-syncs the grid metadata — the
    // members' literal Xform scaled by the frame's factors, and the
    // lane rows follow (`RowH.*` × ky, `ColW.*` × kx) in the same
    // Macro, so one undo reverts frame, members and metadata together.
    let (mut h, page_id, tid) = harness_with_table();
    let member = tid + 1;
    let table_center = shape_center(&h, tid);
    click_at(&mut h, table_center, egui::PointerButton::Primary);
    let (w0, h0, mw0, mh0) = (
        cell_of(&h, page_id, tid, "Width"),
        cell_of(&h, page_id, tid, "Height"),
        cell_of(&h, page_id, member, "Width"),
        cell_of(&h, page_id, member, "Height"),
    );
    let (rh0s, cw0s) = (
        lane_row(&h, page_id, tid, "RowH.0"),
        lane_row(&h, page_id, tid, "ColW.0"),
    );
    let undo0 = h.state().debug_undo_len();

    let br = h
        .state()
        .debug_sel_br_corner()
        .expect("the table has resize handles");
    drag_naturally(&mut h, br, egui::vec2(60.0, 45.0));

    let (w1, h1, mw1, mh1) = (
        cell_of(&h, page_id, tid, "Width"),
        cell_of(&h, page_id, tid, "Height"),
        cell_of(&h, page_id, member, "Width"),
        cell_of(&h, page_id, member, "Height"),
    );
    let (kx, ky) = (w1 / w0, h1 / h0);
    assert!(
        w1 > w0 * 1.1 && h1 > h0 * 1.1,
        "the frame grew: {w0:.3}x{h0:.3} -> {w1:.3}x{h1:.3}"
    );
    assert!(
        (mw1 / mw0 - kx).abs() < 1e-3 && (mh1 / mh0 - ky).abs() < 1e-3,
        "the members scale by the frame's factors: kx {kx:.3}, ky {ky:.3}"
    );
    let (rh1, cw1) = (
        lane_row(&h, page_id, tid, "RowH.0").parse::<f64>().unwrap(),
        lane_row(&h, page_id, tid, "ColW.0").parse::<f64>().unwrap(),
    );
    let (rh0, cw0) = (rh0s.parse::<f64>().unwrap(), cw0s.parse::<f64>().unwrap());
    assert!(
        (rh1 / rh0 - ky).abs() < 1e-3,
        "RowH follows ky: {rh0} -> {rh1} (ky {ky:.3})"
    );
    assert!(
        (cw1 / cw0 - kx).abs() < 1e-3,
        "ColW follows kx: {cw0} -> {cw1} (kx {kx:.3})"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0 + 1,
        "geometry and metadata commit as one undo step"
    );

    // One Ctrl+Z reverts frame, members AND lane rows together.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        lane_row(&h, page_id, tid, "RowH.0"),
        rh0s,
        "undo restores the row lane verbatim"
    );
    assert_eq!(lane_row(&h, page_id, tid, "ColW.0"), cw0s);
    assert_eq!(cell_of(&h, page_id, tid, "Width"), w0);
}

#[test]
fn corner_resizing_an_ordinary_group_resyncs_the_nested_table() {
    // S9, the nested half: the re-sync walks the RESIZED SUBTREE — a
    // table inside an ordinary group rides the group's resize, so its
    // members scale and its lane rows re-sync to the wrapper's own
    // factors. Building the wrapper takes two real gestures: grouping
    // a set that CONTAINS the table nests INTO it (the #95 arm needs
    // exactly one group in the set), so the ordinary group is made
    // first and the wrapper groups {ordinary group, table} — two
    // groups, the top-level arm.
    let (mut h, page_id, tid) = harness_with_table();
    let tc = shape_center(&h, tid);

    // The ordinary group: two plain rects, clear of the table.
    let r1 = h
        .state_mut()
        .debug_add_rect_for_test((4.0, 4.0), (0.5, 0.5));
    h.run();
    let r2 = h
        .state_mut()
        .debug_add_rect_for_test((5.0, 4.5), (0.5, 0.5));
    h.run();
    let (r1c, r2c) = (shape_center(&h, r1), shape_center(&h, r2));
    click_at(&mut h, r1c, egui::PointerButton::Primary);
    shift_click_at(&mut h, r2c);
    assert_eq!(h.state().debug_sel_set_len(), 2, "both rects selected");
    click_group_flyout_item(&mut h, r1, "Group");
    let (_, g) = h
        .state()
        .debug_sel()
        .expect("the ordinary group is selected");

    // The wrapper: {ordinary group, table} — two groups in the set,
    // so the Group command takes its top-level arm.
    let gc = shape_center(&h, g);
    click_at(&mut h, gc, egui::PointerButton::Primary);
    shift_click_at(&mut h, tc);
    assert_eq!(h.state().debug_sel_set_len(), 2, "group and table selected");
    click_group_flyout_item(&mut h, tid, "Group");
    let (_, gid) = h.state().debug_sel().expect("the wrapper is selected");
    assert!(
        h.state().debug_shape_page_rect(tid).is_some(),
        "the table survives as a wrapper member"
    );

    let member = tid + 1;
    let (w0, h0) = (
        cell_of(&h, page_id, gid, "Width"),
        cell_of(&h, page_id, gid, "Height"),
    );
    let (mw0, mh0) = (
        cell_of(&h, page_id, member, "Width"),
        cell_of(&h, page_id, member, "Height"),
    );
    let (rh0s, cw0s) = (
        lane_row(&h, page_id, tid, "RowH.0"),
        lane_row(&h, page_id, tid, "ColW.0"),
    );
    let undo0 = h.state().debug_undo_len();

    let br = h
        .state()
        .debug_sel_br_corner()
        .expect("the wrapper has resize handles");
    drag_naturally(&mut h, br, egui::vec2(60.0, 45.0));

    let (w1, h1) = (
        cell_of(&h, page_id, gid, "Width"),
        cell_of(&h, page_id, gid, "Height"),
    );
    let (kx, ky) = (w1 / w0, h1 / h0);
    assert!(
        w1 > w0 * 1.1 && h1 > h0 * 1.1,
        "the wrapper grew: {w0:.3}x{h0:.3} -> {w1:.3}x{h1:.3}"
    );
    let (mw1, mh1) = (
        cell_of(&h, page_id, member, "Width"),
        cell_of(&h, page_id, member, "Height"),
    );
    assert!(
        (mw1 / mw0 - kx).abs() < 1e-3 && (mh1 / mh0 - ky).abs() < 1e-3,
        "the nested members scale through the wrapper: kx {kx:.3}, ky {ky:.3}"
    );
    let (rh1, cw1) = (
        lane_row(&h, page_id, tid, "RowH.0").parse::<f64>().unwrap(),
        lane_row(&h, page_id, tid, "ColW.0").parse::<f64>().unwrap(),
    );
    let (rh0, cw0) = (rh0s.parse::<f64>().unwrap(), cw0s.parse::<f64>().unwrap());
    assert!(
        (rh1 / rh0 - ky).abs() < 1e-3,
        "the NESTED table's RowH re-syncs to the wrapper's ky: {rh0} -> {rh1}"
    );
    assert!(
        (cw1 / cw0 - kx).abs() < 1e-3,
        "the NESTED table's ColW re-syncs to the wrapper's kx: {cw0} -> {cw1}"
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0 + 1,
        "the wrapper resize with its re-sync is one undo step"
    );

    // One Ctrl+Z restores the nested table's lane rows verbatim.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(lane_row(&h, page_id, tid, "RowH.0"), rh0s);
    assert_eq!(lane_row(&h, page_id, tid, "ColW.0"), cw0s);
}

#[test]
fn a_locked_axis_cancels_its_resync_scale() {
    // S10: the table rides the wrapper's resize with `LockWidth` on
    // its own sheet — member scaling keeps the locked frame's Width,
    // so scaled ColW lanes would describe a grid the geometry cannot
    // match. The locked axis keeps its lanes verbatim (still summing
    // to the width the lock held) while the free axis re-syncs to
    // the wrapper's ky.
    let (mut h, page_id, tid) = harness_with_table();
    let tc = shape_center(&h, tid);

    // The wrapper: {ordinary group, table}, as in the S9 nested case.
    let r1 = h
        .state_mut()
        .debug_add_rect_for_test((4.0, 4.0), (0.5, 0.5));
    h.run();
    let r2 = h
        .state_mut()
        .debug_add_rect_for_test((5.0, 4.5), (0.5, 0.5));
    h.run();
    let (r1c, r2c) = (shape_center(&h, r1), shape_center(&h, r2));
    click_at(&mut h, r1c, egui::PointerButton::Primary);
    shift_click_at(&mut h, r2c);
    click_group_flyout_item(&mut h, r1, "Group");
    let (_, g) = h
        .state()
        .debug_sel()
        .expect("the ordinary group is selected");
    let gc = shape_center(&h, g);
    click_at(&mut h, gc, egui::PointerButton::Primary);
    shift_click_at(&mut h, tc);
    click_group_flyout_item(&mut h, tid, "Group");
    let (_, gid) = h.state().debug_sel().expect("the wrapper is selected");

    // The S10 lever: an EFFECTIVE LockWidth on the nested table.
    h.state_mut()
        .set_protection_for_test(page_id, tid, "LockWidth", true);
    h.run();
    let (tw0, th0) = (
        cell_of(&h, page_id, tid, "Width"),
        cell_of(&h, page_id, tid, "Height"),
    );
    let member = tid + 1;
    let (mw0, mh0) = (
        cell_of(&h, page_id, member, "Width"),
        cell_of(&h, page_id, member, "Height"),
    );
    let (w0, h0) = (
        cell_of(&h, page_id, gid, "Width"),
        cell_of(&h, page_id, gid, "Height"),
    );
    let rh0s = lane_row(&h, page_id, tid, "RowH.0");
    let cw0s = lane_row(&h, page_id, tid, "ColW.0");
    let undo0 = h.state().debug_undo_len();

    let br = h
        .state()
        .debug_sel_br_corner()
        .expect("the wrapper has resize handles");
    drag_naturally(&mut h, br, egui::vec2(60.0, 45.0));

    let (w1, h1) = (
        cell_of(&h, page_id, gid, "Width"),
        cell_of(&h, page_id, gid, "Height"),
    );
    let ky = h1 / h0;
    assert!(
        w1 > w0 * 1.1 && h1 > h0 * 1.1,
        "the wrapper grew: {w0:.3}x{h0:.3} -> {w1:.3}x{h1:.3}"
    );
    // Member scaling kept the locked frame's Width; the free axis
    // scaled — the premise the cancellation keys on.
    assert_eq!(
        cell_of(&h, page_id, tid, "Width"),
        tw0,
        "the locked frame keeps its width"
    );
    assert!(
        (cell_of(&h, page_id, tid, "Height") / th0 - ky).abs() < 1e-3,
        "the free axis still scales with the wrapper (ky {ky:.3})"
    );
    // The axis cancels for the members too: the locked frame's cells
    // keep their widths while their heights scale with the free axis
    // — frame, members and lanes all agree the axis never scaled.
    assert_eq!(
        cell_of(&h, page_id, member, "Width"),
        mw0,
        "a cell of the locked frame keeps its width"
    );
    assert!(
        (cell_of(&h, page_id, member, "Height") / mh0 - ky).abs() < 1e-3,
        "the cell's height still scales with the free axis"
    );
    // The locked axis's lanes stay verbatim — still summing to the
    // width the lock held; the free axis re-syncs.
    assert_eq!(lane_row(&h, page_id, tid, "ColW.0"), cw0s);
    let rh1 = lane_row(&h, page_id, tid, "RowH.0").parse::<f64>().unwrap();
    let rh0 = rh0s.parse::<f64>().unwrap();
    assert!(
        (rh1 / rh0 - ky).abs() < 1e-3,
        "RowH still follows the free ky: {rh0} -> {rh1}"
    );
    let cw_sum: f64 = (0..3)
        .map(|j| {
            lane_row(&h, page_id, tid, &format!("ColW.{j}"))
                .parse::<f64>()
                .unwrap()
        })
        .sum();
    assert!(
        (cw_sum - cell_of(&h, page_id, tid, "Width")).abs() < 1e-6,
        "the kept lanes still sum to the locked frame's width: {cw_sum} vs {}",
        cell_of(&h, page_id, tid, "Width")
    );
    assert_eq!(
        h.state().debug_undo_len(),
        undo0 + 1,
        "the wrapper resize with its re-sync is one undo step"
    );

    // One Ctrl+Z restores the scaled free axis verbatim (the locked
    // axis was never written).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(lane_row(&h, page_id, tid, "RowH.0"), rh0s);
    assert_eq!(lane_row(&h, page_id, tid, "ColW.0"), cw0s);
}

/// S11's round-trip fixture, built on disk: the committed generator
/// for `corpus/synthetic/table_nondefault_lanes.vsdx`. The
/// representation is dc-ui's (`table_shape`), so the generator lives
/// with the wave's suite — `insert_table`'s build without the App
/// plumbing (the page's next free id block, one `AddShape`, saved
/// through the v0.2 write path). The lanes are deliberately
/// NON-default — 1.25 in columns × 0.5 in rows against the reader's
/// 0.9 / 0.35 — so a lane row dropped anywhere on the write path
/// re-derives a visibly different grid instead of the default
/// invisibly; `crates/dc/tests/table_roundtrip.rs` verifies the
/// round-trip against it. Regenerate with
/// `UPDATE_SNAPSHOTS=1 cargo test -p dc-ui --test tables` after
/// changing the builder, then commit the result — a file in
/// synthetic/ is never hand-edited (corpus/README.md).
#[test]
fn regenerates_corpus_table_fixture_when_asked() {
    if std::env::var("UPDATE_SNAPSHOTS").is_err() {
        return; // the committed fixture serves every ordinary run
    }
    let mut ed = dc_core::Editor::new_blank();
    let page = ed.doc.pages[0].id;
    let id = dc_core::commands::next_shape_id(&ed.doc, page);
    let shape = dc_ui::table::table_shape(
        id,
        3,
        3,
        (2.0, 6.0),
        (1.25, 0.5),
        dc_ui::table::CellDefaults::default(),
    );
    ed.apply(dc_core::AddShape {
        page,
        parent: None,
        shape,
    })
    .unwrap();
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/synthetic/table_nondefault_lanes.vsdx");
    ed.save_as(&out).unwrap();
}
