//! The ribbon's control-widget kinds (#452, DS-023): every painted
//! control carries exactly ONE [`ControlKind`] (invariant I1) plus a
//! [`MenuSource`] saying where its dropdown content lives. The
//! pre-#452 `combo`/`split`/`check` bools could not express a real
//! split button — a face that fires the command and a separate
//! arrow strip that opens the rows — because "split with rows" and
//! "menu with rows" painted and clicked identically (one whole-face
//! rect, one click route). The kinds make the distinction the
//! widget system's foundation: later waves wire Paste-shaped
//! controls as real splits without widget changes.
//!
//! | Kind | Paint | Click |
//! |---|---|---|
//! | Button | plain | fires the action |
//! | Split | caret, two zones once rows arrive (A4–A5) | face fires, arrow opens |
//! | Menu | caret | opens the dropdown |
//! | Check | tick box in the icon slot | fires the action |
//! | Combo | bordered box with value text + caret | opens the list (A14+) |

/// What one ribbon control IS — the paint and hit-zoning contract
/// (DS-023). Builder-set, never mutated after build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKind {
    /// A plain command button: icon + label, one hit rect, the click
    /// fires the action.
    Button,
    /// A split button: the face is the command, a 11–12 px arrow
    /// strip at the trailing/bottom edge opens the rows (DS-023).
    /// Without rows it keeps the caret-only placeholder behavior
    /// (invariant I4) until its wave wires the menu.
    Split,
    /// A dropdown menu button: the whole face opens the flyout (the
    /// pre-#452 `.menu()` behavior, kept for Menu-kind controls).
    Menu,
    /// A checkbox (the Show/Hide tier, DS-017): tick box painted in
    /// the icon slot, `selected` is the checked state.
    Check,
    /// A combo box (font name / size): bordered value field with a
    /// caret; the list and the inline edit are the combo system's.
    Combo,
}

/// A toggle's tri-state (#452, DS-024): Off, On, or the mixed
/// "partially on" state a multi-selection carries when only part of
/// it has the property. `Mixed` paints the outline-only chip (A12);
/// a row check paints the indeterminate dash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToggleState {
    #[default]
    Off,
    On,
    Mixed,
}

/// #453 B3 (FS-051): the Font/Paragraph commands' selection snapshot
/// — a tri-state per toggle and the uniform values the combos and
/// one-of-N marks paint, classified over the selection through A13's
/// [`SelValue`](crate::app::selvalue::SelValue) and carried in
/// [`TabCtx`](super::TabCtx). `None` reads as "nothing selected or
/// the selection disagrees": the combos paint blank, no one-of-N row
/// is marked, no chip paints.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextFmtCtx {
    /// `Character.Style` bit 1 (Bold).
    pub bold: ToggleState,
    /// `Character.Style` bit 2 (Italic).
    pub italic: ToggleState,
    /// `Character.Style` bit 4 (Underline).
    pub underline: ToggleState,
    /// `Character.Strikethru` ≠ 0.
    pub strike: ToggleState,
    /// `Paragraph.Bullet` ≠ 0 (B8's pressed state).
    pub bullets: ToggleState,
    /// `Paragraph.HorzAlign` 0–3 when the selection agrees.
    pub align: Option<u8>,
    /// The Change Case row the selection is in (B12's marked row).
    pub case: Option<super::TextCaseKind>,
    /// `Character.Font` when the selection agrees on one family.
    pub font: Option<String>,
    /// `Character.Size` in POINTS when the selection agrees.
    pub size_pt: Option<f64>,
}

/// #454 C11 (DS-025): the current-value bar under a colour button's
/// icon — a filled bar for a uniform value, a slashed bar for
/// "none" (pattern 0), a double-slashed bar for a mixed selection.
/// `None` (no bar) when nothing is selected or the read is
/// unreadable. Read fresh from the selection through A13 on
/// `version` change — never cached across edits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorBar {
    /// Every selected shape agrees on this colour.
    Filled(egui::Color32),
    /// The target reads none (FillPattern / LinePattern 0).
    Slashed,
    /// The selected shapes disagree.
    DoubleSlashed,
}

/// The three ribbon colour buttons' bar states, one per target
/// (#454 C11) — `None` paints no bar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ColorCtx {
    /// The Shape Styles group's Fill button.
    pub fill: Option<ColorBar>,
    /// The Line button.
    pub line: Option<ColorBar>,
    /// The Font group's Text Color button.
    pub text: Option<ColorBar>,
}

/// Paint the bar inside the icon slot's bottom edge (`icon_r`): a
/// 16×3 strip with a hairline frame — filled for
/// [`ColorBar::Filled`], white with the diagonal mark(s) for
/// [`ColorBar::Slashed`] / [`ColorBar::DoubleSlashed`]. Big buttons
/// have no bar (the three hosts are small controls).
pub(crate) fn paint_color_bar(ui: &egui::Ui, icon_r: egui::Rect, bar: ColorBar, enabled: bool) {
    let t = crate::theme::shell_tokens(ui.visuals());
    let bar_r = egui::Rect::from_min_size(
        egui::pos2(icon_r.left() + 1.0, icon_r.bottom() - 3.5),
        egui::vec2(16.0, 3.0),
    );
    let ink = if enabled { t.label } else { t.label_disabled };
    let hair = egui::Stroke::new(0.8, egui::Color32::from_gray(120));
    let painter = ui.painter();
    match bar {
        ColorBar::Filled(c) => {
            painter.rect_filled(bar_r, 1.0, c);
            painter.rect_stroke(bar_r, 1.0, hair, egui::StrokeKind::Middle);
        }
        ColorBar::Slashed | ColorBar::DoubleSlashed => {
            painter.rect_filled(bar_r, 1.0, egui::Color32::WHITE);
            painter.rect_stroke(bar_r, 1.0, hair, egui::StrokeKind::Middle);
            // One full-width diagonal for none; two SHORT separated
            // diagonals for mixed — both inside the bar (a 3 px offset
            // of a 12 px span overlapped into one blob and ran past
            // the edge; CodeRabbit on PR #724).
            let slash = |x0: f32, x1: f32| {
                painter.line_segment(
                    [
                        egui::pos2(bar_r.left() + x0, bar_r.bottom() - 0.5),
                        egui::pos2(bar_r.left() + x1, bar_r.top() + 0.5),
                    ],
                    egui::Stroke::new(1.1, ink),
                );
            };
            match bar {
                ColorBar::Slashed => slash(2.0, 14.0),
                _ => {
                    slash(2.0, 6.5);
                    slash(9.5, 14.0);
                }
            }
        }
    }
}

/// Which zone of a zoned control an observation (badge rect, a11y
/// node, keytip) belongs to (#452 A4, DS-023): a Split with rows is
/// TWO controls — the face runs the command, the arrow strip opens
/// the rows. Every other kind is one `Face` zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlZone {
    /// The command face: the whole control minus a zoned Split's
    /// arrow strip.
    Face,
    /// The 11–12 px arrow strip of a zoned Split (DS-023).
    Arrow,
}

use egui::Rect;

/// DS-023's arrow-strip geometry (invariant I3): 12 px wide on small
/// controls (a trailing column at the physical right edge — the
/// caret's own column, unmirrored under RTL per 452-D5), 12 px tall
/// on big ones (a bottom strip through the caret's row).
pub(crate) const ARROW_STRIP: f32 = 12.0;

/// The arrow strip's rect inside a laid-out control rect. `big`
/// picks the big-button orientation (bottom strip) over the small
/// one (trailing column).
pub(crate) fn arrow_strip(r: Rect, big: bool) -> Rect {
    if big {
        // The big caret paints at r.top() + 47.0; the strip centers
        // on it and spans the control's width.
        let cy = r.top() + 47.0;
        Rect::from_min_max(
            egui::pos2(r.left(), cy - ARROW_STRIP / 2.0),
            egui::pos2(r.right(), cy + ARROW_STRIP / 2.0),
        )
    } else {
        // The small caret paints at r.right() - 6.0 — the strip's
        // center column.
        Rect::from_min_max(
            egui::pos2(r.right() - ARROW_STRIP, r.top()),
            egui::pos2(r.right(), r.bottom()),
        )
    }
}

/// Where a dropdown-owning control's content comes from (#452).
/// Orthogonal to the rows data itself: `Rows` is the ribbon-built
/// [`MenuEntry`](super::MenuEntry) list; `App` means the ACTION opens
/// an app-owned popup anchored at the dispatch pointer (the Task
/// Panes rule) and the ribbon never paints rows for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuSource {
    /// No dropdown: the click fires the action (Buttons, Checks,
    /// Combos, and Splits whose wave has not landed).
    #[default]
    None,
    /// The `menu` rows paint the flyout below the control.
    Rows,
    /// The app owns the content: the click dispatches the action,
    /// which opens an app-owned popup (Task Panes, Find, Select).
    App,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// I1's substrate: the five kinds and three sources are pairwise
    /// distinct discriminants — one control paints exactly one kind.
    #[test]
    fn kinds_and_sources_are_distinct() {
        let kinds = [
            ControlKind::Button,
            ControlKind::Split,
            ControlKind::Menu,
            ControlKind::Check,
            ControlKind::Combo,
        ];
        for (i, a) in kinds.iter().enumerate() {
            for b in &kinds[i + 1..] {
                assert_ne!(a, b);
            }
        }
        let sources = [MenuSource::None, MenuSource::Rows, MenuSource::App];
        for (i, a) in sources.iter().enumerate() {
            for b in &sources[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    /// I3: the strip is 12 px on its narrow axis and hugs the caret's
    /// own position — a trailing column on small controls, a bottom
    /// strip on big ones, both spanning the control's other axis.
    #[test]
    fn arrow_strip_geometry() {
        let small = egui::Rect::from_min_size(egui::pos2(100.0, 10.0), egui::vec2(80.0, 22.0));
        let s = arrow_strip(small, false);
        assert_eq!(s.width(), 12.0);
        assert_eq!(s.right(), small.right());
        assert_eq!(s.top(), small.top());
        assert_eq!(s.bottom(), small.bottom());
        // The painted caret sits at r.right() - 6.0: the strip's
        // center column.
        assert_eq!(s.center().x, small.right() - 6.0);

        let big = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(58.0, 72.0));
        let b = arrow_strip(big, true);
        assert_eq!(b.height(), 12.0);
        assert_eq!(b.left(), big.left());
        assert_eq!(b.right(), big.right());
        // The painted big caret sits at r.top() + 47.0: the strip's
        // center row.
        assert_eq!(b.center().y, big.top() + 47.0);
    }
}
