//! Data tab content (#252 fidelity sweep). Visio group order:
//! **External Data · Shape Data · Data Graphics · Display Options**
//! (M6-planned, except External Data's window and Refresh All, which
//! landed with #32 W2.8). Legend left for Insert ▸ Diagram Parts;
//! the two window toggles fold into their owning groups.

use super::{big, grid, stack, Action, Group, Icon, MenuEntry, RibbonButton, TabCtx};

pub(crate) fn groups(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<Group> {
    vec![
        Group::new(s.msg_external_data(), external_data_cols(s, ctx)),
        Group::new(s.msg_shape_data(), shape_data_cols(s)),
        Group::new(s.msg_data_graphics(), data_graphics_cols(s)),
        Group::new(s.msg_display_options(), display_options_cols(s)),
    ]
}

fn external_data_cols(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<super::Col> {
    // The web build carries no dc-data reader (#511): nothing is
    // behind the import or the refresh there.
    let native_doc = ctx.has_doc && cfg!(not(target_arch = "wasm32"));
    vec![
        // The reference's three tall buttons, in its order (#32
        // W2.8). Quick Import runs over today's sources (CSV, JSON,
        // SQLite — #604 W2.9a; Excel workbooks — #605 W3.1);
        // Custom Import is the mapping-layer exchange surface with no
        // engine behind it yet — its wizard
        // is built (app/data_selector.rs) and the entry stays
        // disabled (#605 W3.3+).
        big(
            RibbonButton::new(Icon::Open, s.msg_quick_import(), Action::QuickImport)
                .enabled(native_doc)
                .tip(s.msg_quick_import_tip()),
        ),
        big(
            RibbonButton::new(Icon::Shapes, s.msg_custom_import(), Action::Macros)
                .enabled(false)
                .tip(s.msg_custom_import_tip()),
        ),
        // Refresh All ▾. A whole-face Menu (#452 A2 dropped the
        // `.split()`: making the face fire the refresh command would
        // be a behaviour change to a live command, out of #452's
        // scope — the click opens the menu and the command is its
        // first row); Refresh Data… is the W2.9d chooser; AutoLink
        // After Refresh has nothing behind it yet.
        big(
            RibbonButton::new(Icon::Refresh, s.msg_refresh_all(), Action::RefreshAll)
                .enabled(native_doc)
                .menu(vec![
                    MenuEntry::new(s.msg_refresh_all(), native_doc, Action::RefreshAll),
                    MenuEntry::new(
                        s.msg_refresh_data_ellipsis(),
                        native_doc && ctx.has_recordsets,
                        Action::RefreshData,
                    )
                    .tip(s.msg_refresh_data_tip()),
                    MenuEntry::new(s.msg_autolink_after_refresh(), false, Action::Macros)
                        .separator()
                        .tip(s.msg_autolink_after_refresh_tip()),
                ])
                .tip(s.msg_refresh_all_tip()),
        ),
        grid(vec![
            vec![RibbonButton::new(Icon::Link, "", Action::LinkData)
                .alt(s.msg_link_data_to_shapes())
                .enabled(ctx.has_recordsets)
                .tip(s.msg_link_data_tip())],
            vec![RibbonButton::new(Icon::Magnet, "", Action::AutoLink)
                .alt(s.msg_automatically_link())
                .enabled(ctx.has_recordsets)
                .tip(s.msg_auto_link_tip())],
        ]),
        stack(vec![RibbonButton::new(
            Icon::Units,
            s.msg_external_data_window(),
            Action::ToggleExternalData,
        )
        .enabled(ctx.has_doc)
        .tip(s.msg_external_data_window())]),
    ]
}

fn shape_data_cols(s: &'static crate::l10n::L10nLanguage) -> Vec<super::Col> {
    vec![
        big(
            RibbonButton::new(Icon::ShapeSheet, s.msg_shape_data_window(), Action::Macros)
                .enabled(false)
                .tip(s.msg_shape_data_window_m6()),
        ),
        stack(vec![RibbonButton::new(
            Icon::Field,
            s.msg_define_shape_data(),
            Action::Macros,
        )
        .enabled(false)
        .tip(s.msg_define_shape_data_m6())]),
    ]
}

fn data_graphics_cols(s: &'static crate::l10n::L10nLanguage) -> Vec<super::Col> {
    vec![
        big(
            RibbonButton::new(Icon::DataGraphic, s.msg_data_graphics(), Action::Macros)
                .enabled(false)
                .tip(s.msg_data_graphics_m6()),
        ),
        grid(vec![vec![
            RibbonButton::new(Icon::Effects, "", Action::Macros)
                .alt(s.msg_create_new_data_graphic())
                .enabled(false)
                .tip(s.msg_data_graphics_m6()),
            RibbonButton::new(Icon::Pen, "", Action::Macros)
                .alt(s.msg_edit_data_graphic())
                .enabled(false)
                .tip(s.msg_data_graphics_m6()),
        ]]),
    ]
}

fn display_options_cols(s: &'static crate::l10n::L10nLanguage) -> Vec<super::Col> {
    vec![stack(vec![RibbonButton::new(
        Icon::Check,
        s.msg_display_data_graphics(),
        Action::Macros,
    )
    .enabled(false)
    .tip(s.msg_show_hide_data_graphics_on_the_p())])]
}
