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
            b.show_small(ui, &mut |_, _, _| {}, &mut |_| {});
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
        impl<F: Fn(&mut std::fmt::Formatter<'_>) -> std::fmt::Result> std::fmt::Debug
            for DebugFn<F>
        {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                (self.0)(f)
            }
        }
        let s = format!(
            "{:?}",
            DebugFn(|f| {
                egui_kittest::kittest::debug_fmt_node(&node, f)
            })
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
            RibbonButton::new(Icon::ShapeSheet, "RowsMenu", Action::ShowShapeSheet).menu(vec![
                MenuEntry::new("Row", true, Action::ShowPageSheet),
            ]),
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
    assert_eq!(strip.right(), face_r.right(), "the strip hugs the right edge");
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
                b.show_small(ui, &mut |_btn, r, z| zones.push((z, r.width())), &mut |_| {});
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
