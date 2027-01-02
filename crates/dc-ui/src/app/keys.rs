//! Keyboard input: shortcut handling and the Alt keytip mode
//! (badges collected in `crate::keytips`).

use super::*;

impl App {
    pub(super) fn handle_shortcuts(&mut self, ctx: &Context) {
        // #130: the Slide Show owns the keyboard at the modal tier —
        // the same precedence the Options dialog has (#304): while
        // the show runs, keytips and the application shortcuts stand
        // down and the show's own map decides everything.
        if self.slideshow.is_some() {
            self.keytips.disarm();
            self.slideshow_keys(ctx);
            return;
        }
        // The repair report is MODAL — the same Options-dialog tier
        // (#304): while it shows, the application shortcuts stand
        // down; a Ctrl+S must not save over the drawing from under
        // the report (CodeRabbit round 4 on #361 — the keytip gate
        // alone disarmed only bare Alt). It sits ABOVE the Tell Me
        // branch (round 5): a Tell Me opened during the repair
        // flight must not arm `tellme_enter` and execute a command
        // (a Save) from under the report.
        if self.repair_report.is_some() {
            self.keytips.disarm();
            return;
        }
        // #204 step 3: while the Tell Me panel is open it owns the
        // keyboard — arrows walk the results (wrapping), Enter runs
        // the selected command (a faded row does nothing, per the
        // acceptance), Esc closes the panel and returns the keys to
        // the canvas. It stands BEFORE the keytip mode and the
        // dialog/tool Esc paths so one press cannot do two things.
        // (Keeping the focus in the query field while the arrows
        // drive the panel is step 4's wiring, when the field lands.)
        if self.tellme_open {
            let rows = self.tellme_rows();
            let n = rows.len();
            let mut close = false;
            let mut arrows = false;
            ctx.input(|i| {
                if n > 0 {
                    if i.key_pressed(egui::Key::ArrowDown) {
                        self.tellme_sel = (self.tellme_sel + 1) % n;
                        arrows = true;
                    }
                    if i.key_pressed(egui::Key::ArrowUp) {
                        self.tellme_sel = (self.tellme_sel + n - 1) % n;
                        arrows = true;
                    }
                }
                if i.key_pressed(egui::Key::Escape) {
                    close = true;
                }
            });
            // #204 (CodeRabbit PR review): the panel owns the keyboard
            // while open, so the keys it acts on never reach the query
            // field — Enter (whose singleline handler surrenders
            // focus, dead-ending drill refinement and the faded-row
            // no-op; captured here, RESOLVED after the field applies
            // this frame's typing, see `tab_strip`) and the arrows the
            // selection walk uses (they would move the field's caret).
            // ArrowLeft/Right stay the field's (query editing).
            let mut consumed = vec![egui::Key::Enter];
            if arrows {
                consumed.push(egui::Key::ArrowDown);
                consumed.push(egui::Key::ArrowUp);
            }
            ctx.input(|i| {
                if i.key_pressed(egui::Key::Enter) {
                    self.tellme_enter = true;
                }
            });
            ctx.input_mut(|i| {
                i.events.retain(
                    |e| !matches!(e, egui::Event::Key { key, .. } if consumed.contains(key)),
                );
            });
            if close {
                self.tellme_open = false;
                self.tellme_query.clear();
                self.tellme_sel = 0;
                self.tellme_enter = false;
                // #204 steps 3–4: closing restores focus to the
                // canvas — surrender the field so the keyboard goes
                // back to the app.
                ctx.memory_mut(|m| m.surrender_focus(crate::tellme::field_id()));
            }
            return;
        }
        // #304: the Options dialog is MODAL — while it is up the
        // application shortcuts (Ctrl+Z/N/S…) never fire and keytips
        // stand down; the dialog's own fields own the keyboard (a
        // Ctrl+Z in the User name field must undo TEXT, not the
        // drawing).
        if self.options_open {
            self.keytips.disarm();
            return;
        }
        // #32 W2.8: the Data Selector's surfaces are modals of that
        // same tier — a wizard page, a sub-dialog over it, Quick
        // Import's processing dialog. While one is up, the
        // application and document shortcuts (Ctrl+Z/N/S/O, Delete,
        // the tool keys…) never fire behind it, and keytips stand
        // down. The handler does ONE thing here: the selector's own
        // Escape, frontmost surface first — taken through the
        // dispatcher's selector entry, which yields it to a document
        // confirmation and consumes the closing press for everything
        // behind the modal (About, the text editor, the tool reset).
        if self.data_selector_is_open() {
            self.keytips.disarm();
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.close_front_data_selector() {
                ctx.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
                });
            }
            return;
        }
        // #184 keytips own the keyboard FIRST: while Alt-armed (or on
        // an Alt+letter combo) the letter never reaches a widget.
        self.keytip_input(ctx);
        let mut open = false;
        let mut save = false;
        let mut save_as = false;
        let mut new_doc = false;
        let kb_owned = ctx.egui_wants_keyboard_input();
        // Hoisted ABOVE the `ctx.input` closure (its write lock is
        // held while the closure runs — a nested ctx.memory read
        // deadlocks): whether a canvas scrollbar holds focus, for the
        // Ctrl/Cmd+Home/End paper jumps below.
        let bar_focus = crate::canvas::scrollbar_has_focus(ctx);
        // An Esc that CLOSES something (dialog / presentation chrome)
        // is consumed after this closure (see `esc_dialog`) so the one
        // keypress cannot also reach the shape-text editor, whose own
        // Esc abandons the edit.
        let mut esc_dialog = false;
        ctx.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.command;
            if ctrl && i.key_pressed(egui::Key::N) {
                new_doc = true;
            }
            if ctrl && i.key_pressed(egui::Key::O) {
                open = true;
            }
            if ctrl && i.key_pressed(egui::Key::S) {
                if i.modifiers.shift {
                    save_as = true;
                } else {
                    save = true;
                }
            }
            // #454: the More Colors picker's hex entry owns the
            // keyboard while focused — a Ctrl+Z there must not undo
            // the drawing behind it. The picker is MODELESS: with
            // focus back on the canvas, undo works again (CodeRabbit
            // on PR #724, round 4).
            let picker_owns = self.more_colors.is_some() && kb_owned;
            if ctrl && i.key_pressed(egui::Key::Z) && !picker_owns {
                if i.modifiers.shift {
                    self.do_redo();
                } else {
                    self.do_undo();
                }
            }
            if ctrl && i.key_pressed(egui::Key::Y) && !picker_owns {
                self.do_redo();
            }
            // #237: zoom to selection (Visio's Zoom ▸ Selected
            // affordance). Plain Shift+Z — Ctrl+Shift+Z is redo.
            if !kb_owned && i.modifiers.shift && !ctrl && i.key_pressed(egui::Key::Z) {
                self.zoom_selection_pending = true;
            }
            if i.key_pressed(egui::Key::Delete) && !kb_owned {
                // #108: the connection-point selection only owns
                // Delete while its tool is active — a stale selection
                // must never shadow shape deletion (CodeRabbit).
                if self.tool == Tool::ConnectionPoint && self.connpt_sel.is_some() {
                    self.delete_selected_conn_point();
                } else if self.sel.is_some() {
                    self.delete_selection();
                }
            }
            // #209 step 7: Presentation Mode owns Esc outright — the
            // chrome is hidden, so restoring it is the only Esc action
            // (nothing else is reachable anyway). #130: restoring the
            // chrome restores the windowed shell — the fullscreen
            // command leaves with it.
            if self.chrome_hidden && i.key_pressed(egui::Key::Escape) {
                self.chrome_hidden = false;
                self.fullscreen_pending = Some(false);
                esc_dialog = true;
            } else
            // Esc closes the frontmost open dialog first (#110
            // tab-order audit: Visio dismisses a dialog on Esc);
            // only with none open do the tool/painter shortcuts run.
            // An open popup menu owns Esc (#272): it closes itself —
            // egui's flyouts on the raw press, the page's context
            // menu in `page_context_menu` — and nothing behind it.
            // Every popup counts, not just the page's: the Data
            // tab's Refresh All flyout (#32 W2.8, the ribbon's
            // first) took the same press as a tool reset, and a
            // combo's popup is the same shape. egui's pass state
            // only knows popups once drawn, so the guard reads the
            // last frame's mirror (`popup_open_last_frame`, set at
            // `draw`'s tail).
            if i.key_pressed(egui::Key::Escape)
                && !kb_owned
                && self.page_menu.is_none()
                && !self.popup_open_last_frame
                // #456/#418: a PENDING Select menu (dispatched this
                // frame — Tell Me's route) owns Esc before its first
                // draw too: the mirror only knows popups once drawn,
                // and without this the same press both closed the
                // menu and reset the Lasso tool (PR #630's CodeRabbit
                // round 4).
                && self.select_menu.is_none()
            {
                let consumed = self.close_front_dialog();
                if consumed {
                    esc_dialog = true;
                }
                if !consumed {
                    if matches!(
                        self.tool,
                        Tool::Connector
                            | Tool::Lasso
                            | Tool::ConnectionPoint
                            | Tool::Freeform
                            | Tool::Pan
                    ) {
                        self.tool = Tool::Pointer;
                    }
                    self.connpt_sel = None;
                    if self.painter_armed.is_some() {
                        self.painter_armed = None;
                        self.painter_sticky = false;
                        self.status = crate::i18n::strs().msg_format_painter_cancelled();
                    }
                }
            }
            // #283 keyboard view navigation (Visio's Ctrl+Home/End →
            // the page's top / bottom edge). Deliberately tier-2 small:
            // PageUp/PageDown stay page switches, untouched. The jumps
            // survive a FOCUSED canvas scrollbar (PR #562 CodeRabbit):
            // the bars own only the plain EVENT (see canvas's
            // `plain_key`), so these still deliver instead of leaving
            // the press swallowed by the bar's keyboard ownership.
            // The modifier check is EVENT-LEVEL ONLY (PR #562
            // CodeRabbit): the frame state can disagree with the
            // event in BOTH directions — Ctrl released after the
            // press leaves the frame plain while the event carries
            // Ctrl (the jump must still fire), and Ctrl pressed after
            // a plain Home in the same pass leaves the frame modified
            // while the event is plain (the bar owns that press; an
            // OR with the frame state made ONE press move both axes).
            let ctrl_home = key_event_ctrl(i, egui::Key::Home);
            let ctrl_end = key_event_ctrl(i, egui::Key::End);
            if ctrl_home && (!kb_owned || bar_focus) && i.key_pressed(egui::Key::Home) {
                self.jump_view_vertical(true);
            }
            if ctrl_end && (!kb_owned || bar_focus) && i.key_pressed(egui::Key::End) {
                self.jump_view_vertical(false);
            }
            // Ctrl+A selects the page (#110, URS-1160).
            if ctrl && i.key_pressed(egui::Key::A) && !kb_owned {
                self.select_all();
            }
            // Arrow-key nudging (#110, URS-1217 keyboard slice):
            // arrows move the selection, Shift widens the step.
            // #180: with glued connectors selected, the documented
            // Visio operation takes the press instead — any arrow key
            // unglues all ends of every selected connector in one
            // undo step (MS Learn, Glue or unglue connectors; its
            // Ctrl is multi-SELECT, not a modifier on the key).
            // An open flyout owns the arrows (the Esc rule): egui's
            // menus navigate with them, and a split dropdown opened
            // through its arrow keytip must not nudge the selection
            // under the open menu (CodeRabbit round on this branch).
            if !kb_owned && !self.popup_open_last_frame && self.sel.is_some() {
                let arrow = [
                    egui::Key::ArrowLeft,
                    egui::Key::ArrowRight,
                    egui::Key::ArrowUp,
                    egui::Key::ArrowDown,
                ]
                .into_iter()
                .any(|k| i.key_pressed(k));
                if !(arrow && self.unglue_selection_connectors()) {
                    let step = if i.modifiers.shift { 1.0 } else { 0.25 };
                    let nudge = [
                        (egui::Key::ArrowLeft, (-step, 0.0)),
                        (egui::Key::ArrowRight, (step, 0.0)),
                        (egui::Key::ArrowUp, (0.0, step)),
                        (egui::Key::ArrowDown, (0.0, -step)),
                    ];
                    for (key, (dx, dy)) in nudge {
                        if i.key_pressed(key) {
                            self.nudge_selection(dx, dy);
                        }
                    }
                }
            }
            // F7: Check Spelling (Visio's key) — a page-wide pass,
            // selection optional. A live text edit commits first
            // (start_spellcheck's #22 journey): the CANVAS editor
            // owning the keyboard must still let F7 through — other
            // owners (dialog text fields) keep it consumed
            // (PR #299 review: egui_wants_keyboard_input is true for
            // the editor's own TextEdit, so the bare !kb_owned guard
            // dead-ended the advertised flow).
            if i.key_pressed(egui::Key::F7) && (!kb_owned || self.text_edit.is_some()) {
                self.dispatch(Action::SpellCheck);
            }
            // #130: F5 starts the Slide Show from the first page,
            // Shift+F5 from the current one (PowerPoint muscle
            // memory) — only with a document open. The in-canvas text
            // editor still lets it through (the F7 rule); dialog
            // fields keep their focus.
            if i.key_pressed(egui::Key::F5)
                && self.ed.is_some()
                && (!kb_owned || self.text_edit.is_some())
            {
                let from = if i.modifiers.shift {
                    ShowFrom::Current
                } else {
                    ShowFrom::First
                };
                self.dispatch(Action::Slideshow(from));
            }
            // Shape clipboard / duplicate / text edit (Visio keys). Not
            // while a text field owns the keyboard.
            if !kb_owned && self.sel.is_some() {
                if ctrl && i.key_pressed(egui::Key::X) {
                    self.copy_selection();
                    let (p, s) = self.sel.unwrap();
                    // #475 S5: a refused cell delete (the note in
                    // `delete_one`) keeps the selection.
                    if self.delete_one(p, s) {
                        self.set_selection(None);
                    }
                }
                if ctrl && i.key_pressed(egui::Key::C) {
                    self.copy_selection();
                }
                if ctrl && i.key_pressed(egui::Key::V) {
                    if let Some((p, _)) = self.sel {
                        self.paste_clipboard(p);
                    }
                }
                if ctrl && i.key_pressed(egui::Key::D) {
                    if let Some((p, s)) = self.sel {
                        self.apply(DuplicateShape::new(p, s, (0.25, -0.25)));
                    }
                }
                if i.key_pressed(egui::Key::F2) {
                    if let Some((_, s)) = self.sel {
                        let draft = self.selected_text(s).unwrap_or_default();
                        // #648: a refused live-session commit declines
                        // the switch — keep its refusal note.
                        if self.begin_text_edit(s, draft) {
                            self.status = format!("editing text of shape {s}");
                        }
                    }
                }
            }
        });
        // The closing Esc consumes the event (egui's InputState::consume_key
        // removes it from this frame's events) so the in-place shape-text
        // editor — which reads Esc later in the frame and abandons the
        // edit — never sees the same press. The no-dialog path stays
        // unconsumed: Esc with nothing to close still reaches the editor
        // and abandons the edit as before.
        if esc_dialog {
            ctx.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            });
        }
        if new_doc {
            self.do_new();
        }
        if open {
            self.do_open();
        }
        if save {
            self.do_save(false);
        }
        if save_as {
            self.do_save(true);
        }
    }

    /// #184: the keytip input step — one pass over the raw events
    /// before any widget sees them. A bare Alt arms the strip level
    /// (Office gates this to no dialog being open); while armed — or
    /// on a direct Alt+letter combo — the letter resolves against the
    /// last-painted badge set, Esc backs out one level, and a pointer
    /// click disarms. Consumed key events are removed from the input
    /// so no text field ever types them.
    pub(super) fn keytip_input(&mut self, ctx: &Context) {
        // Office shows no ribbon keytips on the File screen.
        if self.backstage {
            self.keytips.disarm();
            return;
        }
        let armed = self.keytips.armed();
        // Scan (read-only) first; act after the borrow ends. The tap
        // simulation walks the events in order: a clean Alt press
        // opens the window, any other press closes it, and the
        // release only arms when it stayed open (Office's Alt TAP —
        // Alt+Tab and other Alt combos never arm, #218 review round).
        let mut alt_tap = false;
        let mut back = false;
        let mut letter: Option<char> = None;
        let mut click = false;
        let mut clean = self.keytips.alt_down_clean;
        // The combo path (Alt held) must not steal from a text field:
        // on macOS egui reports Option as Alt, and Option+letter is
        // how accents/layout characters are typed (#218 review round).
        let kb_owned = ctx.egui_wants_keyboard_input();
        ctx.input(|i| {
            click = i.pointer.any_click();
            for e in &i.events {
                match e {
                    egui::Event::Key {
                        key: egui::Key::AltLeft | egui::Key::AltRight,
                        pressed: true,
                        modifiers: m,
                        ..
                    } if !m.ctrl && !m.shift && !m.command => {
                        clean = true;
                    }
                    egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        ..
                    } => {
                        clean = false;
                        back = true;
                    }
                    egui::Event::Key {
                        key: k,
                        pressed: true,
                        modifiers: m,
                        ..
                    } => {
                        clean = false;
                        // One ASCII alphanumeric at a time — keytips
                        // are single characters by construction
                        // (`Key::name` is "A".."Z" / "0".."9"). First
                        // letter wins; the scan keeps walking so the
                        // tap state stays truthful.
                        if !m.ctrl
                            && !m.command
                            && (armed || (m.alt && !kb_owned))
                            && is_keytip_key(*k)
                            && letter.is_none()
                        {
                            letter = k.name().chars().next();
                        }
                    }
                    egui::Event::Key {
                        key: egui::Key::AltLeft | egui::Key::AltRight,
                        pressed: false,
                        ..
                    } => {
                        if clean {
                            alt_tap = true;
                        }
                        clean = false;
                    }
                    _ => {}
                }
            }
        });
        self.keytips.alt_down_clean = clean;
        if armed && click {
            self.keytips.disarm();
        }
        // The tap gate also refuses to arm while a text field owns
        // the keyboard (consistent with the app's other shortcuts).
        if alt_tap && !self.shell_surface_open() && !ctx.egui_wants_keyboard_input() {
            // A bare Alt (re)starts at the strip level, Office-style.
            self.keytips.mode = Some(crate::keytips::Mode::Strip);
        } else if back && armed {
            // Esc backs out one level; the key never reaches the
            // dialog closer below while keytips own it.
            self.keytips.mode = match self.keytips.mode {
                Some(crate::keytips::Mode::Controls) => Some(crate::keytips::Mode::Strip),
                _ => None,
            };
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Key {
                            key: egui::Key::Escape,
                            pressed: true,
                            ..
                        }
                    )
                });
            });
        } else if let Some(c) = letter {
            // An Alt+letter combo arms at the strip level on the fly
            // (Office's accelerator form); armed mode resolves at the
            // current level. Resolution itself waits for paint time,
            // when this frame's badges are collected and assigned.
            if !armed {
                self.keytips.mode = Some(crate::keytips::Mode::Strip);
            }
            let c = c.to_ascii_uppercase();
            self.keytips.pending = Some(c);
            // Swallow the key AND its text twin so nothing types it
            // (only letter/digit keys match — never Escape & co.,
            // whose names also start with a letter).
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    let eats = match e {
                        egui::Event::Key {
                            key: k,
                            pressed: true,
                            ..
                        } if is_keytip_key(*k) => k.name().starts_with(c),
                        egui::Event::Text(t) => t
                            .chars()
                            .next()
                            .is_some_and(|t| t.to_ascii_uppercase() == c),
                        _ => false,
                    };
                    !eats
                });
            });
        }
    }

    /// Resolve one armed letter against the current badge set (the
    /// last-painted frame's assignments — the shell is layout-stable,
    /// so the rects and letters are fresh).
    pub(super) fn keytip_resolve(&mut self, ctx: &Context, c: char) {
        let key = c.to_string();
        // Letters are LEVEL-SCOPED (Office: the tab letters vanish at
        // control level): controls match first there, with the QAT
        // digits kept live at every level; the strip level matches
        // only its own badges. (Control letters may repeat a strip
        // letter — "Rulers" R vs the Review tab R — resolved by
        // scope, never by vec order.)
        let is_control = |b: &crate::keytips::Badge| {
            matches!(&b.hit, crate::keytips::Hit::Action { label, .. } if !label.is_empty())
                || matches!(&b.hit, crate::keytips::Hit::Menu { .. })
        };
        let is_qat = |b: &crate::keytips::Badge| matches!(&b.hit, crate::keytips::Hit::Action { label, .. } if label.is_empty());
        let find = |pred: &dyn Fn(&crate::keytips::Badge) -> bool| {
            self.keytips
                .badges
                .iter()
                .find(|b| b.key == key && pred(b))
                .map(|b| b.hit.clone())
        };
        let hit = match self.keytips.mode {
            Some(crate::keytips::Mode::Controls) => find(&is_control).or_else(|| find(&is_qat)),
            _ => find(&|b| !is_control(b)),
        };
        match hit {
            Some(crate::keytips::Hit::Tab(t)) => {
                self.tab = t;
                self.keytips.mode = Some(crate::keytips::Mode::Controls);
            }
            Some(crate::keytips::Hit::File) => {
                self.open_file_backstage();
                self.keytips.disarm();
            }
            Some(crate::keytips::Hit::TellMe) => {
                // #204 step 4: Alt+Q / the Q keytip focus the query
                // field — the panel opens with it. (The status-note
                // placeholder is gone with the real field; so are its
                // catalog messages.)
                self.tellme_open = true;
                self.tellme_sel = 0;
                ctx.memory_mut(|m| m.request_focus(crate::tellme::field_id()));
                self.keytips.disarm();
            }
            Some(crate::keytips::Hit::Menu { id, enabled, .. }) => {
                if enabled {
                    // #452 A5: the arrow zone's letter opens the
                    // split's dropdown through the stable popup id
                    // captured at paint time (below-left anchored,
                    // DS-018).
                    egui::Popup::open_id(ctx, id);
                    self.keytips.disarm();
                } else {
                    // The face badge's rule: a disabled control's
                    // letter says so and the mode stays armed.
                    self.status = crate::i18n::strs().msg_keytip_unavailable(key.clone());
                }
            }
            Some(crate::keytips::Hit::Action {
                action,
                enabled,
                label: _,
            }) => {
                if enabled {
                    self.dispatch(action);
                    self.keytips.disarm();
                } else {
                    self.status = crate::i18n::strs().msg_keytip_unavailable(key.clone());
                }
            }
            None => {
                // Office keeps the mode on an unknown letter (it
                // beeps); our equivalent is a status note.
                self.status = crate::i18n::strs().msg_no_keytip_key(key);
            }
        }
    }

    /// Whether any shell dialog/window surface is open — keytips do
    /// not arm over a dialog (Office's modal behavior). The read-only
    /// mirror of `close_front_dialog`'s list plus the surfaces that
    /// manage their own Esc (Hyperlinks, Shape Data, Comments, About).
    pub(super) fn shell_surface_open(&self) -> bool {
        self.selby_open
            || self.find.open
            || self.repl.open
            || self.find_menu.is_some()
            || self.select_menu.is_some()
            || self.snap_dlg_open
            || self.zoom_dlg_open
            || self.pagesetup_open
            || self.options_open
            || self.copypic_open
            || self.contgal_open
            || self.backgrounds_open
            || self.reorder_open
            || self.palette_open.is_some()
            || self.more_colors.is_some()
            || !self.shapesheets.is_empty()
            || self.hyperlink_open.is_some()
            || self.shape_data_open.is_some()
            || self.external_data_open
            || self.data_selector.is_some()
            || self.quick_import_progress.is_some()
            || self.comment_target.is_some()
            || self.about_open
            || self.winmenu_open
            || self.tab_menu.is_some()
            || self.tab_rename.is_some()
            || self.confirm_new
            || self.confirm_close.is_some()
            || self.repair_report.is_some()
            || self.text_edit.is_some()
    }

    /// The File tab's open action (#184: factored from the strip's
    /// File click so the keytip path shares it exactly).
    pub(super) fn open_file_backstage(&mut self) {
        self.backstage = true;
        // #55 landing rule (2010): Info with a document open, Recent
        // (welcome state) without one.
        self.backstage_page = if self.ed.is_some() {
            BackPage::Info
        } else {
            BackPage::Recent
        };
        // The Export pane's suggested path follows the document (#35).
        self.export_pane.reset_for(&self.path);
    }

    /// Paint the armed veil + badges after the ribbon panels close
    /// (#184). Letters are (re)assigned every frame so an Alt+letter
    /// combo always resolves against fresh assignments; the veil and
    /// chips paint only while armed.
    pub(super) fn paint_keytips(&mut self, ctx: &Context) {
        crate::keytips::assign_badge_letters(&mut self.keytips.badges);
        if let Some(c) = self.keytips.pending.take() {
            self.keytip_resolve(ctx, c);
        }
        crate::keytips::paint(ctx, &self.keytips);
    }
}

/// Whether `key` was pressed this pass with Ctrl/Cmd ON THE EVENT
/// (PR #562 CodeRabbit): the frame-level `i.modifiers` state can lag
/// a press whose Ctrl released the same frame — only the event's own
/// modifiers catch that race (canvas's scrollbars read plain events
/// only, so the two sides agree on who owns the press).
fn key_event_ctrl(i: &egui::InputState, key: egui::Key) -> bool {
    i.events.iter().any(|e| {
        matches!(
            e,
            egui::Event::Key {
                key: k,
                pressed: true,
                modifiers: m,
                ..
            } if *k == key && (m.ctrl || m.command)
        )
    })
}
