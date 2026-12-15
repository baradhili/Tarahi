//! Group create/nest/resize and container membership/carries behavior.

use super::*;

/// Wiring leg of the #59 flattened-group cache-refresh coverage
/// (#97 §4 relocation): the semantic facts — sub-shape/Txt/geometry
/// caches re-evaluate through User indirections, GUARD'ed sizes stay,
/// one undo per refresh — are unit-tested in cmd.rs
/// (group_cache_refresh_reevaluates_inh_caches_through_user_indirections)
/// against the shared taskg fixture. What needs the real shell is only
/// this: the corner-drag GESTURE commits that refresh Macro, and one
/// undo reverts it.
#[test]
fn resizing_a_flattened_group_commits_the_cache_refresh() {
    let (ed, page_id, [root_id, _, _]) = dc_ui::group_fixture::taskg_editor();

    // Round-trip through the package writer: the fixture must survive a
    // save/open like any real file.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("taskg.vsdx");
    ed.save_as(&path).unwrap();
    {
        let back = dc_core::Editor::open(&path).unwrap();
        let m = back.doc.master(10).expect("master10");
        assert_eq!(
            m.shapes.first().map(|r| r.sub_shapes.len()),
            Some(2),
            "master sub-shapes survived the round-trip"
        );
    }

    dc_ui::svgimg::pin_determinism_for_tests();
    let mut h = common::kittest_harness_state()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(
            |ui, app: &mut App| {
                dc_ui::theme::install(ui.ctx());
                app.draw(ui);
            },
            App::with_doc(&path),
        );
    h.run();
    h.state_mut().select_shape_for_test(page_id, root_id);
    h.run();
    let (w0, h0) = (h.state().debug_sel_width(), h.state().debug_sel_height());
    assert!((w0 - 1.0).abs() < 1e-6 && (h0 - 0.5).abs() < 1e-6);

    let br = h.state().debug_sel_br_corner().expect("sel");
    drag_naturally(&mut h, br, egui::vec2(40.0, 30.0));
    let (w1, h1) = (h.state().debug_sel_width(), h.state().debug_sel_height());
    assert!(
        w1 > 1.2 && h1 > 1.2 * 0.5,
        "resize grew: {w0:.3}x{h0:.3} -> {w1:.3}x{h1:.3}"
    );

    // Spot-check that the gesture ran the refresh (semantics live in the
    // unit test): the Txt block re-centered through the User
    // indirection, and the refreshed cell kept F='Inh'.
    let txt_px = cell_of(&h, page_id, root_id, "TxtPinX");
    assert!(
        (txt_px - w1 / 2.0).abs() < 1e-3,
        "TxtPinX re-centered through the gesture: {txt_px:.4} vs {:.4}",
        w1 / 2.0
    );
    let (_, f) = h
        .state()
        .debug_cell(page_id, root_id, "TxtPinX")
        .expect("TxtPinX cell");
    assert_eq!(f, "Inh", "refreshed cache keeps its Inh marker");

    // One undo reverts the whole resize Macro. Since #136 the undo
    // also restores the touched selection: the group stays selected
    // (this test used to dodge the selection because undo cleared it).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_sel(),
        Some((page_id, root_id)),
        "#136: undoing the resize keeps the resized group selected"
    );
    assert!(
        (cell_of(&h, page_id, root_id, "Width") - 1.0).abs() < 1e-6,
        "undo restored the pre-resize width"
    );
    assert!(
        (cell_of(&h, page_id, root_id, "TxtPinX") - 0.5).abs() < 1e-6,
        "undo restored the authored TxtPinX cache"
    );
}

/// GitHub #25: master ShapeSheet Actions rows execute through the
/// command layer — the blank Rectangle master carries a synthetic
/// Actions section (User.Style layouts; ours, not Microsoft's).
#[test]
fn master_action_row_executes_setf_chain() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let from = h.state().debug_master_cells()[0].1.center();
    let to = h.state().debug_canvas_rect().center();
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, to, egui::PointerButton::Primary);
    assert_eq!(h.state().debug_shape_count(), 1);
    let (_, sid) = h.state().debug_sel().expect("placed shape selected");
    assert_eq!(
        h.state().debug_user_value_for_test(sid, "Style"),
        None,
        "User.Style is inherited from the master before any action"
    );

    // The master's Actions rows head the context menu; the labels live
    // in Menu text content (multi-line cells).
    click_at(&mut h, to, egui::PointerButton::Secondary);
    h.run();
    assert!(
        h.get_all_by_label_contains("Rectangle text style").count() > 0,
        "flyout header row present"
    );
    h.get_all_by_label_contains("2. Centered")
        .into_iter()
        .find(|n| n.rect().height() < 30.0)
        .expect("Centered action row")
        .click();
    h.run();

    // The SETF chain wrote instance-locally: User.Style = 1.
    assert_eq!(
        h.state().debug_user_value_for_test(sid, "Style"),
        Some(1.0),
        "the action executed its SETF chain on the instance"
    );
    // One undo restores the inherited row.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_user_value_for_test(sid, "Style"),
        None,
        "undo removed the materialized row (inheritance restored)"
    );
}

/// GitHub #26: marquee-select two shapes, Group from the context menu,
/// move the group (members follow), then undo both.
#[test]
fn context_menu_group_creates_one_shape_that_moves_as_one() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Pure translation semantics for the carry asserts — snap
    // landings are #109/#160's own tests.
    let mut snap_off = h.state().debug_snap_settings();
    snap_off.snap_active = false;
    snap_off.glue_active = false;
    h.state_mut().debug_set_snap_for_test(snap_off);
    h.run();
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2);

    // Marquee both shapes.
    let c = canvas.center();
    let a = c + egui::vec2(-120.0, -120.0);
    let b = c + egui::vec2(120.0, 120.0);
    h.hover_at(a);
    h.event(egui::Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(a + (b - a) * 0.5);
    h.run();
    h.hover_at(b);
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();

    // Right-click one of them and Group.
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    h.run(); // the popup's screen-edge re-anchor settles after a frame
             // The ribbon also has a Group button and the icon bar has a Group
             // icon (#77) — scope the pick to the ctx menu's own rect (#97 §4:
             // no hardcoded band) and to full-width ROWS (the 22 px bar icon
             // dispatches immediately instead of opening the flyout). GitHub
             // #78: that row is the Group ▸ flyout parent; the action lives in
             // its submenu.
    let menu = h.state().debug_ctx_menu_rect().expect("menu still open");
    let group_row = h
        .get_all_by_label_contains("Group")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()) && n.rect().width() > 100.0)
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Group ▸ flyout row in the context menu");
    group_row.click();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu still open");
    let group_item = h
        .get_all_by_label_contains("Group")
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Group item in the flyout submenu");
    group_item.click();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "one top-level group");
    let (_, gid) = h.state().debug_sel().expect("group selected");
    let g0 = h.state().debug_shape_screen_rect(gid).expect("group rect");

    // Moving the group moves the whole composition (members live in
    // its frame).
    let before_svg = h.state().debug_page_svg().unwrap_or_default();
    assert!(before_svg.contains("<path"), "the grouped members render");
    drag_naturally(&mut h, g0.center(), egui::vec2(60.0, 40.0));
    let g1 = h.state().debug_shape_screen_rect(gid).expect("group rect");
    assert!(
        (g1.min.x - g0.min.x - 60.0).abs() < 1.0 && (g1.min.y - g0.min.y - 40.0).abs() < 1.0,
        "group moved: {:?} → {:?}",
        g0,
        g1
    );

    // Undo the move, then the group itself.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let g2 = h.state().debug_shape_screen_rect(gid).expect("group rect");
    assert!((g2.min.x - g0.min.x).abs() < 0.5, "move undone");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2, "ungroup via undo");
}

/// #138: deleting a container strips its members' membership rows in
/// the same undo step — members stay put, no dangling rows, one
/// Ctrl+Z restores everything — and the styled heading band renders
/// (band fill + count heading).
#[test]
fn container_delete_strips_membership_rows() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Two shapes wrapped in a container (#27 flow).
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    let c = canvas.center();
    let s0 = c + egui::vec2(-120.0, -120.0);
    let s1 = c + egui::vec2(120.0, 120.0);
    h.hover_at(s0);
    h.event(egui::Event::PointerButton {
        pos: s0,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(s0 + (s1 - s0) * 0.5);
    h.run();
    h.hover_at(s1);
    h.event(egui::Event::PointerButton {
        pos: s1,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Container")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Container flyout parent")
        .click();
    h.run();
    h.run();
    h.get_all_by_label_contains("Add to New Container")
        .into_iter()
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Add to New Container row")
        .click();
    h.run();
    let (_, cont) = h.state().debug_sel().expect("container selected");

    // Styled band (#138 §2): the heading carries the member count,
    // the page SVG renders the band fill, and the heading GLYPHS sit
    // INSIDE the band (branch review: the text block defaulted to the
    // full container height and towered invisibly above it).
    assert_eq!(
        h.state().debug_shape_text(cont).as_deref(),
        Some("Container (2)"),
        "the heading band shows the count"
    );
    let svg = h.state().debug_page_svg().unwrap_or_default();
    assert!(
        svg.contains("#2e74b5"),
        "the band fill (the highlight blue) renders"
    );
    {
        // The heading tspan's local y-down y ≈ -(H - 0.125) — the band
        // center of a 0.25-in band at the container's top.
        let hgt = h
            .state()
            .debug_cell_for_test(cont, "Height")
            .and_then(|v| v.parse::<f64>().ok())
            .expect("container Height");
        let band_center = -(hgt - 0.125);
        let tspan = svg
            .split("<tspan")
            .find(|t| t.contains("Container (2)"))
            .expect("the heading tspan");
        let y: f64 = tspan
            .split("y=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .and_then(|v| v.parse().ok())
            .expect("tspan y");
        assert!(
            (y - band_center).abs() < 0.06,
            "the heading renders in the band: y={y} vs band center {band_center}"
        );
    }

    // Delete the container: members stay put, rows stripped.
    assert_eq!(h.state().debug_membership_rows_for_test(), 2);
    let m1_before = h.state().debug_shape_screen_rect(1).unwrap();
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        2,
        "members orphaned in place"
    );
    assert_eq!(
        h.state().debug_membership_rows_for_test(),
        0,
        "no dangling membership rows"
    );
    let m1_after = h.state().debug_shape_screen_rect(1).unwrap();
    assert!(
        (m1_after.min.x - m1_before.min.x).abs() < 0.5,
        "the member stayed put"
    );

    // One Ctrl+Z restores the container AND both rows.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 3, "the container is back");
    assert_eq!(
        h.state().debug_membership_rows_for_test(),
        2,
        "one undo restored the membership rows"
    );
}

/// #75: Add to Underlying Container — a shape placed over an existing
/// container joins it through the flyout item, moves with it, and one
/// Ctrl+Z removes only the membership write.
#[test]
fn add_to_underlying_container_members_and_carries() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Pure translation semantics for the carry asserts: with the
    // (default-on) snap engine a 60 px drag lands on the nearest grid
    // line — within the old tolerance by luck, outside it at this
    // zoom. Snap landings are #109/#160's own tests.
    let mut snap_off = h.state().debug_snap_settings();
    snap_off.snap_active = false;
    snap_off.glue_active = false;
    h.state_mut().debug_set_snap_for_test(snap_off);
    h.run();
    // Two shapes, wrapped in a container (#27 flow).
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    let c = canvas.center();
    let s0 = c + egui::vec2(-120.0, -120.0);
    let s1 = c + egui::vec2(120.0, 120.0);
    h.hover_at(s0);
    h.event(egui::Event::PointerButton {
        pos: s0,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(s0 + (s1 - s0) * 0.5);
    h.run();
    h.hover_at(s1);
    h.event(egui::Event::PointerButton {
        pos: s1,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Container")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Container flyout parent")
        .click();
    h.run();
    h.run();
    h.get_all_by_label_contains("Add to New Container")
        .into_iter()
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Add to New Container row")
        .click();
    h.run();
    let (_, cont) = h.state().debug_sel().expect("container selected");
    assert_eq!(h.state().debug_shape_count(), 3, "two members + container");
    assert_eq!(
        h.state().debug_container_members_for_test(cont),
        vec![1, 2],
        "#27 membership"
    );

    // A third shape placed over the container, selected by placement.
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(&mut h, c, egui::PointerButton::Primary);
    h.run();
    let (_, third) = h.state().debug_sel().expect("third placed + selected");
    assert!(
        !h.state()
            .debug_container_members_for_test(cont)
            .contains(&third),
        "no membership yet"
    );

    // Right-click → Container ▸ → Add to Underlying Container (enabled
    // now — a container sits under the selection and the shape is not
    // its member).
    click_at(&mut h, c, egui::PointerButton::Secondary);
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Container")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Container flyout parent")
        .click();
    h.run();
    h.run();
    h.get_all_by_label_contains("Add to Underlying Container")
        .into_iter()
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Add to Underlying row")
        .click();
    h.run();
    assert_eq!(
        h.state().debug_container_members_for_test(cont),
        vec![1, 2, third],
        "the third joined the underlying container"
    );

    // The third now moves with the container (#27 carry semantics).
    // Press the CONTAINER, not its center — the third sits on top
    // there and a center press would drag the shape directly. The
    // left-edge margin is container-only; members 1 and 2 moving too
    // proves the container itself was dragged.
    let cont_grab = {
        let r = h.state().debug_shape_screen_rect(cont).unwrap();
        egui::pos2(r.left() + 8.0, r.center().y)
    };
    let third_before = h.state().debug_shape_screen_rect(third).unwrap();
    let m1_before = h.state().debug_shape_screen_rect(1).unwrap();
    drag_naturally(&mut h, cont_grab, egui::vec2(60.0, 0.0));
    let third_after = h.state().debug_shape_screen_rect(third).unwrap();
    let m1_after = h.state().debug_shape_screen_rect(1).unwrap();
    assert!(
        (third_after.min.x - third_before.min.x - 60.0).abs() < 1.5,
        "the third carried with the container: {:?} -> {:?}",
        third_before,
        third_after
    );
    assert!(
        (m1_after.min.x - m1_before.min.x - 60.0).abs() < 1.5,
        "the container itself moved (member 1 carried)"
    );

    // Undo the container move, then undo ONLY the membership write:
    // the third stays put on the next container drag.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        h.state().debug_container_members_for_test(cont),
        vec![1, 2],
        "one undo removed only the membership write"
    );
    let third_parked = h.state().debug_shape_screen_rect(third).unwrap();
    let cont_grab = {
        let r = h.state().debug_shape_screen_rect(cont).unwrap();
        egui::pos2(r.left() + 8.0, r.center().y)
    };
    drag_naturally(&mut h, cont_grab, egui::vec2(40.0, 0.0));
    let third_now = h.state().debug_shape_screen_rect(third).unwrap();
    assert!(
        (third_now.min.x - third_parked.min.x).abs() < 1.0,
        "the third no longer carries after the membership undo"
    );
}

/// #95 §1: grouping a selection of {one group + other shapes} nests a
/// new group INSIDE the existing one — members keep their page-space
/// positions through the local-frame conversion, and one undo
/// restores the top-level layout.
#[test]
fn group_into_existing_group_nests() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Three shapes: a pair to group first, plus a loner.
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32, 0.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    assert_eq!(h.state().debug_shape_count(), 3);
    // Marquee all three, right-click, Group — with THREE plain shapes
    // this makes a top-level group (the pre-#95 behavior): G1 holds
    // members 1, 2, 3 (placement ids are sequential).
    let c = canvas.center();
    let s0 = c + egui::vec2(-120.0, -120.0);
    let s1 = c + egui::vec2(120.0, 120.0);
    h.hover_at(s0);
    h.event(egui::Event::PointerButton {
        pos: s0,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(s0 + (s1 - s0) * 0.5);
    h.run();
    h.hover_at(s1);
    h.event(egui::Event::PointerButton {
        pos: s1,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu open");
    let group_row = h
        .get_all_by_label_contains("Group")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()) && n.rect().width() > 100.0)
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Group ▸ flyout row");
    group_row.click();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu still open");
    let group_item = h
        .get_all_by_label_contains("Group")
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Group item");
    group_item.click();
    h.run();
    assert_eq!(h.state().debug_shape_count(), 1, "one top-level group");
    let (_, g1) = h.state().debug_sel().expect("group selected");

    // Place a fourth shape, then select {G1, shape4} and Group: with
    // exactly one GROUP in the selection this NESTS (#95) — shape4
    // lands inside a new sub-group of G1, page-space stable.
    click_at(&mut h, from, egui::PointerButton::Primary);
    click_at(
        &mut h,
        canvas.center() + egui::vec2(150.0, 0.0),
        egui::PointerButton::Primary,
    );
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2, "group plus the new shape");
    let s4 = h.state().debug_sel().expect("placed").1;
    let s4_before = h.state().debug_shape_screen_rect(s4).expect("shape4 rect");

    // Multi-select G1 + shape4: click G1, shift-click shape4.
    let g1c = h.state().debug_shape_screen_rect(g1).unwrap().center();
    let s4c = s4_before.center();
    click_at(&mut h, g1c, egui::PointerButton::Primary);
    let shift = egui::Modifiers {
        shift: true,
        ..Default::default()
    };
    h.event(egui::Event::ModifiersChanged(shift));
    h.hover_at(s4c);
    h.event(egui::Event::PointerButton {
        pos: s4c,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: shift,
    });
    h.event(egui::Event::PointerButton {
        pos: s4c,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: shift,
    });
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
    assert_eq!(h.state().debug_sel_set_len(), 2, "group + shape selected");

    // Right-click the selection, Group.
    click_at(&mut h, g1c, egui::PointerButton::Secondary);
    h.run();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu open");
    let group_row = h
        .get_all_by_label_contains("Group")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()) && n.rect().width() > 100.0)
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Group ▸ flyout row");
    group_row.click();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu still open");
    let group_item = h
        .get_all_by_label_contains("Group")
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Group item");
    group_item.click();
    h.run();

    // Nested: still ONE top-level shape; the new group (selected) is a
    // MEMBER of G1, holding shape4.
    assert_eq!(
        h.state().debug_shape_count(),
        1,
        "nesting kept one top-level group"
    );
    let (_, g2) = h
        .state()
        .debug_sel()
        .expect("the new sub-group is selected");
    assert_ne!(g2, g1, "a new group was created");
    assert_eq!(
        h.state().debug_group_members_for_test(g1),
        vec![1, 2, 3, g2],
        "the new group joined G1's members"
    );
    assert_eq!(
        h.state().debug_group_members_for_test(g2),
        vec![s4],
        "the sub-group holds shape4"
    );
    // Page-space stability through the local-frame conversion.
    let s4_after = h.state().debug_shape_screen_rect(s4).expect("shape4 rect");
    assert!(
        (s4_after.min.x - s4_before.min.x).abs() < 1.0
            && (s4_after.min.y - s4_before.min.y).abs() < 1.0
            && (s4_after.width() - s4_before.width()).abs() < 1.0,
        "shape4 renders where it was: {:?} -> {:?}",
        s4_before,
        s4_after
    );

    // One undo restores the top-level layout: G1 (with 1,2) + shape4.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2, "undo restored the layout");
    assert_eq!(
        h.state().debug_group_members_for_test(g1),
        vec![1, 2, 3],
        "G1 back to its original members"
    );
}

/// #69: resizing a group SCALES its members — both member screen
/// rects grow with the group's frame, and one Ctrl+Z restores the
/// members and the group in a single step.
#[test]
fn group_resize_scales_its_members() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    // Marquee both, right-click, Group (the flyout row — full-width,
    // the icon bar's 22 px Group icon dispatches instead).
    let c = canvas.center();
    let s0 = c + egui::vec2(-120.0, -120.0);
    let s1 = c + egui::vec2(120.0, 120.0);
    h.hover_at(s0);
    h.event(egui::Event::PointerButton {
        pos: s0,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(s0 + (s1 - s0) * 0.5);
    h.run();
    h.hover_at(s1);
    h.event(egui::Event::PointerButton {
        pos: s1,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu open");
    let group_row = h
        .get_all_by_label_contains("Group")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()) && n.rect().width() > 100.0)
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Group ▸ flyout row");
    group_row.click();
    h.run();
    let menu = h.state().debug_ctx_menu_rect().expect("menu still open");
    let group_item = h
        .get_all_by_label_contains("Group")
        .find(|n| {
            let r = n.rect();
            !menu.expand(2.0).contains_rect(r) && r.min.y > menu.min.y - 5.0
        })
        .expect("Group item in the flyout submenu");
    group_item.click();
    h.run();
    let (_, gid) = h.state().debug_sel().expect("group selected");
    let members = h.state().debug_group_members_for_test(gid);
    assert_eq!(members.len(), 2, "the group holds both shapes");
    let rect_of = |h: &egui_kittest::Harness<'_, App>, m: i64| {
        h.state()
            .debug_shape_screen_rect_for_test(m)
            .expect("member rect")
    };
    let before: Vec<_> = members.iter().map(|&m| rect_of(&h, m)).collect();
    let (gw0, gh0) = {
        let r = h.state().debug_shape_screen_rect(gid).unwrap();
        (r.width(), r.height())
    };

    // Drag the group's bottom-right corner out: the frame grows and
    // BOTH members scale with it (#69).
    let br = h.state().debug_sel_br_corner().expect("group handles");
    drag_naturally(&mut h, br, egui::vec2(40.0, 30.0));
    let (gw1, gh1) = {
        let r = h.state().debug_shape_screen_rect(gid).unwrap();
        (r.width(), r.height())
    };
    assert!(gw1 > gw0 * 1.2 && gh1 > gh0 * 1.2, "the group grew");
    let (fx, fy) = (gw1 / gw0, gh1 / gh0);
    for (i, &m) in members.iter().enumerate() {
        let after = rect_of(&h, m);
        let want_w = before[i].width() * fx;
        let want_h = before[i].height() * fy;
        assert!(
            (after.width() - want_w).abs() < 1.5 && (after.height() - want_h).abs() < 1.5,
            "member {m} scaled with the group: {:?} → {:?} (fx {fx:.2}, fy {fy:.2})",
            before[i],
            after
        );
    }

    // One Ctrl+Z restores the members and the group together.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    for (i, &m) in members.iter().enumerate() {
        let back = rect_of(&h, m);
        assert!(
            (back.width() - before[i].width()).abs() < 0.5
                && (back.height() - before[i].height()).abs() < 0.5,
            "member {m} restored: {:?} vs {:?}",
            back,
            before[i]
        );
    }
}

/// GitHub #27: Container from the context menu wraps the selection;
/// dragging the container carries its members; delete orphans them in
/// place.
#[test]
fn context_menu_container_wraps_and_carries_members() {
    use egui_kittest::kittest::Queryable;
    let mut h = harness_with_blank();
    h.run();
    // Pure translation semantics for the carry asserts — snap
    // landings are #109/#160's own tests.
    let mut snap_off = h.state().debug_snap_settings();
    snap_off.snap_active = false;
    snap_off.glue_active = false;
    h.state_mut().debug_set_snap_for_test(snap_off);
    h.run();
    let cells = h.state().debug_master_cells();
    let from = cells[0].1.center();
    let canvas = h.state().debug_canvas_rect();
    for off in [-40.0f32, 40.0f32] {
        let to = canvas.center() + egui::vec2(off, -off);
        click_at(&mut h, from, egui::PointerButton::Primary);
        click_at(&mut h, to, egui::PointerButton::Primary);
    }
    h.run();
    assert_eq!(h.state().debug_shape_count(), 2);
    let (_, s1) = h.state().debug_sel().expect("second placed shape selected");
    let r1_before = h.state().debug_shape_screen_rect(s1).expect("member rect");

    // Marquee both, right-click, Container.
    let c = canvas.center();
    let a = c + egui::vec2(-120.0, -120.0);
    let b = c + egui::vec2(120.0, 120.0);
    h.hover_at(a);
    h.event(egui::Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.hover_at(a + (b - a) * 0.5);
    h.run();
    h.hover_at(b);
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    click_at(
        &mut h,
        c + egui::vec2(-40.0, 40.0),
        egui::PointerButton::Secondary,
    );
    h.run();
    // Container opens a flyout (Visio 2016); the action is in it.
    let menu = h.state().debug_ctx_menu_rect().expect("context menu open");
    h.get_all_by_label_contains("Container")
        .filter(|n| menu.expand(2.0).contains_rect(n.rect()))
        .min_by_key(|n| n.rect().min.y as i64)
        .expect("Container flyout parent")
        .click();
    h.run();
    h.run(); // the flyout settles a frame later
             // ctx_item rows carry leading spaces in their labels — match by
             // contains and click at the row's center (get_by_label is exact).
    let rows = h
        .query_all_by_label_contains("Add to New Container")
        .collect::<Vec<_>>();
    let r = rows[0].rect();
    click_at(&mut h, r.center(), egui::PointerButton::Primary);
    h.run();
    assert_eq!(h.state().debug_shape_count(), 3, "members stay top-level");
    let (_, cid) = h.state().debug_sel().expect("container selected");

    // Drag the container by (60, 0): both members move with it.
    let cr = h
        .state()
        .debug_shape_screen_rect(cid)
        .expect("container rect");
    drag_naturally(&mut h, cr.center(), egui::vec2(60.0, 0.0));
    let r1_after = h.state().debug_shape_screen_rect(s1).expect("member rect");
    assert!(
        (r1_after.min.x - r1_before.min.x - 60.0).abs() < 1.5,
        "member followed the container: {:?} → {:?}",
        r1_before,
        r1_after
    );

    // Undo restores the member (one step for the whole move).
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    let r1_back = h.state().debug_shape_screen_rect(s1).expect("member rect");
    assert!((r1_back.min.x - r1_before.min.x).abs() < 0.5, "move undone");

    // Deleting the container leaves the members in place (Visio).
    click_at(&mut h, cr.center(), egui::PointerButton::Primary);
    h.run();
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(
        h.state().debug_shape_count(),
        2,
        "members orphaned in place"
    );
    assert!(h.state().debug_shape_screen_rect(s1).is_some());
}
