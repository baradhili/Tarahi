//! Widget-level ribbon control tests (#452): `RibbonButton` and its
//! dropdown rows driven WITHOUT an `App` — the control-widget
//! system's own contract (kinds, a11y, zoning, combos), the
//! `Harness::build_ui` precedent of `icon_pixels.rs`.

mod common;

use dc_ui::ribbon::{Action, Icon, MenuEntry, RibbonButton};

/// Paint one small button standalone and hand the harness back.
/// English is pinned (the i18n rule: every other test binary asserts
/// English; the arrow-zone label comes from the catalog).
fn small_button(b: RibbonButton) -> egui_kittest::Harness<'static, ()> {
    dc_ui::i18n::pin_english();
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(220.0, 60.0))
        .build_ui(move |ui| {
            dc_ui::theme::install(ui.ctx());
            b.show_small(
                ui,
                &mut |_, _, _, _| {},
                &mut |_| {},
                &mut |_| {},
                &mut |_| {},
            );
        });
    h.run();
    h
}

/// #452 A3: a Check-kind control publishes its checked state through
/// its `WidgetInfo` (the DS-017 tier — a bare label leaves screen
/// readers guessing), and toggling `selected` flips the published
/// value while the label keeps. egui maps `WidgetInfo::selected` to
/// the accesskit `Toggled` flag, so the assertion reads the node's
/// debug form (the one surface kittest exposes it on).
#[test]
fn check_button_publishes_its_state() {
    use egui_kittest::kittest::Queryable;
    let dbg = |h: &egui_kittest::Harness<'_, ()>, want: &str| {
        let node = h.get(
            egui_kittest::kittest::By::default()
                .role(egui::Role::CheckBox)
                .label("Explorer"),
        );
        // `debug_fmt_node` takes a Formatter (not constructible on
        // stable) — the classic Debug-adapter shim routes it through
        // `format!`.
        struct DebugFn<F: Fn(&mut std::fmt::Formatter<'_>) -> std::fmt::Result>(F);
        impl<F: Fn(&mut std::fmt::Formatter<'_>) -> std::fmt::Result> std::fmt::Debug for DebugFn<F> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                (self.0)(f)
            }
        }
        let s = format!(
            "{:?}",
            DebugFn(|f| { egui_kittest::kittest::debug_fmt_node(&node, f) })
        );
        assert!(s.contains(want), "accesskit node {s:?} lacks {want:?}");
    };
    let on = small_button(
        RibbonButton::new(Icon::Shapes, "Explorer", Action::ToggleDrawingExplorer)
            .check()
            .selected(true),
    );
    dbg(&on, "toggled: True");
    let off = small_button(
        RibbonButton::new(Icon::Shapes, "Explorer", Action::ToggleDrawingExplorer).check(),
    );
    dbg(&off, "toggled: False");
    // #452 A12: Mixed publishes the indeterminate state (a CheckBox
    // with no bool reads Toggled::Mixed in egui's accesskit walk).
    let mixed = small_button(
        RibbonButton::new(Icon::Shapes, "Explorer", Action::ToggleDrawingExplorer)
            .check()
            .mixed(),
    );
    dbg(&mixed, "toggled: Mixed");
}

/// #452 A12: the tri-state check paints three states — Off plain,
/// On with today's chip and tick, Mixed with the outline-only
/// "partially on" chip and the indeterminate dash.
#[test]
fn check_tri_state_paints_three_states() {
    dc_ui::i18n::pin_english();
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(220.0, 100.0))
        .build_ui(|ui| {
            dc_ui::theme::install(ui.ctx());
            ui.horizontal(|ui| {
                RibbonButton::new(Icon::Grid, "Off", Action::ToggleGrid)
                    .check()
                    .show_small(
                        ui,
                        &mut |_, _, _, _| {},
                        &mut |_| {},
                        &mut |_| {},
                        &mut |_| {},
                    );
                RibbonButton::new(Icon::Rulers, "On", Action::ToggleRulers)
                    .check()
                    .selected(true)
                    .show_small(
                        ui,
                        &mut |_, _, _, _| {},
                        &mut |_| {},
                        &mut |_| {},
                        &mut |_| {},
                    );
                RibbonButton::new(Icon::Grid, "Mixed", Action::ToggleGrid)
                    .check()
                    .mixed()
                    .show_small(
                        ui,
                        &mut |_, _, _, _| {},
                        &mut |_| {},
                        &mut |_| {},
                        &mut |_| {},
                    );
            });
        });
    h.run();
    h.snapshot_options(
        "dc_ui_ribbon_check_tri_state",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(10_000),
    );
}

/// #452 A3: every kind paints exactly ONE a11y node for its face —
/// Button, Split (placeholder tier), Menu+App and Menu+Rows all
/// carry one labeled button today (the Split's second zone arrives
/// with A4's zoning; this is the floor it builds on).
#[test]
fn every_kind_paints_one_labeled_face() {
    use egui_kittest::kittest::Queryable;
    let cases: Vec<(&str, RibbonButton)> = vec![
        (
            "Plain",
            RibbonButton::new(Icon::Cut, "Plain", Action::Macros),
        ),
        (
            "SplitPlaceholder",
            RibbonButton::new(Icon::Paste, "SplitPlaceholder", Action::Macros).split(),
        ),
        (
            "AppMenu",
            RibbonButton::new(Icon::Shapes, "AppMenu", Action::TaskPanesMenu).menu_app(),
        ),
        (
            "RowsMenu",
            RibbonButton::new(Icon::ShapeSheet, "RowsMenu", Action::ShowShapeSheet)
                .menu(vec![MenuEntry::new("Row", true, Action::ShowPageSheet)]),
        ),
    ];
    for (label, b) in cases {
        let h = small_button(b);
        let nodes: Vec<_> = h.get_all_by_label(label).collect();
        assert_eq!(
            nodes.len(),
            1,
            "{label}: exactly one a11y node carries the label"
        );
    }
}

/// The zoned-Split fixture every zoning test paints: a real split —
/// face runs the command, arrow opens the rows (DS-023).
fn zoned_split() -> RibbonButton {
    RibbonButton::new(Icon::Paste, "Paste", Action::Macros)
        .split()
        .menu(vec![
            MenuEntry::new("Paste", true, Action::Macros),
            MenuEntry::new("Paste Special", true, Action::Macros),
        ])
}

/// #452 A4 (I2): a zoned Split carries TWO a11y nodes with DISTINCT
/// names — the face's plain label and the arrow's dropdown-suffixed
/// one — and the arrow node's rect is the 12 px trailing strip
/// (I3), at the control's right edge, full height.
#[test]
fn zoned_split_publishes_two_labels_and_the_strip_geometry() {
    use egui_kittest::kittest::Queryable;
    let h = small_button(zoned_split());
    let face: Vec<_> = h.get_all_by_label("Paste").collect();
    assert_eq!(face.len(), 1, "one face node");
    // The arrow label's `$label` argument carries Fluent's bidi
    // isolation marks (invisible) — match by the suffix.
    let arrow: Vec<_> = h.get_all_by_label_contains("(dropdown)").collect();
    assert_eq!(arrow.len(), 1, "one arrow node, dropdown-suffixed");
    let strip = arrow[0].rect();
    assert_eq!(strip.width(), 12.0, "I3: the strip is 12 px");
    let face_r = face[0].rect();
    // The face registers over the FULL control (the strip rides on
    // top — the last-registered widget wins its clicks); the strip
    // hugs the control's right edge.
    assert_eq!(
        strip.right(),
        face_r.right(),
        "the strip hugs the right edge"
    );
    assert_eq!(strip.top(), face_r.top());
    assert_eq!(strip.bottom(), face_r.bottom());
    assert!(
        strip.left() > face_r.left(),
        "the strip is a trailing column inside the control"
    );
}

/// #452 A4: the zone callback fires for BOTH zones in paint order
/// (face first, arrow second) — the contract the keytip badge
/// collector's positional anchor zip rides. The zone LABELS are
/// pinned by the a11y test above; this one pins order + widths.
#[test]
fn zoned_split_reports_both_zones_in_paint_order() {
    use dc_ui::ribbon::control::ControlZone;
    let b = zoned_split();
    let mut zones: Vec<(ControlZone, f32)> = Vec::new();
    {
        dc_ui::i18n::pin_english();
        let mut h = common::kittest_harness()
            .with_size(egui::vec2(220.0, 60.0))
            .build_ui(|ui| {
                dc_ui::theme::install(ui.ctx());
                b.show_small(
                    ui,
                    &mut |_btn, r, z, _id| zones.push((z, r.width())),
                    &mut |_| {},
                    &mut |_| {},
                    &mut |_| {},
                );
            });
        h.run();
    }
    // One frame's pair (the harness repaints; every frame reports the
    // same pair — face first, then the arrow strip).
    assert_eq!(
        &zones[..2],
        &[(ControlZone::Face, zones[0].1), (ControlZone::Arrow, 12.0)],
        "face then arrow, in paint order"
    );
    assert!(zones[0].1 > 12.0, "the face zone is the wide one");
}

/// The A5 stateful fixture: a zoned split painted live with an
/// action counter — `(fired, popup_id, harness)`.
type Fired = std::rc::Rc<std::cell::Cell<u32>>;
type PopupIdCell = std::rc::Rc<std::cell::Cell<Option<egui::Id>>>;

fn live_zoned_split() -> (Fired, PopupIdCell, egui_kittest::Harness<'static, ()>) {
    use std::cell::Cell;
    use std::rc::Rc;
    dc_ui::i18n::pin_english();
    let fired = Rc::new(Cell::new(0u32));
    let popup_id: PopupIdCell = Rc::new(Cell::new(None));
    let b = zoned_split();
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(220.0, 60.0))
        .build_ui({
            let fired = fired.clone();
            let popup_id = popup_id.clone();
            move |ui| {
                dc_ui::theme::install(ui.ctx());
                // Row picks count through on_action; the face click
                // rides the RETURN the way show_col's `fire` consumes
                // it in the real ribbon.
                let mut picks = 0u32;
                let click = b.show_small(
                    ui,
                    &mut {
                        let popup_id = popup_id.clone();
                        move |_btn, _r, z, id: Option<egui::Id>| {
                            if z == dc_ui::ribbon::control::ControlZone::Arrow {
                                popup_id.set(id);
                            }
                        }
                    },
                    &mut |_a| picks += 1,
                    &mut |_| {},
                    &mut |_| {},
                );
                if click != dc_ui::ribbon::ButtonClick::None {
                    picks += 1;
                }
                fired.set(fired.get() + picks);
            }
        });
    h.run();
    (fired, popup_id, h)
}

/// #452 A5: the ARROW click opens the flyout and never fires the
/// command; the FACE click fires the command and does not open it.
#[test]
fn arrow_click_opens_rows_and_fires_nothing() {
    use egui_kittest::kittest::Queryable;
    let (fired, _pid, mut h) = live_zoned_split();
    // The arrow zone: click it.
    h.get_all_by_label_contains("(dropdown)")
        .next()
        .unwrap()
        .click();
    h.run();
    h.run(); // the popup paints one frame later
    assert!(
        h.query_by_label("Paste Special").is_some(),
        "the arrow click opened the flyout"
    );
    assert_eq!(fired.get(), 0, "the arrow click fired no command");
    // Close (the menu's CloseOnClick swallows the next click outside).
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.query_by_label("Paste Special").is_none(),
        "Escape closed the flyout"
    );
    // The face: click it — the command fires, the flyout stays shut.
    h.get_by_label("Paste").click();
    h.run();
    assert!(
        h.query_by_label("Paste Special").is_none(),
        "the face click did not open the flyout"
    );
    assert_eq!(fired.get(), 1, "the face click fired the command");
    assert!(
        h.query_by_label("Paste Special").is_none(),
        "the face click did not open the flyout"
    );
}

/// #452 A5: the keytip route — `Popup::open_id` on the popup id the
/// arrow zone reported opens the flyout (the exact call
/// `Hit::Menu`'s resolver arm makes; the end-to-end Alt-letter ride
/// waits for the first live split, #456).
#[test]
fn menu_hit_opens_the_popup_by_id() {
    use egui_kittest::kittest::Queryable;
    let (fired, popup_id, mut h) = live_zoned_split();
    let id = popup_id
        .get()
        .expect("the arrow zone reported its popup id");
    egui::Popup::open_id(&h.ctx, id);
    h.run();
    h.run();
    assert!(
        h.query_by_label("Paste Special").is_some(),
        "Popup::open_id opened the arrow zone's flyout"
    );
    assert_eq!(fired.get(), 0, "opening by id fired no command");
}

/// The A5 big-button coverage: on a hero-sized zoned Split the bottom
/// strip is the arrow zone and EVERYTHING else — the caption strip
/// included — is the face (a face-minus-strip rect would leave the
/// caption area dead; CodeRabbit round on this branch).
#[test]
fn big_zoned_split_caption_stays_the_face() {
    use egui_kittest::kittest::Queryable;
    use std::cell::Cell;
    dc_ui::i18n::pin_english();
    let fired = std::rc::Rc::new(Cell::new(0u32));
    let b = zoned_split();
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(120.0, 100.0))
        .build_ui({
            let fired = fired.clone();
            move |ui| {
                dc_ui::theme::install(ui.ctx());
                let mut picks = 0u32;
                let click = b.show_big(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_a| picks += 1,
                    &mut |_| {},
                    &mut |_| {},
                );
                if click != dc_ui::ribbon::ButtonClick::None {
                    picks += 1;
                }
                fired.set(fired.get() + picks);
            }
        });
    h.run();
    // The caption zone: the bottom of the big control, below the
    // 12 px arrow strip (which centers on r.top() + 47).
    let face = h.get_by_label("Paste");
    let fr = face.rect();
    let caption = egui::pos2(fr.center().x, fr.bottom() - 4.0);
    h.hover_at(caption);
    h.event(egui::Event::PointerButton {
        pos: caption,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: caption,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    assert_eq!(fired.get(), 1, "the caption zone click fired the command");
    // The strip: opens the flyout instead.
    let arrow: Vec<_> = h.get_all_by_label_contains("(dropdown)").collect();
    let strip = arrow[0].rect();
    let sp = strip.center();
    h.hover_at(sp);
    h.event(egui::Event::PointerButton {
        pos: sp,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: sp,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.run();
    assert_eq!(fired.get(), 1, "the strip click fired no command");
    assert!(
        h.query_by_label("Paste Special").is_some(),
        "the strip click opened the flyout"
    );
}

/// #452 A7 (I5): a furnished row — check mark, current mark, hint —
/// still commits its action and closes the flyout on click.
#[test]
fn furnished_rows_commit_and_close() {
    use dc_ui::ribbon::{MenuEntry, ToggleState};
    use egui_kittest::kittest::Queryable;
    use std::cell::Cell;
    dc_ui::i18n::pin_english();
    let fired = std::rc::Rc::new(Cell::new(0u32));
    let b = RibbonButton::new(Icon::ShapeSheet, "Furnished", Action::ShowShapeSheet).menu(vec![
        MenuEntry::new("Grid", true, Action::ToggleGrid).check(ToggleState::On),
        MenuEntry::new("Rulers", true, Action::ToggleRulers)
            .check(ToggleState::Off)
            .hint("F9"),
        MenuEntry::new("Guides", true, Action::Macros).current(),
    ]);
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(220.0, 60.0))
        .build_ui({
            let fired = fired.clone();
            move |ui| {
                dc_ui::theme::install(ui.ctx());
                let mut picks = 0u32;
                b.show_small(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_a| picks += 1,
                    &mut |_| {},
                    &mut |_| {},
                );
                fired.set(fired.get() + picks);
            }
        });
    h.run();
    h.get_by_label("Furnished").click();
    h.run();
    h.run();
    // All three furnished rows render inside the open flyout.
    for row in ["Grid", "Rulers", "Guides"] {
        assert!(h.query_by_label(row).is_some(), "the {row} row renders");
    }
    // Picking the checked row commits through on_action and closes.
    h.get_by_label("Grid").click();
    h.run();
    assert_eq!(fired.get(), 1, "the row pick committed its action");
    assert!(
        h.query_by_label("Guides").is_none(),
        "the flyout closed after the pick (I5)"
    );
}

/// The A8 cascade fixture: a Menu-kind button whose second row
/// cascades into two child rows.
fn cascade_button() -> RibbonButton {
    use dc_ui::ribbon::{MenuEntry, ToggleState};
    RibbonButton::new(Icon::Shapes, "Cascade", Action::Macros).menu(vec![
        MenuEntry::new("Top", true, Action::ToggleGrid),
        MenuEntry::new("More", true, Action::Macros).submenu(vec![
            MenuEntry::new("Child A", true, Action::ToggleRulers).check(ToggleState::On),
            MenuEntry::new("Child B", true, Action::Macros),
        ]),
    ])
}

/// #452 A8: the cascade opens to the SIDE of its row, and a commit
/// inside the submenu closes the WHOLE chain (I5).
#[test]
fn submenu_opens_beside_and_commit_closes_the_chain() {
    use egui_kittest::kittest::Queryable;
    use std::cell::Cell;
    dc_ui::i18n::pin_english();
    let fired = std::rc::Rc::new(Cell::new(0u32));
    let b = cascade_button();
    let mut h = common::kittest_harness()
        // Wide enough that BESIDE fits (DS-024: the side that
        // fits — a 150px menu plus a 150px cascade needs > 300px).
        .with_size(egui::vec2(520.0, 120.0))
        .build_ui({
            let fired = fired.clone();
            move |ui| {
                dc_ui::theme::install(ui.ctx());
                let mut picks = 0u32;
                b.show_small(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_a| picks += 1,
                    &mut |_| {},
                    &mut |_| {},
                );
                fired.set(fired.get() + picks);
            }
        });
    h.run();
    h.get_by_label("Cascade").click();
    h.run();
    h.run();
    let parent_row = h.get_by_label("Top").rect();
    // Open the cascade (hover opens it; click for determinism).
    h.get_by_label("More").click();
    h.run();
    h.run();
    let child = h
        .query_by_label("Child A")
        .expect("the submenu's rows render")
        .rect();
    // SIDE placement: the submenu starts at or past the parent
    // MENU's right edge (beside the menu — an indented-below child
    // would start left of it), overlapping the More ROW's vertical
    // band.
    let parent_menu_right = parent_row.right() + 6.0; // the menu's widest row frame
    assert!(
        child.left() >= parent_menu_right - 4.0,
        "the cascade opens beside the menu, not indented under it (child {child:?}, menu right ≈ {parent_menu_right})"
    );
    let more_row = h.get_by_label("More").rect();
    assert!(
        child.top() <= more_row.center().y && child.bottom() >= more_row.center().y,
        "the submenu aligns with its row's band (child {child:?}, row {more_row:?})"
    );
    // The chain RETAINS while the pointer works inside the child
    // (F4: the parent stays open through the child's rect — the
    // bridge the last-frame popup rect provides).
    h.get_by_label("Child B").hover();
    h.run();
    assert!(
        h.query_by_label("Top").is_some(),
        "the parent menu stays open over the child"
    );
    // A commit inside the chain closes the WHOLE chain.
    h.get_by_label("Child A").click();
    h.run();
    assert_eq!(fired.get(), 1, "the child pick committed");
    assert!(
        h.query_by_label("Top").is_none() && h.query_by_label("Child B").is_none(),
        "both levels of the chain closed after the pick (I5)"
    );
}

/// #452 A8: near the screen's right edge the cascade flips to the
/// LEFT of its row (the side that fits — egui's align alternatives,
/// proven here so the widget owns the behavior).
#[test]
fn submenu_flips_side_at_a_narrow_window() {
    use egui_kittest::kittest::Queryable;
    dc_ui::i18n::pin_english();
    let b = cascade_button();
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(520.0, 120.0))
        .build_ui(|ui| {
            dc_ui::theme::install(ui.ctx());
            ui.horizontal(|ui| {
                ui.add_space(370.0);
                b.show_small(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_| {},
                    &mut |_| {},
                    &mut |_| {},
                );
            });
        });
    h.run();
    h.get_by_label("Cascade").click();
    h.run();
    h.run();
    // The parent menu's LEFT edge — a left-flipped cascade sits
    // entirely left of it (a below-child sharing the menu's right
    // edge would not).
    let top_row = h.get_by_label("Top").rect();
    let parent_menu_left = (top_row.left() - 8.0).max(0.0);
    h.get_by_label("More").click();
    h.run();
    h.run();
    let child = h
        .query_by_label("Child A")
        .expect("the submenu's rows render")
        .rect();
    assert!(
        child.right() <= parent_menu_left + 4.0,
        "the cascade flipped LEFT of the menu at the window edge (child right {child:?} vs menu left ≈ {parent_menu_left})"
    );
    assert!(
        child.right() <= 520.0,
        "the submenu stays inside the window"
    );
}

/// #452: the cascade sits beside the whole MENU, so the pointer
/// crosses unused row space between the narrow row button and the
/// child — the hover BRIDGE keeps the chain open through the
/// crossing (CodeRabbit on #452), and leaving the row's band for
/// another row closes the cascade.
#[test]
fn submenu_chain_survives_the_pointer_crossing() {
    use egui_kittest::kittest::Queryable;
    dc_ui::i18n::pin_english();
    let b = cascade_button();
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(520.0, 120.0))
        .build_ui(|ui| {
            dc_ui::theme::install(ui.ctx());
            b.show_small(
                ui,
                &mut |_, _, _, _| {},
                &mut |_| {},
                &mut |_| {},
                &mut |_| {},
            );
        });
    h.run();
    h.get_by_label("Cascade").click();
    h.run();
    h.run();
    h.get_by_label("More").click();
    h.run();
    h.run();
    let child = h
        .query_by_label("Child A")
        .expect("the cascade opens")
        .rect();
    let more = h.get_by_label("More").rect();
    // Halfway across the space between the row button and the child,
    // at the row's band — the crossing zone a hover-only condition
    // would drop the chain in.
    let mid = egui::pos2((more.right() + child.left()) / 2.0, more.center().y);
    h.event(egui::Event::PointerMoved(mid));
    h.run();
    assert!(
        h.query_by_label("Child A").is_some(),
        "the cascade stays open while the pointer crosses toward it (at {mid:?})"
    );
    // Inside the child the chain holds — and the parent with it.
    h.get_by_label("Child B").hover();
    h.run();
    assert!(
        h.query_by_label("Top").is_some(),
        "the parent menu stays open over the child"
    );
    // Leaving the row's band for another row closes the cascade
    // (the bridge is the ROW's band, not the whole menu).
    h.get_by_label("Top").hover();
    h.run();
    assert!(
        h.query_by_label("Child A").is_none(),
        "the cascade closes once the pointer leaves its row"
    );
}

/// #452 A9: a >cap menu scrolls — the last row is reachable by
/// keyboard focus (egui scrolls the focused widget into view) and by
/// the wheel, with the bar always visible; a pick still commits and
/// closes.
#[test]
fn tall_menu_scrolls_to_the_last_row() {
    use dc_ui::ribbon::MenuEntry;
    use egui_kittest::kittest::Queryable;
    use std::cell::Cell;
    dc_ui::i18n::pin_english();
    let fired = std::rc::Rc::new(Cell::new(0u32));
    let entries: Vec<MenuEntry> = (0..40)
        .map(|i| MenuEntry::new(format!("Row {i}"), true, dc_ui::ribbon::Action::Macros))
        .collect();
    let b = RibbonButton::new(Icon::Shapes, "Tall", dc_ui::ribbon::Action::Macros).menu(entries);
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(240.0, 800.0))
        .build_ui({
            let fired = fired.clone();
            move |ui| {
                dc_ui::theme::install(ui.ctx());
                let mut picks = 0u32;
                b.show_small(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_a| picks += 1,
                    &mut |_| {},
                    &mut |_| {},
                );
                fired.set(fired.get() + picks);
            }
        });
    h.run();
    h.get_by_label("Tall").click();
    h.run();
    h.run();
    // The whole list renders (clipped by the scroll area) — record
    // where the last row starts before the scroll.
    let last_before = h.get_by_label("Row 39").rect();
    let first = h.get_by_label("Row 0").rect();
    assert!(
        last_before.bottom() > first.top() + 500.0,
        "40 rows overflow the capped popup height"
    );
    // Keyboard focus reaches the last row: the focused row asks to
    // be scrolled into view (run_steps — the scroll target keeps a
    // repaint pending, which the settling run() would reject).
    h.get_by_label("Row 39").focus();
    h.run_steps(4);
    let last_after = h.get_by_label("Row 39").rect();
    assert!(
        last_after.top() < last_before.top(),
        "focus scrolled the last row up into view ({} -> {})",
        last_before.top(),
        last_after.top()
    );
    // The wheel reaches it too: back to the top first, then scroll
    // down through the bar.
    h.get_by_label("Row 0").focus();
    h.run_steps(4);
    let top_again = h.get_by_label("Row 39").rect();
    assert!(top_again.top() > last_after.top(), "focus back scrolled up");
    let over = h.get_by_label("Row 5").rect().center();
    for _ in 0..8 {
        h.hover_at(over);
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -120.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        h.run_steps(2);
    }
    // egui 0.38 scroll physics animate toward the wheel target —
    // give the animation steps to converge before reading geometry.
    h.run_steps(40);
    let wheeled = h.get_by_label("Row 39").rect();
    assert!(
        wheeled.top() < top_again.top(),
        "the wheel scrolled the last row into view"
    );
    // A pick from the tall list commits and closes.
    h.get_by_label("Row 39").click();
    h.run();
    assert_eq!(fired.get(), 1, "the tall-list pick committed");
    assert!(
        h.query_by_label("Row 0").is_none(),
        "the tall menu closed after the pick"
    );
    // The golden: the capped, barred, open tall menu.
    h.get_by_label("Tall").click();
    h.run_steps(4);
    h.get_by_label("Row 0").focus();
    h.run_steps(4);
    h.snapshot_options(
        "dc_ui_ribbon_tall_menu",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(10_000),
    );
}

/// #452 A11: sample rows paint the renderer's own geometry — line
/// weights at true relative thickness, dash patterns at their true
/// on/off ratios, arrowheads as the gallery paths — and a sample row
/// still commits like any row.
#[test]
fn sample_rows_paint_the_renderers_geometry() {
    use dc_ui::ribbon::{MenuEntry, Sample};
    use egui_kittest::kittest::Queryable;
    use std::cell::Cell;
    dc_ui::i18n::pin_english();
    let fired = std::rc::Rc::new(Cell::new(0u32));
    let b = RibbonButton::new(Icon::Shapes, "Samples", dc_ui::ribbon::Action::Macros).menu(vec![
        MenuEntry::new("Hairline", true, dc_ui::ribbon::Action::Macros).sample(Sample::Weight(0.0)),
        MenuEntry::new("1 pt", true, dc_ui::ribbon::Action::Macros).sample(Sample::Weight(0.01389)),
        MenuEntry::new("4 pt", true, dc_ui::ribbon::Action::Macros).sample(Sample::Weight(0.05556)),
        MenuEntry::new("Dash", true, dc_ui::ribbon::Action::Macros).sample(Sample::Dash(2)),
        MenuEntry::new("Dash Dot", true, dc_ui::ribbon::Action::Macros).sample(Sample::Dash(4)),
        MenuEntry::new("Fine Dot", true, dc_ui::ribbon::Action::Macros).sample(Sample::Dash(10)),
        MenuEntry::new("Triangle", true, dc_ui::ribbon::Action::Macros).sample(Sample::Arrow(4)),
        MenuEntry::new("Open V", true, dc_ui::ribbon::Action::Macros).sample(Sample::Arrow(1)),
        MenuEntry::new("Diamond", true, dc_ui::ribbon::Action::Macros).sample(Sample::Arrow(22)),
        MenuEntry::new("Ring", true, dc_ui::ribbon::Action::Macros).sample(Sample::Arrow(20)),
    ]);
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(240.0, 320.0))
        .build_ui({
            let fired = fired.clone();
            move |ui| {
                dc_ui::theme::install(ui.ctx());
                let mut picks = 0u32;
                b.show_small(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_a| picks += 1,
                    &mut |_| {},
                    &mut |_| {},
                );
                fired.set(fired.get() + picks);
            }
        });
    h.run();
    h.get_by_label("Samples").click();
    h.run();
    h.run();
    for row in [
        "Hairline", "1 pt", "4 pt", "Dash", "Dash Dot", "Fine Dot", "Triangle", "Open V",
        "Diamond", "Ring",
    ] {
        assert!(
            h.query_by_label(row).is_some(),
            "the {row} sample row renders"
        );
    }
    // A sample row commits and closes like any row.
    h.get_by_label("Dash").click();
    h.run();
    assert_eq!(fired.get(), 1, "the sample-row pick committed");
    assert!(h.query_by_label("Ring").is_none(), "the menu closed");
    // The golden: the three sample kinds side by side.
    h.get_by_label("Samples").click();
    h.run();
    h.run();
    h.snapshot_options(
        "dc_ui_ribbon_sample_rows",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(10_000),
    );
}

/// #452 A14: a combo carries its live value in the box, the caret
/// opens a plain-row list, and a pick rides `on_combo` with the
/// row's value — the Copy `Action` channel stays untouched.
#[test]
fn combo_picks_carry_their_value() {
    use dc_ui::ribbon::{ComboPick, MenuEntry};
    use egui_kittest::kittest::Queryable;
    use std::cell::RefCell;
    dc_ui::i18n::pin_english();
    let picked: std::rc::Rc<RefCell<Vec<ComboPick>>> = std::rc::Rc::new(RefCell::new(Vec::new()));
    let actions = std::rc::Rc::new(std::cell::Cell::new(0u32));
    let b = RibbonButton::new(Icon::FontA, "Font", Action::Macros)
        .combo()
        .value("Calibri")
        .menu(vec![
            MenuEntry::new("Calibri", true, Action::Macros),
            MenuEntry::new("Carlito", true, Action::Macros),
            MenuEntry::new("Noto Sans", true, Action::Macros),
        ]);
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(240.0, 200.0))
        .build_ui({
            let picked = picked.clone();
            let actions = actions.clone();
            move |ui| {
                dc_ui::theme::install(ui.ctx());
                b.show_small(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_a| {
                        actions.set(actions.get() + 1);
                    },
                    &mut |pick: ComboPick| picked.borrow_mut().push(pick),
                    &mut |_| {},
                );
            }
        });
    h.run();
    // The control's a11y name is its label; the VALUE is painted in
    // the box (pinned by the golden below).
    assert!(
        h.query_by_label("Font").is_some(),
        "the control answers to its name"
    );
    // A15: the CARET zone opens the plain-row list — the box itself
    // arms the inline edit.
    h.get_all_by_label_contains("(dropdown)")
        .next()
        .unwrap()
        .click();
    h.run();
    h.run();
    assert!(h.query_by_label("Carlito").is_some(), "the row list opened");
    // A pick rides on_combo with the row's value; on_action stays
    // untouched and the list closes.
    h.get_by_label("Carlito").click();
    h.run();
    assert_eq!(picked.borrow().len(), 1, "one combo pick fired");
    assert_eq!(picked.borrow()[0].value, "Carlito");
    assert_eq!(actions.get(), 0, "the Action channel did not fire");
    assert!(h.query_by_label("Noto Sans").is_none(), "the list closed");
    // The golden: the live value in the box, the caret beside it.
    h.get_all_by_label_contains("(dropdown)")
        .next()
        .unwrap()
        .click();
    h.run();
    h.run();
    h.snapshot_options(
        "dc_ui_ribbon_combo_value",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(10_000),
    );
}

/// #453 B10: with no live value the box paints BLANK — the mixed
/// selection clears the box (the reference behavior the plan pins);
/// the label stays the control's accessibility name only.
#[test]
fn combo_without_a_value_paints_blank() {
    use egui_kittest::kittest::Queryable;
    dc_ui::i18n::pin_english();
    let b = RibbonButton::new(Icon::FontA, "Font", Action::Macros)
        .combo()
        .enabled(false);
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(200.0, 60.0))
        .build_ui(|ui| {
            dc_ui::theme::install(ui.ctx());
            b.show_small(
                ui,
                &mut |_, _, _, _| {},
                &mut |_| {},
                &mut |_| {},
                &mut |_| {},
            );
        });
    h.run();
    assert!(
        h.query_by_label("Font").is_some(),
        "the control still answers to its name"
    );
    // The blank box is the golden: no painted text beside the icon.
    // The painted control is ~2000 px of the 200×60 canvas — the
    // allowance is a quarter of it (CodeRabbit on PR #716: 10_000
    // would pass a repaint of the whole box).
    h.snapshot_options(
        "dc_ui_ribbon_combo_blank",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(500),
    );
}

/// #453 B17: a long combo value ELIDES inside the box — the German
/// length audit's law. A family name longer than the box trails off
/// with an ellipsis inside the border; the control's full name stays
/// its accessibility label.
#[test]
fn combo_elides_a_long_value_inside_the_box() {
    use egui_kittest::kittest::Queryable;
    dc_ui::i18n::pin_english();
    let long = "Liberation Sans Narrow";
    let b = RibbonButton::new(Icon::FontA, "Font", Action::Macros)
        .combo()
        .width(96.0)
        .value(long);
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(200.0, 60.0))
        .build_ui(|ui| {
            dc_ui::theme::install(ui.ctx());
            b.show_small(
                ui,
                &mut |_, _, _, _| {},
                &mut |_| {},
                &mut |_| {},
                &mut |_| {},
            );
        });
    h.run();
    assert!(
        h.query_by_label("Font").is_some(),
        "the control answers to its name, not its value"
    );
    // The golden pins the pixels: "Liberation S…" inside the border.
    // Same quarter-control allowance as the blank golden
    // (CodeRabbit on PR #716).
    h.snapshot_options(
        "dc_ui_ribbon_combo_elide",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(500),
    );
}

/// #453 B17 (CodeRabbit on PR #716): a box too narrow for even one
/// character plus the ellipsis elides to the ELLIPSIS ALONE — the
/// elision respects the budget at every width; the old fallback
/// returned the FULL text and overflowed exactly when it mattered.
#[test]
fn combo_too_narrow_elides_to_the_ellipsis_alone() {
    use egui_kittest::kittest::Queryable;
    dc_ui::i18n::pin_english();
    // 36 px box: the icon column and caret strip own ~31 px, so the
    // text budget is ~5 px — no glyph plus "…" fits.
    let b = RibbonButton::new(Icon::FontA, "Font", Action::Macros)
        .combo()
        .width(36.0)
        .value("Liberation Sans Narrow");
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(200.0, 60.0))
        .build_ui(|ui| {
            dc_ui::theme::install(ui.ctx());
            b.show_small(
                ui,
                &mut |_, _, _, _| {},
                &mut |_| {},
                &mut |_| {},
                &mut |_| {},
            );
        });
    h.run();
    assert!(
        h.query_by_label("Font").is_some(),
        "the control answers to its name, not its value"
    );
    h.snapshot_options(
        "dc_ui_ribbon_combo_ellipsis_only",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(500),
    );
}

/// #452 A15: the combo's inline edit — a face click arms the edit
/// seeded with the box text, typing edits, Enter validates and
/// commits through `on_combo`, an INVALID input routes the note and
/// commits nothing, and Esc discards.
#[test]
fn combo_inline_edit_commits_valid_and_rejects_invalid() {
    use dc_ui::ribbon::{ComboPick, ComboValidate, MenuEntry};
    use egui_kittest::kittest::Queryable;
    use std::cell::RefCell;
    dc_ui::i18n::pin_english();
    let picked: std::rc::Rc<RefCell<Vec<String>>> = std::rc::Rc::new(RefCell::new(Vec::new()));
    let notes: std::rc::Rc<RefCell<Vec<String>>> = std::rc::Rc::new(RefCell::new(Vec::new()));
    let b = RibbonButton::new(Icon::FontA, "Size", Action::Macros)
        .combo()
        .value("12")
        .validator(ComboValidate::SizePt)
        .menu(vec![MenuEntry::new("12", true, Action::Macros)]);
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(220.0, 120.0))
        .build_ui({
            let picked = picked.clone();
            let notes = notes.clone();
            move |ui| {
                dc_ui::theme::install(ui.ctx());
                b.show_small(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_| {},
                    &mut |pick: ComboPick| {
                        picked.borrow_mut().push(pick.value);
                    },
                    &mut |note: &str| notes.borrow_mut().push(note.to_string()),
                );
            }
        });
    h.run();
    // A face click arms the edit seeded with the box text (the caret
    // opens the list instead). Backspaces clear the seed; typing
    // replaces it; Enter commits a valid size.
    h.get_by_label("Size").click();
    h.run();
    let bs = |h: &egui_kittest::Harness<'_, ()>| {
        h.event(egui::Event::Key {
            key: egui::Key::Backspace,
            physical_key: Some(egui::Key::Backspace),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    };
    bs(&h);
    bs(&h);
    h.get_by_label("Size").type_text("14");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(picked.borrow().len(), 1, "the valid edit committed");
    assert_eq!(picked.borrow()[0], "14");
    assert!(notes.borrow().is_empty(), "no note for a valid edit");
    // An invalid size: the note routes, nothing commits.
    h.get_by_label("Size").click();
    h.run();
    bs(&h);
    bs(&h);
    h.get_by_label("Size").type_text("999");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(
        picked.borrow().len(),
        1,
        "the invalid edit committed nothing"
    );
    assert_eq!(notes.borrow().len(), 1, "the invalid edit routed its note");
    assert!(
        notes.borrow()[0].contains("4"),
        "the note names the bound: {}",
        notes.borrow()[0]
    );
    // Esc discards the pending edit.
    h.get_by_label("Size").type_text("20");
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(picked.borrow().len(), 1, "Esc committed nothing");
    h.get_by_label("Size").click();
    h.run();
    // A non-numeric size is invalid too.
    bs(&h);
    bs(&h);
    h.get_by_label("Size").type_text("abc");
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(picked.borrow().len(), 1, "a non-number committed nothing");
    assert_eq!(notes.borrow().len(), 2, "a non-number routed its note");
}

/// #452: the cascade opens by KEYBOARD too — Enter on the focused
/// row opens the child (URS-1217: no mouse-only gesture), the chain
/// holds while keyboard focus works inside the child, and it closes
/// again once focus leaves the row and its child.
#[test]
fn submenu_opens_from_the_keyboard() {
    use egui_kittest::kittest::Queryable;
    dc_ui::i18n::pin_english();
    let b = cascade_button();
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(520.0, 120.0))
        .build_ui(|ui| {
            dc_ui::theme::install(ui.ctx());
            b.show_small(
                ui,
                &mut |_, _, _, _| {},
                &mut |_| {},
                &mut |_| {},
                &mut |_| {},
            );
        });
    h.run();
    h.get_by_label("Cascade").click();
    h.run();
    h.run();
    // Keyboard-only: focus the cascade row — the pointer stays on
    // the Cascade button, far from the row — and press Enter.
    h.get_by_label("More").focus();
    h.run();
    h.event(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: Some(egui::Key::Enter),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    h.run();
    assert!(
        h.query_by_label("Child A").is_some(),
        "Enter on the focused row opens the cascade"
    );
    // Focus moves into the child — the chain holds with no pointer
    // anywhere near it.
    h.get_by_label("Child B").focus();
    h.run();
    h.run();
    assert!(
        h.query_by_label("Child A").is_some(),
        "the cascade holds while focus is inside the child"
    );
    // Focus leaves the row and the child — the cascade closes.
    h.get_by_label("Top").focus();
    h.run();
    h.run();
    assert!(
        h.query_by_label("Child A").is_none(),
        "the cascade closes once focus leaves the row and its child"
    );
}

/// The palette fixture's 10×6 theme grid: ten columns (Background 1,
/// Text 1, Background 2, Text 2, Accent 1–6) × six shade rows (base,
/// Lighter 80/60/40, Darker 25/50), mixed from a base color — fixture
/// values (the REAL resolved pairs are colordrop's and C13's tests).
fn palette_fixture_grid() -> Vec<Vec<egui::Color32>> {
    let mix = |base: egui::Color32, to: egui::Color32, k: f32| {
        let ch = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k).round() as u8;
        egui::Color32::from_rgb(
            ch(base.r(), to.r()),
            ch(base.g(), to.g()),
            ch(base.b(), to.b()),
        )
    };
    let ramp = |base: &str| -> Vec<egui::Color32> {
        let b = egui::Color32::from_hex(base).unwrap();
        let white = egui::Color32::WHITE;
        let black = egui::Color32::BLACK;
        vec![
            b,
            mix(b, white, 0.8),
            mix(b, white, 0.6),
            mix(b, white, 0.4),
            mix(b, black, 0.25),
            mix(b, black, 0.5),
        ]
    };
    let columns: Vec<Vec<egui::Color32>> = [
        "#FFFFFF", "#000000", "#E7E6E6", "#44546A", "#5B9BD5", "#ED7D31", "#A5A5A5", "#FFC000",
        "#4672C4", "#70AD47",
    ]
    .iter()
    .map(|base| ramp(base))
    .collect();
    // Rows-major: row r holds every column's shade r.
    (0..6)
        .map(|r| columns.iter().map(|col| col[r]).collect())
        .collect()
}

/// #454 C7: the sectioned colour palette's paint — sections in the
/// raster order, the 6×10 theme grid, the ten standard swatches, the
/// recent row, the none and More Colors… rows, the current colour's
/// accent outline. The grid colors here are fixture values (the
/// resolution path is colordrop's own unit tests); the golden pins
/// the LAYOUT and the chrome.
#[test]
fn palette_paints_the_sectioned_grid() {
    dc_ui::i18n::pin_english();
    use dc_ui::ribbon::palette::{palette_ui, PaletteParams};
    // Six rows of ten: base / L80 / L60 / L40 / D25 / D50 across the
    // Office-default columns, hand-resolved from the C0 constants.
    let grid = palette_fixture_grid();
    // The a11y names, 454-D6's slot+step law: the base row is the
    // bare slot, the shaded rows carry the step.
    let steps = [
        "",
        "Lighter 80%",
        "Lighter 60%",
        "Lighter 40%",
        "Darker 25%",
        "Darker 50%",
    ];
    let cols = [
        "Background 1",
        "Text 1",
        "Background 2",
        "Text 2",
        "Accent 1",
        "Accent 2",
        "Accent 3",
        "Accent 4",
        "Accent 5",
        "Accent 6",
    ];
    let grid_names: Vec<Vec<String>> = (0..6)
        .map(|row| {
            (0..10)
                .map(|c| {
                    if steps[row].is_empty() {
                        cols[c].to_string()
                    } else {
                        format!("{}, {}", cols[c], steps[row])
                    }
                })
                .collect()
        })
        .collect();
    let standard: Vec<(String, String)> = [
        ("#C00000", "Dark Red"),
        ("#FF0000", "Red"),
        ("#FFC000", "Orange"),
        ("#FFFF00", "Yellow"),
        ("#92D050", "Light Green"),
        ("#00B050", "Green"),
        ("#00B0F0", "Light Blue"),
        ("#0070C0", "Blue"),
        ("#002060", "Dark Blue"),
        ("#7030A0", "Purple"),
    ]
    .iter()
    .map(|(h, n)| (h.to_string(), n.to_string()))
    .collect();
    let recent = vec![
        "#FACCA7".to_string(),
        "#4E8EC2".to_string(),
        "#92D050".to_string(),
    ];
    let params = PaletteParams {
        use_default: "Use Default".into(),
        theme_colors: "Theme Colors".into(),
        standard_colors: "Standard Colors".into(),
        recent_colors: "Recent Colors".into(),
        none_label: Some("No Fill".into()),
        more_colors: "More Colors…".into(),
        grid: &grid,
        grid_names: &grid_names,
        standard: &standard,
        recent: &recent,
        // The current colour IS a grid swatch (accent 1 base) — its
        // cell carries the accent outline in the golden.
        current: Some(egui::Color32::from_hex("#5B9BD5").unwrap()),
    };
    let mut picks: Vec<dc_ui::ribbon::palette::PalettePick> = Vec::new();
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(280.0, 420.0))
        .build_ui(move |ui| {
            dc_ui::theme::install(ui.ctx());
            let mut on = |pick: dc_ui::ribbon::palette::PalettePick| {
                picks.push(pick);
            };
            palette_ui(ui, &params, &mut on);
        });
    h.run();
    h.run();
    h.snapshot_options(
        "dc_ui_ribbon_color_palette",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(10_000),
    );
}

/// #454 C8: the palette's behaviour — swatches carry their accessible
/// names, a CLICK commits (the theme swatch reports its LOGICAL
/// column/row), Enter on a focused swatch commits too (no mouse-only
/// gesture), and the Standard/Use Default/none/More Colors… rows all
/// report their picks. The close itself rides the popup wiring (C10's
/// interaction tests); here the callback IS the commit under test.
#[test]
fn palette_swatches_commit_by_click_and_enter() {
    use dc_ui::ribbon::palette::{palette_ui, PaletteParams, PalettePick};
    dc_ui::i18n::pin_english();
    let grid = palette_fixture_grid();
    let steps = [
        "",
        "Lighter 80%",
        "Lighter 60%",
        "Lighter 40%",
        "Darker 25%",
        "Darker 50%",
    ];
    let cols = [
        "Background 1",
        "Text 1",
        "Background 2",
        "Text 2",
        "Accent 1",
        "Accent 2",
        "Accent 3",
        "Accent 4",
        "Accent 5",
        "Accent 6",
    ];
    let grid_names: Vec<Vec<String>> = (0..6)
        .map(|row| {
            (0..10)
                .map(|c| {
                    if steps[row].is_empty() {
                        cols[c].to_string()
                    } else {
                        format!("{}, {}", cols[c], steps[row])
                    }
                })
                .collect()
        })
        .collect();
    let standard: Vec<(String, String)> = [
        ("#C00000", "Dark Red"),
        ("#FF0000", "Red"),
        ("#FFC000", "Orange"),
        ("#FFFF00", "Yellow"),
        ("#92D050", "Light Green"),
        ("#00B050", "Green"),
        ("#00B0F0", "Light Blue"),
        ("#0070C0", "Blue"),
        ("#002060", "Dark Blue"),
        ("#7030A0", "Purple"),
    ]
    .iter()
    .map(|(h, n)| (h.to_string(), n.to_string()))
    .collect();
    let recent: Vec<String> = vec![];
    let params = PaletteParams {
        use_default: "Use Default".into(),
        theme_colors: "Theme Colors".into(),
        standard_colors: "Standard Colors".into(),
        recent_colors: "Recent Colors".into(),
        none_label: Some("No Fill".into()),
        more_colors: "More Colors…".into(),
        grid: &grid,
        grid_names: &grid_names,
        standard: &standard,
        recent: &recent,
        current: None,
    };
    // The picks land in a shared log the closure can push into.
    let picks: std::rc::Rc<std::cell::RefCell<Vec<PalettePick>>> = Default::default();
    let sink = picks.clone();
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(280.0, 460.0))
        .build_ui(move |ui| {
            dc_ui::theme::install(ui.ctx());
            let sink = sink.clone();
            let mut on = move |pick: PalettePick| {
                sink.borrow_mut().push(pick);
            };
            palette_ui(ui, &params, &mut on);
        });
    h.run();
    h.run();

    use egui_kittest::kittest::Queryable;
    let last = |picks: &std::rc::Rc<std::cell::RefCell<Vec<PalettePick>>>| {
        picks.borrow_mut().pop().expect("a pick landed")
    };
    // The a11y name law: a shaded swatch is reachable by its
    // slot+step name (C8's first gate).
    // Enter on the focused swatch commits (keyboard parity).
    h.get_by_label("Accent 1, Darker 25%").focus();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(
        last(&picks),
        PalettePick::Theme { col: 4, row: 4 },
        "Enter committed Accent 1, Darker 25%"
    );

    // A click commits its logical column/row.
    let n: Vec<_> = h.get_all_by_label_contains("Use Default").collect();
    let m: Vec<_> = h.get_all_by_label_contains("Theme Colors").collect();
    eprintln!(
        "DBG after enter: 'Use Default': {}  'Theme Colors': {}",
        n.len(),
        m.len()
    );
    drop(n);
    drop(m);
    h.run();
    for probe_label in [
        "Background 1",
        "Accent 1",
        "Accent 2",
        "Accent 3",
        "Accent 6",
    ] {
        let n = h.get_all_by_label_contains(probe_label).count();
        eprintln!("DBG '{probe_label}': {n}");
    }
    let all: Vec<_> = h.get_all_by_label_contains("Accent").collect();
    eprintln!("DBG 'Accent' node count: {}", all.len());
    struct DebugFn<F: Fn(&mut std::fmt::Formatter<'_>) -> std::fmt::Result>(F);
    impl<F: Fn(&mut std::fmt::Formatter<'_>) -> std::fmt::Result> std::fmt::Debug for DebugFn<F> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            (self.0)(f)
        }
    }
    for (i, n) in all.iter().enumerate().take(4) {
        let s = format!(
            "{:?}",
            DebugFn(|f| { egui_kittest::kittest::debug_fmt_node(n, f) })
        );
        eprintln!("DBG node {i}: {}", s.lines().next().unwrap_or(""));
        eprintln!("DBG node {i} rect: {:?}", n.rect());
    }
    h.get_by_label("Accent 5, Lighter 40%").click();
    h.run();
    assert_eq!(
        last(&picks),
        PalettePick::Theme { col: 8, row: 3 },
        "the click reports the logical (col, row)"
    );

    // The rows and the fixed swatches report their picks.
    h.get_by_label("Blue").click();
    h.run();
    assert_eq!(
        last(&picks),
        PalettePick::Literal("#0070C0".into()),
        "a Standard swatch carries its hex"
    );
    h.get_by_label("Use Default").click();
    h.run();
    assert_eq!(last(&picks), PalettePick::UseDefault);
    h.get_by_label("No Fill").click();
    h.run();
    assert_eq!(last(&picks), PalettePick::None);
    h.get_by_label("More Colors…").click();
    h.run();
    assert_eq!(last(&picks), PalettePick::MoreColors);
}

/// #454 C11: the current-value bar's three states under the icon —
/// filled (a uniform colour), slashed (the none read), double-slashed
/// (a mixed selection) — one golden pinning all three side by side.
#[test]
fn color_bar_paints_the_three_states() {
    dc_ui::i18n::pin_english();
    use dc_ui::ribbon::control::ColorBar;
    let mk = |bar: Option<ColorBar>| {
        dc_ui::ribbon::RibbonButton::new(
            dc_ui::ribbon::Icon::Bucket,
            "Fill",
            dc_ui::ribbon::Action::FillMenu,
        )
        .color_bar(bar)
    };
    let buttons = vec![
        (
            "uniform",
            mk(Some(ColorBar::Filled(egui::Color32::from_rgb(
                0xB5, 0xD8, 0x56,
            )))),
        ),
        ("none", mk(Some(ColorBar::Slashed))),
        ("mixed", mk(Some(ColorBar::DoubleSlashed))),
        ("absent", mk(None)),
    ];
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(120.0, 130.0))
        .build_ui(move |ui| {
            dc_ui::theme::install(ui.ctx());
            for (_name, b) in &buttons {
                b.show_small(
                    ui,
                    &mut |_, _, _, _| {},
                    &mut |_| {},
                    &mut |_| {},
                    &mut |_| {},
                );
            }
        });
    h.run();
    h.run();
    // A tight budget: the golden is 120×130 and each bar is 16×3 —
    // a missing bar must FAIL, not ride the allowance (the 10k house
    // budget would swallow the whole image; CodeRabbit on PR #724).
    h.snapshot_options(
        "dc_ui_ribbon_color_bar",
        &egui_kittest::SnapshotOptions::new()
            .threshold(3.0)
            .max_failed_pixels(60),
    );
}
