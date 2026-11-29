//! Developer tab content (#212 fidelity to the Developer-ribbon spec
//! pair — DS-015 Code/Add-ins, DS-016 Controls/Shape Design, DS-017
//! Stencil/Show/Hide). Visio group order: **Code · Add-ins · Controls
//! · Shape Design · Stencil · Show/Hide**. Commands whose backend has
//! not landed ship disabled (VBA macros M7, add-in hosting M8, ActiveX
//! controls, boolean operations, stencil authoring #241, the drawing
//! tools); the Show ShapeSheet dropdown (FS-048) routes the three
//! EXISTING sheet actions, its "Shape" entry context-gated on a
//! selection. The Drawing Explorer checkbox opens the FS-044/DS-019
//! panel (app/explorer.rs).

use super::{Action, Group, Icon, MenuEntry, RibbonButton, TabCtx, big, stack};

pub(crate) fn groups(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<Group> {
    vec![
        Group::new(s.msg_code(), code_cols(s)),
        Group::new(s.msg_add_ins(), addins_cols(s)),
        Group::new(s.msg_controls(), controls_cols(s)),
        Group::new(s.msg_shape_design(), shape_design_cols(s, ctx)),
        Group::new(s.msg_stencil(), stencil_cols(s)),
        Group::new(s.msg_show_hide(), show_hide_cols(s, ctx)).tail_divider(),
    ]
}

/// DS-015: big Visual Basic + big Macros, then the stacked small trio
/// Record Macro · Pause Recording · Macro Security — all awaiting the
/// VBA milestone (#38), so all disabled.
fn code_cols(s: &'static crate::l10n::L10nLanguage) -> Vec<super::Col> {
    vec![
        big(
            RibbonButton::new(Icon::CodeTags, s.msg_visual_basic(), Action::Macros)
                .enabled(false)
                .tip(s.msg_vba_arrives_with_m7_vsdm()),
        ),
        big(
            RibbonButton::new(Icon::Macro, s.msg_macros(), Action::Macros)
                .enabled(false)
                .tip(s.msg_macros_arrive_with_m7_vba_vsdm_m()),
        ),
        stack(vec![
            RibbonButton::new(Icon::Record, s.msg_record_macro(), Action::Macros)
                .enabled(false)
                .tip(s.msg_record_macro_tip()),
            RibbonButton::new(Icon::Pause, s.msg_pause_recording(), Action::Macros)
                .enabled(false)
                .tip(s.msg_pause_recording_tip()),
            RibbonButton::new(Icon::ShieldCheck, s.msg_macro_security(), Action::Macros)
                .enabled(false)
                .tip(s.msg_macro_security_m7()),
        ]),
    ]
}

/// DS-015: big COM Add-ins + the big Insert dropdown — no Add-in
/// Manager button (the spec places only these two). Both await their
/// backends (M8 hosting, the ActiveX scope call).
fn addins_cols(s: &'static crate::l10n::L10nLanguage) -> Vec<super::Col> {
    vec![
        big(
            RibbonButton::new(Icon::Puzzle, s.msg_com_add_ins(), Action::Macros)
                .enabled(false)
                .tip(s.msg_add_in_hosting_arrives_with_m8()),
        ),
        big(
            RibbonButton::new(Icon::CursorClick, s.msg_insert(), Action::Macros)
                .split()
                .enabled(false)
                .tip(s.msg_insert_tip()),
        ),
    ]
}

/// DS-016: the stacked small trio Design Mode · Properties · View
/// Code — the ActiveX surface, disabled until that scope call lands.
fn controls_cols(s: &'static crate::l10n::L10nLanguage) -> Vec<super::Col> {
    vec![stack(vec![
        RibbonButton::new(Icon::PencilRuler, s.msg_design_mode(), Action::Macros)
            .enabled(false)
            .tip(s.msg_design_mode_likely_cut_scope_cal()),
        RibbonButton::new(Icon::TableCog, s.msg_properties(), Action::Macros)
            .enabled(false)
            .tip(s.msg_properties_tip()),
        RibbonButton::new(Icon::CodeTags, s.msg_view_code(), Action::Macros)
            .enabled(false)
            .tip(s.msg_view_code_tip()),
    ])]
}

/// DS-016: big Show ShapeSheet (dropdown, FS-048 — the one working
/// command, routing the existing Shape/Page/Document sheet actions
/// with "Shape" gated on a selection) + big Rectangle (dropdown; the
/// drawing tools are planned); the middle Operations/Group stack and
/// the right Shape Name/Behavior/Protection stack, disabled per the
/// contract.
fn shape_design_cols(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<super::Col> {
    vec![
        big(
            RibbonButton::new(Icon::ShapeSheet, s.msg_show_shapesheet(), Action::ShowShapeSheet)
                .menu(vec![
                    MenuEntry::new(
                        s.msg_shapesheet_scope_shape(),
                        ctx.has_sel,
                        Action::ShowShapeSheet,
                    ),
                    MenuEntry::new(
                        s.msg_shapesheet_scope_page(),
                        ctx.has_doc,
                        Action::ShowPageSheet,
                    ),
                    MenuEntry::new(
                        s.msg_shapesheet_scope_document(),
                        ctx.has_doc,
                        Action::ShowDocumentSheet,
                    ),
                ])
                .tip(s.msg_show_shapesheet_menu_tip()),
        ),
        big(
            RibbonButton::new(Icon::RectTool, s.msg_rectangle(), Action::Macros)
                .split()
                .enabled(false)
                .tip(s.msg_rectangle_tip()),
        ),
        stack(vec![
            RibbonButton::new(Icon::Shapes, s.msg_operations(), Action::Macros)
                .split()
                .enabled(false)
                .tip(s.msg_boolean_shape_operations_planned()),
            RibbonButton::new(Icon::Group, s.msg_group(), Action::Macros)
                .split()
                .enabled(false)
                .tip(s.msg_group_dropdown_planned()),
        ]),
        stack(vec![
            RibbonButton::new(Icon::RenameBox, s.msg_shape_name(), Action::Macros)
                .enabled(false)
                .tip(s.msg_shape_name_tip()),
            RibbonButton::new(Icon::Tune, s.msg_behavior(), Action::Macros)
                .enabled(false)
                .tip(s.msg_shape_behavior_planned()),
            RibbonButton::new(Icon::Lock, s.msg_protection(), Action::Macros)
                .enabled(false)
                .tip(s.msg_shape_protection_planned()),
        ]),
    ]
}

/// DS-017: the two big New Stencil buttons side by side — stencil
/// authoring is #241's scope.
fn stencil_cols(s: &'static crate::l10n::L10nLanguage) -> Vec<super::Col> {
    vec![
        big(
            RibbonButton::new(Icon::New, s.msg_new_stencil_metric(), Action::Macros)
                .enabled(false)
                .tip(s.msg_new_stencil_metric_tip()),
        ),
        big(
            RibbonButton::new(Icon::New, s.msg_new_stencil_us_units(), Action::Macros)
                .enabled(false)
                .tip(s.msg_new_stencil_us_units_tip()),
        ),
    ]
}

/// DS-017: the three checkboxes — Document Stencil (no pane yet),
/// Drawing Explorer (the FS-044/DS-019 panel — the one wired toggle,
/// checked while the panel is open), and Master Explorer (DS-004
/// ships it disabled).
fn show_hide_cols(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<super::Col> {
    vec![stack(vec![
        RibbonButton::new(Icon::Shapes, s.msg_document_stencil(), Action::Macros)
            .check()
            .enabled(false)
            .tip(s.msg_document_stencil_planned()),
        RibbonButton::new(
            Icon::Shapes,
            s.msg_drawing_explorer(),
            Action::ToggleDrawingExplorer,
        )
        .check()
        .enabled(ctx.has_doc)
        .selected(ctx.explorer_open)
        .tip(s.msg_drawing_explorer_tip()),
        RibbonButton::new(Icon::Shapes, s.msg_master_explorer(), Action::Macros)
            .check()
            .enabled(false)
            .tip(s.msg_master_explorer_tip()),
    ])]
}
