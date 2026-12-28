//! Widget-level ribbon control tests (#452): `RibbonButton` and its
//! dropdown rows driven WITHOUT an `App` — the control-widget
//! system's own contract (kinds, a11y, zoning, combos), the
//! `Harness::build_ui` precedent of `icon_pixels.rs`.

mod common;

use dc_ui::ribbon::{Action, Icon, MenuEntry, RibbonButton};

/// Paint one small button standalone and hand the harness back.
fn small_button(b: RibbonButton) -> egui_kittest::Harness<'static, ()> {
    let mut h = common::kittest_harness()
        .with_size(egui::vec2(220.0, 60.0))
        .build_ui(move |ui| {
            dc_ui::theme::install(ui.ctx());
            b.show_small(ui, &mut |_, _| {}, &mut |_| {});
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
