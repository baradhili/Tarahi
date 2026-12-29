//! View tab content (#252 fidelity sweep). Visio group order:
//! **Views · Show · Visual Aids · Zoom · Window · Macros**. Visual
//! Aids moves ahead of Zoom and absorbs Connection Points from Show;
//! "Fit Window" renames to Visio's Whole Page; the new Window group
//! is placeholder (Switch Windows maps to the strip's #192 switcher
//! eventually).

use super::{big, grid, stack, Action, Group, Icon, RibbonButton, ShowFrom, TabCtx};

pub(crate) fn groups(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<Group> {
    vec![
        Group::new(s.msg_views(), views_cols(s, ctx)),
        Group::new(s.msg_show(), show_grid(s, ctx)),
        Group::new(s.msg_visual_aids(), visual_aids_cols(s, ctx)),
        Group::new(s.msg_zoom(), zoom_cols(s, ctx)),
        Group::new(s.msg_window(), window_cols(s)),
        Group::new(
            s.msg_macros(),
            vec![big(RibbonButton::new(
                Icon::Macro,
                s.msg_macros(),
                Action::Macros,
            ))],
        ),
    ]
}

fn views_cols(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<super::Col> {
    vec![
        big(
            // #209 step 7: Presentation Mode is real — hides the
            // chrome (full screen since #130); Esc or the status-bar
            // button restores (the stale "planned" tip retired with
            // the feature).
            RibbonButton::new(
                Icon::Presentation,
                s.msg_presentation_mode(),
                Action::PresentationMode,
            )
            .enabled(ctx.has_doc)
            .selected(ctx.chrome_hidden)
            .tip(s.msg_presentation_mode()),
        ),
        // #130: Slide Show — the read-only, page-at-a-time
        // presentation (full screen, keyboard advance, hyperlink
        // jumps); the button runs it from the first page, F5's rule.
        big(RibbonButton::new(
            Icon::Play,
            s.msg_slide_show(),
            Action::Slideshow(ShowFrom::First),
        )
        .enabled(ctx.has_doc)
        .tip(s.msg_slide_show_f5())),
    ]
}

fn show_grid(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<super::Col> {
    vec![grid(vec![
        vec![
            RibbonButton::new(Icon::Rulers, s.msg_rulers(), Action::ToggleRulers)
                .selected(ctx.show_rulers),
            RibbonButton::new(Icon::Grid, s.msg_grid(), Action::ToggleGrid).selected(ctx.show_grid),
        ],
        vec![
            RibbonButton::new(Icon::Shapes, s.msg_guides(), Action::Macros)
                .enabled(false)
                .tip(s.msg_guides_planned_113_s_objects_exi()),
            RibbonButton::new(Icon::Delete, s.msg_page_breaks(), Action::Macros)
                .enabled(false)
                .tip(s.msg_page_breaks_planned()),
        ],
        vec![
            // Q4 default: the comments pane toggle stays on View (the
            // pane itself; Review owns comment authoring).
            RibbonButton::new(Icon::Comment, s.msg_comments(), Action::ToggleComments)
                .selected(ctx.show_comments),
            // #211 (URS-1051): Task Panes is a real dropdown — Pan &
            // Zoom opens from it. Visio lists Size & Position under it
            // too; the #210 standalone button ("until Task Panes is a
            // menu") retires with the menu. #452: an app-owned Menu —
            // the click dispatches the action, which opens the app's
            // pointer-anchored popup.
            RibbonButton::new(Icon::Shapes, s.msg_task_panes(), Action::TaskPanesMenu)
                .enabled(ctx.has_doc)
                .menu_app()
                .tip(s.msg_task_panes_tip()),
        ],
    ])]
}

fn visual_aids_cols(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<super::Col> {
    vec![
        stack(vec![
            RibbonButton::new(Icon::Grid, s.msg_dynamic_grid(), Action::ToggleDynamicGrid)
                .selected(ctx.dynamic_grid)
                .tip(s.msg_alignment_and_spacing_hints_whil()),
            RibbonButton::new(Icon::Shapes, s.msg_conn_points(), Action::Macros)
                .enabled(false)
                .tip(s.msg_show_connection_points_planned_m()),
        ]),
        stack(vec![
            RibbonButton::new(Icon::Magnet, s.msg_snap_glue(), Action::SnapGlue)
                .selected(ctx.snap_dlg_open)
                .tip(s.msg_configure_snap_and_glue_targets()),
            // #209 step 2: the AutoConnect toggle is real — the same
            // document bit the status-bar Connect chip drives (the
            // stale "planned" tip retires with the feature).
            RibbonButton::new(
                Icon::Connector,
                s.msg_autoconnect(),
                Action::ToggleAutoConnect,
            )
            .enabled(ctx.has_doc)
            .selected(ctx.autoconnect)
            .tip(s.msg_autoconnect_tip()),
        ]),
    ]
}

fn zoom_cols(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<super::Col> {
    vec![
        stack(vec![
            RibbonButton::new(Icon::ZoomIn, "", Action::ZoomIn)
                .alt(s.msg_zoom_in())
                .tip(s.msg_zoom_in_tip()),
            RibbonButton::new(Icon::ZoomOut, "", Action::ZoomOut)
                .alt(s.msg_zoom_out())
                .tip(s.msg_zoom_out_tip()),
        ]),
        grid(vec![
            vec![
                RibbonButton::new(Icon::ZoomIn, "100%", Action::Zoom100),
                // Visio's Whole Page (was "Fit Window").
                RibbonButton::new(Icon::Fit, s.msg_whole_page(), Action::FitPage)
                    .tip(s.msg_fit_the_whole_page_in_the_window()),
            ],
            vec![
                // #209 step 3: Page Width is real — a width fit, not
                // a mode.
                RibbonButton::new(Icon::Fit, s.msg_page_width(), Action::FitPageWidth)
                    .enabled(ctx.has_doc)
                    .tip(s.msg_fit_the_page_width_in_the_window()),
                // #209 step 3: the Zoom dialog (the stale "planned"
                // tip retires with the feature).
                RibbonButton::new(Icon::Shapes, s.msg_zoom_menu(), Action::ZoomDialog)
                    .enabled(ctx.has_doc)
                    .tip(s.msg_zoom_level_tip()),
            ],
        ]),
        stack(vec![
            // Q5 default: kept (Shift+Z exists).
            RibbonButton::new(
                Icon::ZoomSelection,
                s.msg_selection(),
                Action::ZoomSelection,
            )
            .tip(s.msg_zoom_to_selection_shift_z()),
        ]),
    ]
}

fn window_cols(s: &'static crate::l10n::L10nLanguage) -> Vec<super::Col> {
    vec![grid(vec![
        vec![
            // #304: the Language command is RETIRED — the UI language
            // switches only in File ▸ Options (the View ▸ Window
            // dialog is gone).
            RibbonButton::new(Icon::New, s.msg_new_window(), Action::Macros)
                .enabled(false)
                .tip(s.msg_new_window_planned_single_window()),
            RibbonButton::new(Icon::Shapes, s.msg_arrange_all(), Action::Macros)
                .enabled(false)
                .tip(s.msg_arrange_windows_planned()),
        ],
        vec![
            RibbonButton::new(Icon::Shapes, s.msg_split(), Action::Macros)
                .enabled(false)
                .tip(s.msg_split_view_planned()),
            RibbonButton::new(Icon::Fit, s.msg_switch_windows(), Action::Macros)
                .enabled(false)
                .tip(s.msg_switch_documents_the_tab_strip_s()),
        ],
    ])]
}
