//! The ribbon dropdown's row model (#452 A6, DS-024): the flyout rows
//! gain check marks, the current-value accent mark, leading icon and
//! painted-sample columns, nested submenus and the right-aligned
//! shortcut hint column. Defaults reproduce the pre-#452 plain label
//! row exactly — the A7 painter composes the new columns AROUND the
//! same `egui::Button`, so plain rows stay pixel-identical.

use super::control::ToggleState;
use super::{Action, Icon};

/// A painted sample a row can lead with instead of an icon (DS-024):
/// the sample IS what the row picks, drawn as the renderer draws it
/// (A10 exposes dc's primitives; A11 paints through them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sample {
    /// A line at a stroke weight (inches, the `LineWeight` cell's
    /// unit) — the Weight ▸ gallery's rows.
    Weight(f32),
    /// A dash pattern (`LinePattern` 2–23) stroked at the sample
    /// weight — the Dashes ▸ gallery's rows.
    Dash(u8),
    /// An arrowhead (`EndArrow` pattern id) — the Arrows ▸ gallery's
    /// rows.
    Arrow(u8),
}

/// One entry of a ribbon dropdown (pre-#452 fields) plus the DS-024
/// row furniture. Enablement is baked at build time from the same
/// [`TabCtx`](super::TabCtx) snapshot the layout is a pure function
/// of (FS-048's context-sensitivity).
#[derive(Clone, Debug)]
pub struct MenuEntry {
    pub label: String,
    pub enabled: bool,
    pub action: Action,
    /// A rule above this entry — Visio's grouped menus (the Data tab's
    /// Refresh All menu sets its option apart from its commands).
    pub separator: bool,
    /// The entry's tooltip — a disabled command says what it is and
    /// what it is waiting for, the ribbon buttons' rule.
    pub tip: Option<String>,
    /// A leading check mark (DS-024): `On` paints the check glyph,
    /// `Off` reserves the column and paints nothing, `Mixed` paints
    /// the indeterminate dash (the reference's toggle rows:
    /// `design/connectors-dropdown.png`'s checked "Show Line Jumps").
    pub check: ToggleState,
    /// The current-value accent mark: the row that IS the setting
    /// carries it (the orientation rule's selection box,
    /// `design/orientation-dropdown.png`).
    pub current: bool,
    /// A leading icon column (`view/task-panes-dropdown.png`).
    pub icon: Option<Icon>,
    /// A painted sample column (weight/dash/arrowhead), leading
    /// instead of the icon.
    pub sample: Option<Sample>,
    /// A nested submenu: the row cascades instead of picking
    /// (`design/variants-colours.png`'s Colors ▶).
    pub submenu: Vec<MenuEntry>,
    /// The right-aligned shortcut hint column (DS-024's keyboard
    /// affordance).
    pub hint: Option<String>,
}

impl MenuEntry {
    pub fn new(label: impl Into<String>, enabled: bool, action: Action) -> Self {
        MenuEntry {
            label: label.into(),
            enabled,
            action,
            separator: false,
            tip: None,
            check: ToggleState::Off,
            current: false,
            icon: None,
            sample: None,
            submenu: Vec::new(),
            hint: None,
        }
    }
    /// Draw a separator rule above this entry.
    pub fn separator(mut self) -> Self {
        self.separator = true;
        self
    }
    /// Carry a tooltip (shown live, and on hover while disabled).
    pub fn tip(mut self, tip: impl Into<String>) -> Self {
        self.tip = Some(tip.into());
        self
    }
    /// Lead with a check mark in the state given (DS-024).
    pub fn check(mut self, state: ToggleState) -> Self {
        self.check = state;
        self
    }
    /// Mark this row as the setting's current value (the accent
    /// mark, DS-024).
    pub fn current(mut self) -> Self {
        self.current = true;
        self
    }
    /// Lead with an icon.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Lead with a painted sample of what the row picks.
    pub fn sample(mut self, sample: Sample) -> Self {
        self.sample = Some(sample);
        self
    }
    /// Cascade into a nested submenu instead of picking.
    pub fn submenu(mut self, entries: Vec<MenuEntry>) -> Self {
        self.submenu = entries;
        self
    }
    /// Carry a right-aligned shortcut hint (e.g. "Ctrl+V").
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A6's contract: the defaults ARE the pre-#452 plain row — no
    /// check, no mark, no columns, no submenu, no hint. The A7
    /// painter's plain-row path must paint these exactly as today.
    #[test]
    fn defaults_reproduce_the_plain_row() {
        let e = MenuEntry::new("Page", true, Action::ShowPageSheet);
        assert_eq!(e.check, ToggleState::Off);
        assert!(!e.current);
        assert!(e.icon.is_none());
        assert!(e.sample.is_none());
        assert!(e.submenu.is_empty());
        assert!(e.hint.is_none());
        assert!(!e.separator);
        assert!(e.tip.is_none());
    }

    /// The builder extensions set what they name, leaving the rest.
    #[test]
    fn builders_set_their_columns() {
        let e = MenuEntry::new("Theme", true, Action::Macros)
            .check(ToggleState::On)
            .current()
            .icon(Icon::Shapes)
            .sample(Sample::Dash(2))
            .submenu(vec![MenuEntry::new("Child", true, Action::Macros)])
            .hint("Ctrl+T");
        assert_eq!(e.check, ToggleState::On);
        assert!(e.current);
        assert!(e.icon.is_some(), "the icon column is set");
        assert_eq!(e.sample, Some(Sample::Dash(2)));
        assert_eq!(e.submenu.len(), 1);
        assert_eq!(e.submenu[0].label, "Child");
        assert_eq!(e.hint.as_deref(), Some("Ctrl+T"));
    }

    /// The pre-#452 builders (separator, tip) still compose with the
    /// new ones — the shipped call sites keep compiling and behaving.
    #[test]
    fn legacy_builders_still_compose() {
        let e = MenuEntry::new("AutoLink", false, Action::Macros)
            .separator()
            .tip("waiting");
        assert!(e.separator);
        assert_eq!(e.tip.as_deref(), Some("waiting"));
        assert_eq!(e.check, ToggleState::Off);
    }
}
