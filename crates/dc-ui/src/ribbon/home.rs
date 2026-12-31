//! Home tab content (#252 fidelity sweep). Visio group order:
//! **Clipboard · Font · Paragraph · Tools · Shape Styles · Arrange ·
//! Editing**. The Select cluster lives in the Editing group's Select
//! dropdown since the owner ruling on #456 (2026-12-22) — Visio's
//! layout; Sub/Superscript, Clear Formatting and Line Spacing moved
//! to the text dialog's tabs per the #252 disposition. Compact tiers
//! (icon-only tool grid, 2-wide Arrange clusters) keep the WIRED
//! groups inside a 1280 px window; the Editing group (#115 phase 4)
//! carries the FS 1 layout — Change Shape placeholder plus the
//! Find/Layers/Select dropdown stack.

use super::{big, grid, stack, Action, Group, Icon, MenuEntry, RibbonButton, TabCtx};
use crate::app::Tool;

pub(crate) fn groups(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<Group> {
    let has_sel = ctx.has_sel;
    let multi_sel = ctx.multi_sel;
    let tri_sel = ctx.tri_sel;
    vec![
        Group::new(s.msg_clipboard(), clipboard_cols(s, ctx, has_sel)),
        // #453 B15 (453-D2): the launchers name their dialogs as the
        // reference does; the Text dialog itself is #712 — the click
        // keeps the status note until it lands.
        Group::new(s.msg_font(), vec![font_grid(s, ctx)])
            .with_launcher()
            .launcher_tip(s.msg_font_launcher_tip()),
        Group::new(s.msg_paragraph(), paragraph_grid(s, ctx))
            .with_launcher()
            .launcher_tip(s.msg_paragraph_launcher_tip()),
        Group::new(s.msg_tools(), tools_cols(s, ctx)),
        Group::new(s.msg_shape_styles(), shape_styles_cols(s, ctx)),
        Group::new(s.msg_arrange(), arrange_cols(s, ctx, multi_sel, tri_sel)),
        // Visio's Editing group (FS 1, #115 phase 4's fidelity pass):
        // Change Shape as the large split button — the placeholder
        // chrome now, the real swap-master gallery is #131 — beside
        // the small dropdown stack. Find… opens the Find dialog
        // (#115 phase 2) with Replace… behind it (phase 3); Layers is
        // a placeholder until its issue. Select is the stack's third
        // dropdown (owner ruling on #456, 2026-12-22 — Visio folds
        // Select All / Select by Type / Area Select / Lasso Select
        // here): wired where the mechanism exists, the Area Select
        // row disabled until #628; Clear is not in the spec's group.
        Group::new(s.msg_editing(), editing_cols(s, ctx)),
    ]
}

/// FS 1 §3.1–3.2: the large Change Shape split button, then the small
/// dropdown stack (Find, Layers, Select).
fn editing_cols(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<super::Col> {
    vec![
        big(
            RibbonButton::new(Icon::ChangeShape, s.msg_change_shape(), Action::ChangeShape)
                .enabled(ctx.has_doc && ctx.has_sel && !ctx.multi_sel)
                .split()
                .tip(s.msg_change_shape_tip()),
        ),
        stack(vec![
            RibbonButton::new(Icon::Find, "", Action::FindMenu)
                .alt(s.msg_find())
                .enabled(ctx.has_doc)
                .menu_app()
                .tip(s.msg_find()),
            RibbonButton::new(Icon::Layers, "", Action::Macros)
                .alt(s.msg_layers())
                .enabled(false)
                .split()
                .tip(s.msg_layers_planned()),
            // The owner ruling on #456 (2026-12-22): Visio's Select
            // dropdown rides the stack now. Wired where the mechanism
            // exists — Select All, Select by Type, Lasso (the former
            // beside-Clipboard cluster folded in) — and the Area
            // Select row stays disabled until #628 builds the tool
            // ("disabled if there is no mech behind it"). The nominal
            // action is the command-activation route (Tell Me / the
            // keytip); the mouse keeps the button's own flyout. #452
            // A2: a whole-face Menu (dropped `.split()` — keeping the
            // click's below-button flyout byte-identical; a real
            // split would fire the action from the face, a behaviour
            // change out of #452's scope).
            RibbonButton::new(Icon::Pointer, "", Action::SelectMenu)
                .alt(s.msg_select())
                .enabled(ctx.has_doc)
                .menu(select_menu_entries(s))
                .tip(s.msg_select()),
        ]),
    ]
}

/// The Select dropdown's four rows — the ONE definition both surfaces
/// share: the ribbon button's flyout (mouse) and the app-owned
/// pointer-anchored popup (Tell Me / the Select keytip — the
/// command-activation route, PR #630's CodeRabbit round 3).
pub(crate) fn select_menu_entries(s: &'static crate::l10n::L10nLanguage) -> Vec<MenuEntry> {
    vec![
        MenuEntry::new(s.msg_select_all(), true, Action::SelectAll)
            .tip(s.msg_select_every_shape_on_the_page_c()),
        MenuEntry::new(s.msg_select_by_type_menu(), true, Action::SelectByType)
            .tip(s.msg_select_shapes_by_type_master_or()),
        MenuEntry::new(s.msg_lasso_select(), true, Action::LassoTool)
            .tip(s.msg_lasso_select_drag_a_freehand_tra()),
        MenuEntry::new(s.msg_area_select(), false, Action::Macros).tip(s.msg_area_select_planned()),
    ]
}

fn clipboard_cols(
    s: &'static crate::l10n::L10nLanguage,
    ctx: &TabCtx,
    has_sel: bool,
) -> Vec<super::Col> {
    vec![
        big(
            RibbonButton::new(Icon::Paste, s.msg_paste(), Action::Macros)
                .enabled(false)
                .split()
                .tip(s.msg_clipboard_planned_for_a_later_mi()),
        ),
        grid(vec![
            vec![
                RibbonButton::new(Icon::Cut, "", Action::Macros)
                    .alt(s.msg_cut())
                    .enabled(false)
                    .tip(s.msg_cut_planned()),
                RibbonButton::new(Icon::Copy, "", Action::Macros)
                    .alt(s.msg_copy())
                    .enabled(false)
                    .tip(s.msg_copy_planned()),
            ],
            vec![
                RibbonButton::new(Icon::Painter, s.msg_format_painter(), Action::FormatPainter)
                    .enabled(has_sel)
                    .selected(ctx.painter_armed)
                    .tip(s.msg_copy_the_selection_s_formatting()),
            ],
        ]),
    ]
}

fn font_grid(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> super::Col {
    let has_sel = ctx.has_sel;
    grid(vec![
        vec![
            // #453 B10/B11: the Font and Size combos live — the box
            // carries the selection's uniform value (blank on mixed,
            // the reference's cleared box), the caret opens the real
            // list (installed families / the standard sizes) with the
            // current value marked, and a face click arms the inline
            // edit: a typed name commits only when it resolves to an
            // installed family (the shell's law), a typed size rides
            // the existing clamp.
            RibbonButton::new(Icon::FontA, s.msg_font(), Action::TextFontFamily)
                .combo()
                .width(96.0)
                .enabled(has_sel)
                .value(ctx.text.font.clone().unwrap_or_default())
                .validator(super::combo::ComboValidate::NonEmpty)
                .menu(super::combo::font_family_rows(
                    ctx.fonts_loading,
                    &ctx.font_families,
                    ctx.text.font.as_deref(),
                ))
                .tip(s.msg_font()),
            RibbonButton::new(Icon::FontA, s.msg_font_size_tip(), Action::TextFontSize)
                .combo()
                // Wide enough for the largest two-digit size text
                // ("12" ≈ 13 px) plus the combo chrome (border, value
                // inset, caret strip ≈ 31 px) — at 40 the text budget
                // could not fit a single digit + ellipsis
                // (CodeRabbit on PR #716).
                .width(52.0)
                .enabled(has_sel)
                .value(
                    ctx.text
                        .size_pt
                        .map(super::combo::size_text)
                        .unwrap_or_default(),
                )
                .validator(super::combo::ComboValidate::SizePt)
                .menu(super::combo::standard_size_rows(ctx.text.size_pt))
                .tip(s.msg_font_size_tip()),
            RibbonButton::new(Icon::Grow, "", Action::FontGrow)
                .alt(s.msg_font_increase())
                .enabled(has_sel)
                .tip(s.msg_font_increase_tip()),
            RibbonButton::new(Icon::Shrink, "", Action::FontShrink)
                .alt(s.msg_font_decrease())
                .enabled(has_sel)
                .tip(s.msg_font_decrease_tip()),
        ],
        vec![
            // #453 B4: Bold/Italic live — plain toggles whose chip
            // fills on a uniform-on selection and outlines on a mixed
            // one (B3's ctx through A13). Tips are Visio's wording;
            // no accelerator is bound in app/keys.rs, so none is
            // claimed.
            RibbonButton::new(Icon::Bold, "", Action::TextBold)
                .alt(s.msg_bold())
                .enabled(has_sel)
                .toggle(ctx.text.bold)
                .tip(s.msg_bold()),
            RibbonButton::new(Icon::Italic, "", Action::TextItalic)
                .alt(s.msg_italic())
                .enabled(has_sel)
                .toggle(ctx.text.italic)
                .tip(s.msg_italic()),
            // #453 B6: Underline and Strikethrough live as PLAIN
            // toggles — the 2016 rasters show no caret on U (the
            // full-res strip: only Change Case and Text Color carry
            // carets in this row; B0's note).
            RibbonButton::new(Icon::Underline, "", Action::TextUnderline)
                .alt(s.msg_underline())
                .enabled(has_sel)
                .toggle(ctx.text.underline)
                .tip(s.msg_underline()),
            RibbonButton::new(Icon::Strike, "", Action::TextStrike)
                .alt(s.msg_strikethrough())
                .enabled(has_sel)
                .toggle(ctx.text.strike)
                .tip(s.msg_strikethrough()),
            // #453 B12 (453-D4): Change Case — a Menu whose four
            // rows write `Char.Case` 0/1/2 and Style bit 8 (small
            // caps, #700); the uniform case's row carries the
            // current-value mark (DS-024). The nominal action is
            // the first row's (the ShowShapeSheet pattern).
            RibbonButton::new(
                Icon::TextCase,
                "",
                Action::TextCase(super::TextCaseKind::Normal),
            )
            .alt(s.msg_text_case())
            .enabled(has_sel)
            .menu({
                use super::TextCaseKind as K;
                [
                    (K::Normal, s.msg_text_case_normal()),
                    (K::AllCaps, s.msg_text_case_all_caps()),
                    (K::InitialCaps, s.msg_text_case_capitalize_each_word()),
                    (K::SmallCaps, s.msg_text_case_small_caps()),
                ]
                .into_iter()
                .map(|(kind, label)| {
                    let mut e = super::MenuEntry::new(label, true, Action::TextCase(kind));
                    if ctx.text.case == Some(kind) {
                        e = e.current();
                    }
                    e
                })
                .collect::<Vec<_>>()
            })
            .tip(s.msg_text_case()),
            // #150/#454 C10: the Text Color button hosts the shared
            // palette (MenuSource::App — the caret the reference
            // carries); a pick writes the Character row-0 Color cell
            // across the selection (#73's ColorTarget::Text path).
            RibbonButton::new(Icon::TextColor, "", Action::TextColorMenu)
                .alt(s.msg_text_color())
                .enabled(has_sel)
                .menu_app()
                .color_bar(ctx.colors.text)
                .tip(s.msg_text_color_tip()),
        ],
    ])
}

fn paragraph_grid(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<super::Col> {
    let has_sel = ctx.has_sel;
    // B7: the alignment family is a radio — exactly the uniform
    // value's button paints its chip (a mixed or empty selection
    // paints none). Justify ships against #701 (its render is flush
    // left today); the commit and pressed state are correct.
    let align = |v: u8| ctx.text.align == Some(v);
    vec![
        grid(vec![
            vec![
                RibbonButton::new(Icon::Align, "", Action::TextAlign(0))
                    .alt(s.msg_text_align_left())
                    .enabled(has_sel)
                    .selected(align(0))
                    .tip(s.msg_text_align_left()),
                RibbonButton::new(Icon::AlignCenter, "", Action::TextAlign(1))
                    .alt(s.msg_align_center())
                    .enabled(has_sel)
                    .selected(align(1))
                    .tip(s.msg_align_center()),
                RibbonButton::new(Icon::AlignRight, "", Action::TextAlign(2))
                    .alt(s.msg_text_align_right())
                    .enabled(has_sel)
                    .selected(align(2))
                    .tip(s.msg_text_align_right()),
                // #453 B8 (453-D1): a PLAIN toggle — the 2016 rasters
                // show no caret on Bullets (bullet STYLES live in the
                // text dialog's Bullets tab per #252's disposition).
                RibbonButton::new(Icon::Bullets, "", Action::TextBullets)
                    .alt(s.msg_bullets())
                    .enabled(has_sel)
                    .toggle(ctx.text.bullets)
                    .tip(s.msg_bullets()),
            ],
            vec![
                RibbonButton::new(Icon::Justify, "", Action::TextAlign(3))
                    .alt(s.msg_justify())
                    .enabled(has_sel)
                    .selected(align(3))
                    .tip(s.msg_justify()),
                // #453 B14 (453-D7): Numbering stays a placeholder —
                // no witnessed cells, no renderer support (the B0
                // note) — and no caret: 453-D1's plain-control rule
                // (the rasters show none).
                RibbonButton::new(Icon::Numbering, "", Action::Macros)
                    .alt(s.msg_numbering())
                    .enabled(false)
                    .tip(s.msg_numbering_planned()),
                // #453 B9 (453-D6): one DefaultTabStop step per click,
                // floored at 0 — chosen, unwitnessed (B0's note).
                RibbonButton::new(Icon::IndentLess, "", Action::TextIndentLess)
                    .alt(s.msg_decrease_indent())
                    .enabled(has_sel)
                    .tip(s.msg_decrease_indent()),
                RibbonButton::new(Icon::IndentMore, "", Action::TextIndentMore)
                    .alt(s.msg_increase_indent())
                    .enabled(has_sel)
                    .tip(s.msg_increase_indent()),
            ],
        ]),
        stack(vec![RibbonButton::new(
            Icon::TextDirection,
            "",
            Action::Macros,
        )
        .alt(s.msg_text_direction())
        .enabled(false)
        .tip(s.msg_text_direction_planned())]),
    ]
}

fn tools_cols(s: &'static crate::l10n::L10nLanguage, ctx: &TabCtx) -> Vec<super::Col> {
    vec![
        stack(vec![
            RibbonButton::new(Icon::Pointer, "", Action::PointerTool)
                .alt(s.msg_pointer_tool())
                .selected(ctx.tool == Tool::Pointer)
                .tip(s.msg_pointer_tool_select_and_drag_esc()),
            RibbonButton::new(Icon::Connector, "", Action::ConnectorTool)
                .alt(s.msg_connector())
                .selected(ctx.tool == Tool::Connector)
                .tip(s.msg_connector_tool_status()),
        ]),
        stack(vec![
            RibbonButton::new(Icon::ConnPoint, "", Action::ConnPointTool)
                .alt(s.msg_conn_point())
                .selected(ctx.tool == Tool::ConnectionPoint)
                .tip(
                    "Connection Point tool: click a shape to add a connection \
                 point; click one to select it (Delete removes)",
                ),
            RibbonButton::new(Icon::Pen, "", Action::FreeformTool)
                .alt(s.msg_freeform())
                .selected(ctx.tool == Tool::Freeform)
                .tip(
                    "Freeform tool (#132): drag on the page to draw freehand \
                 geometry — the stroke becomes an editable shape (Esc finishes)",
                ),
        ]),
        // #283: Visio's pan affordance as a discoverable tool — the
        // two-button-mouse/trackpad case the shell never covered.
        stack(vec![RibbonButton::new(Icon::Hand, "", Action::PanTool)
            .alt(s.msg_pan())
            .selected(ctx.tool == Tool::Pan)
            .tip(s.msg_pan_tip())]),
        // Visio's shape-drawing tools, compact icon tier (planned).
        grid(vec![
            vec![
                RibbonButton::new(Icon::TextTool, "", Action::Macros)
                    .alt(s.msg_text_tool())
                    .enabled(false)
                    .tip(s.msg_text_tool_planned_double_click_e()),
                RibbonButton::new(Icon::RectTool, "", Action::Macros)
                    .alt(s.msg_rectangle_tool())
                    .enabled(false)
                    .tip(s.msg_rectangle_tool_planned()),
            ],
            vec![
                RibbonButton::new(Icon::EllipseTool, "", Action::Macros)
                    .alt(s.msg_ellipse_tool())
                    .enabled(false)
                    .tip(s.msg_ellipse_tool_planned()),
                RibbonButton::new(Icon::LineTool, "", Action::Macros)
                    .alt(s.msg_line_tool())
                    .enabled(false)
                    .tip(s.msg_line_tool_planned()),
            ],
            vec![RibbonButton::new(Icon::Stamp, "", Action::Macros)
                .alt(s.msg_stamp_tool())
                .enabled(false)
                .tip(s.msg_stamp_tool_planned())],
        ]),
    ]
}

fn shape_styles_cols(
    s: &'static crate::l10n::L10nLanguage,
    ctx: &TabCtx,
) -> Vec<super::Col> {
    let has_sel = ctx.has_sel;
    vec![
        big(
            RibbonButton::new(Icon::Theme, s.msg_quick_styles(), Action::Macros)
                .enabled(false)
                .tip(s.msg_style_gallery_planned()),
        ),
        stack(vec![
            // #454 C10: the Fill / Line buttons are Menu-kind palette
            // hosts — the whole face opens the sectioned palette
            // (MenuSource::App), which adds the caret neither had.
            // #454 C11: each button's current-value bar — filled for
            // a uniform colour, slashed on the none read,
            // double-slashed on a mixed selection, absent with no
            // selection.
            RibbonButton::new(Icon::Bucket, s.msg_fill(), Action::FillMenu)
                .enabled(has_sel)
                .menu_app()
                .color_bar(ctx.colors.fill)
                .tip(s.msg_shape_fill_color()),
            RibbonButton::new(Icon::Pen, s.msg_line(), Action::LineMenu)
                .enabled(has_sel)
                .menu_app()
                .color_bar(ctx.colors.line)
                .tip(s.msg_line_color_label()),
            RibbonButton::new(Icon::Effects, s.msg_effects(), Action::Macros)
                .enabled(false)
                .tip(s.msg_shape_effects_planned()),
        ]),
    ]
}

fn arrange_cols(
    s: &'static crate::l10n::L10nLanguage,
    ctx: &TabCtx,
    multi_sel: bool,
    tri_sel: bool,
) -> Vec<super::Col> {
    vec![
        stack(vec![
            RibbonButton::new(Icon::BringFront, "", Action::Macros)
                .alt(s.msg_bring_forward())
                .enabled(false)
                .tip(s.msg_bring_forward_planned()),
            RibbonButton::new(Icon::SendBack, "", Action::Macros)
                .alt(s.msg_send_backward())
                .enabled(false)
                .tip(s.msg_send_backward_planned()),
        ]),
        grid(vec![
            vec![
                RibbonButton::new(Icon::Group, "", Action::Group)
                    .alt(s.msg_group())
                    .enabled(multi_sel)
                    .tip(s.msg_group_the_selection_one_undo_ste()),
                RibbonButton::new(Icon::Group, "", Action::Ungroup)
                    .alt(s.msg_ungroup())
                    .enabled(ctx.sel_group)
                    .tip(s.msg_ungroup_the_selected_group_s()),
            ],
            vec![
                RibbonButton::new(Icon::Rotate, "", Action::RotateLeft)
                    .alt(s.msg_rotate_left())
                    .enabled(ctx.has_sel)
                    .tip(s.msg_rotate_the_selection_90_counter()),
                RibbonButton::new(Icon::Rotate, "", Action::RotateRight)
                    .alt(s.msg_rotate_right())
                    .enabled(ctx.has_sel)
                    .tip(s.msg_rotate_the_selection_90_clockwis()),
            ],
            vec![
                RibbonButton::new(Icon::SelectionPane, "", Action::Macros)
                    .alt(s.msg_selection_pane())
                    .enabled(false)
                    .tip(s.msg_selection_pane_planned_112_shell()),
                RibbonButton::new(Icon::Check, "", Action::AlignToPage)
                    .alt(s.msg_to_page())
                    .selected(ctx.align_to_page)
                    .tip(s.msg_align_against_the_page_instead_o()),
            ],
        ]),
        grid(vec![
            vec![
                RibbonButton::new(Icon::Align, "", Action::AlignLeft)
                    .alt(s.msg_align_left())
                    .enabled(multi_sel)
                    .tip(s.msg_align_left_edges_first_selected()),
                RibbonButton::new(Icon::AlignCenter, "", Action::AlignHCenter)
                    .alt(s.msg_center())
                    .enabled(multi_sel)
                    .tip(s.msg_align_vertical_centers()),
                RibbonButton::new(Icon::AlignRight, "", Action::AlignRight)
                    .alt(s.msg_align_right())
                    .enabled(multi_sel)
                    .tip(s.msg_align_right_edges()),
            ],
            vec![
                RibbonButton::new(Icon::AlignTop, "", Action::AlignTop)
                    .alt(s.msg_align_top())
                    .enabled(multi_sel)
                    .tip(s.msg_align_top_edges()),
                RibbonButton::new(Icon::AlignMiddle, "", Action::AlignVCenter)
                    .alt(s.msg_middle())
                    .enabled(multi_sel)
                    .tip(s.msg_align_horizontal_middles()),
                RibbonButton::new(Icon::AlignBottom, "", Action::AlignBottom)
                    .alt(s.msg_align_bottom())
                    .enabled(multi_sel)
                    .tip(s.msg_align_bottom_edges()),
            ],
            vec![
                RibbonButton::new(Icon::DistH, "", Action::DistributeH)
                    .alt(s.msg_dist_h())
                    .enabled(tri_sel)
                    .tip(s.msg_even_horizontal_spacing_3_shapes()),
                RibbonButton::new(Icon::DistV, "", Action::DistributeV)
                    .alt(s.msg_dist_v())
                    .enabled(tri_sel)
                    .tip(s.msg_even_vertical_spacing_3_shapes()),
            ],
        ]),
    ]
}
