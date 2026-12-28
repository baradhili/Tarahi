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
}
