//! File operations: open/save/new, the native file dialogs, and
//! stencil set management (open, toggle, defaults, extraction).

use super::*;

/// The browser picker's filter group per dialog kind (#511) — the
/// same labels and extensions the native dialogs carry; `None`
/// offers any file (the Hyperlinks address browse).
#[cfg(target_arch = "wasm32")]
fn web_pick_filters(kind: PendingKind) -> (Option<String>, Vec<String>) {
    let s = crate::i18n::strs();
    let (label, exts): (Option<String>, &[&str]) = match kind {
        PendingKind::Open => (Some(s.msg_visio_vsdx_family()), &["vsdx", "vstx", "vssx"]),
        // #361: drawings only, the native repair picker's rule.
        PendingKind::OpenRepair => (Some(s.msg_visio_vsdx_family()), &["vsdx", "vstx"]),
        PendingKind::OpenStencil => (Some(s.msg_visio_stencil()), &["vssx"]),
        PendingKind::OpenPicture => (Some(s.msg_pictures()), &["png", "jpg", "jpeg"]),
        // Any file can be a hyperlink target (#71).
        PendingKind::HyperlinkAddress => (None, &[]),
        // Not offered on the web — the External Data window's Refresh
        // row is native (#32 W2.8); the filter mirrors the native
        // dialog's.
        PendingKind::DataSource(_) => (
            Some(s.msg_data_source_files()),
            &["csv", "json", "xlsx", "db", "sqlite", "sqlite3"],
        ),
        // Not offered on the web either — Quick Import's reader is
        // native-only (#604 W2.9a, #511).
        PendingKind::QuickImportSource => (
            Some(s.msg_data_source_files()),
            &["csv", "json", "xlsx", "db", "sqlite", "sqlite3"],
        ),
        // Not offered on the web (the pane's Export button downloads
        // directly); kept for symmetry with the native dialog.
        PendingKind::ExportSave(format) => {
            let label = match format {
                dc::export::Format::Svg => s.msg_filter_svg(),
                dc::export::Format::Png => s.msg_filter_png(),
                dc::export::Format::Pdf => s.msg_filter_pdf(),
            };
            (Some(label), format.extensions())
        }
        // Resolved before any picker on the web (the virtual pick).
        PendingKind::SaveAs => (None, &[]),
    };
    (
        label,
        exts.iter().map(|e| (*e).to_string()).collect::<Vec<_>>(),
    )
}

impl App {
    pub(super) fn do_save(&mut self, save_as: bool) {
        // Web (#511): there is no Save As dialog — the browser's
        // download bar IS the save dialog, so both entries ride the
        // same virtual flight (begin_dialog resolves SaveAs
        // immediately under the default name, keeping the poll-side
        // chains — Save & New, save-then-close — intact).
        #[cfg(target_arch = "wasm32")]
        {
            let _ = save_as;
            self.begin_dialog(PendingKind::SaveAs);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if save_as || self.path.as_os_str().is_empty() {
            self.begin_dialog(PendingKind::SaveAs);
        } else {
            let path = self.path.clone();
            self.save_to(&path);
        }
    }

    pub(super) fn do_open(&mut self) {
        self.begin_dialog(PendingKind::Open);
    }

    /// #361: Visio's Open-and-Repair entry — the same picker, but the
    /// picked file rides the repair flight (plain parse first; on
    /// failure the validator diagnoses, the safe repairs apply, and
    /// the repaired package reopens with a report).
    pub(super) fn do_open_and_repair(&mut self) {
        self.begin_dialog(PendingKind::OpenRepair);
    }

    /// Open a `.vssx` into the Shapes pane (#83): dedupes by source
    /// path (re-opening expands and focuses the existing entry),
    /// reveals the entry, and notes the status. Parse failures surface
    /// as a status note, like other load failures.
    /// The user's My Shapes folder (Visio convention, owner direction
    /// 2026-10-27): `<home>/Documents/My Shapes`. PURE — no directory
    /// is created here (kittest reaches this through the built-in
    /// menu, #104); the extraction pass and the Open Existing Stencil
    /// dialog create it on demand. None when no home directory is
    /// known (neither HOME nor USERPROFILE).
    pub(super) fn my_shapes_dir() -> Option<std::path::PathBuf> {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)?;
        Some(my_shapes_path(Some(home)))
    }

    pub(super) fn open_stencil(&mut self, path: PathBuf) {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| crate::i18n::strs().msg_stencil_fallback());
        match self.stencils.open_file(&path) {
            Ok((ix, existing)) => {
                self.stencil.reveal = Some(StencilId::Open(ix));
                self.status = if existing {
                    crate::i18n::strs().msg_stencil_stem_is_already_open_exp(stem)
                } else {
                    crate::i18n::strs().msg_opened_stencil_stem(stem)
                };
            }
            Err(e) => self.status = crate::i18n::strs().msg_open_stencil_failed_e(format!("{e:#}")),
        }
    }

    /// The browser stencil open (#511): the picked file's bytes parse
    /// in place — no disk path exists, so the entry's pane identity
    /// is the picked NAME and the dedupe/reveal/status semantics are
    /// `open_stencil`'s.
    pub(super) fn open_stencil_bytes(&mut self, name: String, bytes: Vec<u8>) {
        let path = PathBuf::from(&name);
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| crate::i18n::strs().msg_stencil_fallback());
        match vsdx::parse::parse_bytes(&bytes) {
            Ok(doc) => {
                let (ix, existing) = self.stencils.open_parsed(
                    doc,
                    path,
                    stem.clone(),
                    crate::stencil::Origin::File,
                );
                self.stencil.reveal = Some(StencilId::Open(ix));
                self.status = if existing {
                    crate::i18n::strs().msg_stencil_stem_is_already_open_exp(stem)
                } else {
                    crate::i18n::strs().msg_opened_stencil_stem(stem)
                };
            }
            Err(e) => self.status = crate::i18n::strs().msg_open_stencil_failed_e(format!("{e:#}")),
        }
    }

    /// More Shapes ▸ category ▸ stencil: open a built-in catalog
    /// stencil, or close its entry when it is already open (the menu
    /// checkbox state, #87). Built-ins land in the pane exactly like
    /// file stencils (#83) — placement, thumbnails, search, and close
    /// all key off the open-stencil set.
    pub(super) fn toggle_builtin(&mut self, slug: &'static str) {
        let Some(b) = crate::stencil::builtin::by_slug(slug) else {
            return;
        };
        // The dedupe key matches however the entry was opened: the
        // extracted file (#104) or the `builtin/<slug>` fallback.
        let my_shapes = self.stencil_disk.then(Self::my_shapes_dir).flatten();
        let source = crate::stencil::disk::extracted_path(
            my_shapes
                .as_deref()
                .unwrap_or_else(|| std::path::Path::new("")),
            b.slug,
        );
        let fallback = crate::stencil::builtin::source_path(b.slug);
        if let Some(ix) = self
            .stencils
            .position_for(&source)
            .or_else(|| self.stencils.position_for(&fallback))
        {
            let title = self
                .stencils
                .get(ix)
                .map(|st| st.title.clone())
                .unwrap_or_else(|| b.title.to_string());
            self.stencil.close_entry(&mut self.stencils, ix);
            self.status = crate::i18n::strs().msg_closed_title(title);
            return;
        }
        self.open_builtin_stencil(b);
    }

    /// "More Shapes ▸ My Shapes ▸ <stencil>" (#266): open (or focus)
    /// the file through the user-stencil path — exactly a picker
    /// result: title = file stem, pane identity = the file path — or
    /// close its entry when it is already open (the menu checkbox
    /// state, the built-in categories' semantics). An unreadable
    /// stencil surfaces as a status note, like other load failures.
    pub(super) fn toggle_my_shapes_stencil(&mut self, path: PathBuf) {
        if let Some(ix) = self.stencils.position_for(&path) {
            let title = self
                .stencils
                .get(ix)
                .map(|st| st.title.clone())
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
            self.stencil.close_entry(&mut self.stencils, ix);
            self.status = crate::i18n::strs().msg_closed_title(title);
            return;
        }
        self.open_stencil(path);
    }

    /// Open one built-in catalog stencil (#87), DISK-FIRST (#104):
    /// the extracted `.vssx` under My Shapes when it is there (the
    /// file identity — the same entry the user gets opening that
    /// file), else the embedded bytes with the `builtin/<slug>`
    /// pseudo-path. Title and origin stay the catalog's, so menu
    /// provenance is kept either way.
    pub(super) fn open_builtin_stencil(
        &mut self,
        b: &'static crate::stencil::builtin::BuiltinStencil,
    ) {
        // Which variant opens is the pane's session preference (#85
        // follow-up): US by default, the metric twin with "Metric
        // Stencils" ticked.
        let metric = self.stencil.metric_units;
        let my_shapes = self.stencil_disk.then(Self::my_shapes_dir).flatten();
        let opened = crate::stencil::disk::open_from_disk(my_shapes.as_deref(), b, metric)
            .map(|(doc, source)| (doc, source, true))
            .or_else(|| {
                vsdx::parse::parse_bytes(b.bytes_for(metric))
                    .ok()
                    .map(|doc| (doc, crate::stencil::builtin::source_path(b.slug), false))
            });
        match opened {
            Some((doc, source, from_disk)) => {
                let (ix, _) = self.stencils.open_parsed(
                    doc,
                    source,
                    b.title.to_string(),
                    crate::stencil::Origin::Builtin,
                );
                self.stencil.reveal = Some(StencilId::Open(ix));
                self.status = if from_disk {
                    crate::i18n::strs().msg_opened_builtin_myshapes(b.title)
                } else if metric {
                    crate::i18n::strs().msg_opened_builtin_metric(b.title)
                } else {
                    format!("opened {title}", title = b.title)
                };
            }
            None => {
                self.status = crate::i18n::strs().msg_builtin_stencil_failed(b.title);
            }
        }
    }

    /// Apply the configured category list/order to the pane (#105):
    /// the configured subset, or the catalog's manifest order when
    /// unset.
    pub(super) fn apply_stencil_preferences(&mut self) {
        self.stencil.builtin_categories = match self.stencil_prefs.categories.clone() {
            Some(cats) => cats,
            None => crate::stencil::builtin::categories()
                .into_iter()
                .map(String::from)
                .collect(),
        };
    }

    /// Open the default stencil set (#105): built-in slugs through
    /// the disk-first path (#104), plus files named under My Shapes
    /// opened like user stencils. Dedupe keeps a re-run cheap (and
    /// the startup path never toggles anything closed).
    pub(super) fn open_default_stencils(&mut self) {
        let my_shapes = self.stencil_disk.then(Self::my_shapes_dir).flatten();
        for entry in self.stencil_prefs.default_open.clone() {
            if let Some(b) = crate::stencil::builtin::by_slug(&entry) {
                self.open_builtin_stencil(b);
                continue;
            }
            let Some(dir) = &my_shapes else {
                continue;
            };
            // A My Shapes file name (config entries are trusted —
            // the user's own config file).
            let p = dir.join(entry.trim_start_matches(['/', '\\']));
            if p.is_file() {
                if let Err(e) = self.stencils.open_file(&p) {
                    self.status = crate::i18n::strs()
                        .msg_default_stencil_failed(format!("{entry:?}"), format!("{e:#}"));
                }
            }
        }
        // Startup opens land at the pane top; no reveal-scroll.
        self.stencil.reveal = None;
    }

    /// kittest (#105): run the startup preference application against
    /// the current (ephemeral-by-default) prefs.
    #[doc(hidden)]
    pub fn apply_stencil_defaults_for_test(&mut self) {
        self.apply_stencil_preferences();
        self.open_default_stencils();
    }

    /// kittest (#105): swap the prefs (e.g. a custom default set /
    /// category order) before applying.
    #[doc(hidden)]
    pub fn set_stencil_prefs_for_test(&mut self, prefs: crate::stencil::prefs::StencilPrefs) {
        self.stencil_prefs = prefs;
    }

    /// kittest (#105/#104): the open stencils' titles, in pane order.
    #[doc(hidden)]
    pub fn debug_open_stencil_titles(&self) -> Vec<String> {
        self.stencils
            .iter()
            .map(|(_, st)| st.title.clone())
            .collect()
    }

    /// kittest (#105): the category list More Shapes shows, in order.
    #[doc(hidden)]
    pub fn debug_builtin_categories(&self) -> Vec<String> {
        self.stencil.builtin_categories.clone()
    }

    /// File → New: replace the current document with a blank drawing,
    /// prompting first if it has unsaved changes.
    pub(super) fn do_new(&mut self) {
        // Do not swap the active document while a document-bound
        // picker is pending for it (PR #558 review).
        if self.doc_bound_picker_pending() {
            return;
        }
        self.new_target = None; // a fresh blank-New supersedes any pending template target
                                // A live draft commits BEFORE the gate — same rule as the
                                // template click and the flight landing: in-progress typing
                                // must reach the dirty check, or the blank start would drop
                                // it with the outgoing editor (greptile round). A REFUSED
                                // commit stops the New (#656): the draft stays live with
                                // its document — fix it (or abandon the edit) and retry.
        if self.text_edit.is_some() && !self.end_text_edit(true) {
            return;
        }
        if self.dirty && self.ed.is_some() {
            self.confirm_new = true;
        } else {
            self.start_new();
        }
    }

    pub(super) fn start_new(&mut self) {
        // The blank start outranks any download still in flight (its
        // landing defers instead of replacing the blank).
        self.supersede_pending_tpl_download();
        self.land_new_document(
            Editor::new_blank(),
            crate::i18n::strs().msg_new_blank_drawing_unsaved(),
        );
    }

    /// Drop every document-scoped session state before an editor
    /// swap: page and shape IDs collide across documents
    /// (#267/#121/#115/#485), so a session that outlives its document
    /// would act on the incoming one's shapes.
    pub(super) fn clear_document_scoped_sessions(&mut self) {
        self.fields_open = None;
        self.fields_caret = None;
        self.fields_draft = None;
        self.last_edit_caret = None;
        // The Hyperlinks window and its open draft are shape-ID-scoped
        // the same way (#485): the window goes with its document, so
        // the draft never commits onto the incoming one's
        // same-numbered shape.
        self.hyperlink_open = None;
        self.hyperlink_draft = None;
        // The External Data window survives its document (#32 W2.8:
        // Visio's window is app chrome), but its sources, row and
        // note are the document's — a path named for one recordset
        // must never read as another's origin, and a stale report
        // line must not outlive the data it described.
        self.reset_external_data_view();
        self.external_data_sources.clear();
        self.spell.session = None;
        self.find.session.matches.clear();
        self.find.session.key = None;
        self.find.session.nav_sel = None;
        self.find.session.cursor = 0;
        self.find.session.current = None;
        self.repl.session.matches.clear();
        self.repl.session.key = None;
        self.repl.session.nav_sel = None;
        self.repl.session.cursor = 0;
        self.repl.session.current = None;
        self.find.status = crate::find_dlg::FindStatus::Idle;
    }

    /// The New-document landing (#111, split out of `start_new` so the
    /// New-from-template flight shares it exactly): the outgoing
    /// document is abandoned (clean, or explicitly discarded by the
    /// prompt), and `ed` becomes the new document — blank, or a
    /// template's parsed content — as an UNTITLED drawing.
    pub(super) fn land_new_document(&mut self, mut ed: Editor, status: String) {
        // New-from-template starts an untitled DRAWING, not an edit of
        // the template package: clear any parsed template kind so a
        // subsequent Save as `.vsdx` declares `drawing.main+xml`
        // (#111 review).
        ed.doc.main_content_type = Some(vsdx::opc::CT_DRAWING_MAIN.into());
        // The live text edit commits against the OUTGOING document
        // while it is still active — a surviving session would resolve
        // its page/shape IDs against the new one and write the old
        // draft's text there (IDs collide across documents; the same
        // ownership rule as activate_doc, close_doc, and the open
        // path — CodeRabbit round: the commit used to ride only the
        // dirty branch, but a draft over a CLEAN document leaves
        // `dirty` false until commit, so a starter/blank/template
        // start let the draft cross the swap). A REFUSED commit
        // stops the landing (#656): the draft stays with the outgoing
        // document, and the New retries once the user fixes it.
        if self.text_edit.is_some() && !self.end_text_edit(true) {
            return;
        }
        self.clear_document_scoped_sessions();
        // A newer New-decision just landed (this blank, template, or
        // starter): an older New-flight still in the air must not
        // replace it when its worker arrives — Ctrl+N during a
        // starter's load window lands the blank here while the
        // flight waits out its scrim (the shortcuts run before the
        // loading poll). Dropping the InflightLoad ignores the
        // worker's send; the flight's OWN landing never sees this
        // (its poll takes the slot before dispatching). Plain OPEN
        // flights are not New decisions and stay (greptile P1).
        if self.loading.as_ref().is_some_and(|l| l.new_name.is_some()) {
            self.loading = None;
        }
        // Open ShapeSheet windows are shape-ID-scoped like every other
        // session: the dirty path's stash already took them into the
        // outgoing session, and the clean path must not leave them
        // resolving against the new document's shapes (CodeRabbit).
        self.shapesheets.clear();
        self.confirm_new = false;
        self.new_after_save = false;
        self.close_after_save = None;
        // #213: the outgoing document is abandoned here (or was clean)
        // — its recovery copy goes with it.
        let old = self.path.clone();
        if !old.as_os_str().is_empty() {
            self.clear_recovery_copy_for(&old);
        }
        self.ed = Some(ed);
        self.reload_snap_settings();
        self.path = PathBuf::new();
        self.dirty = false;
        self.version += 1;
        self.view = View::default();
        self.page_idx = 0;
        self.set_selection(None);
        self.group_edit.clear();
        self.stencil = Stencil::default();
        // The reset pane drops the configured category order (#105,
        // CodeRabbit): re-apply the stencil preferences right after.
        self.apply_stencil_preferences();
        self.tex.clear();
        self.layers.clear();
        self.page_states.clear();
        // The jump overlay belongs to the outgoing document: a switch
        // keeps `version`, so the key alone would serve its hops (#389).
        self.jump_fx_cache = None;
        self.tab_menu = None;
        self.tab_rename = None;
        self.reorder_open = false;
        self.comment_target = None;
        self.comment_edit = None;
        self.status = status;
    }

    /// Whether a picker that belongs to the ACTIVE document is
    /// pending: a Save As (its write targets the active editor), or
    /// the External Data window's source browse (#32 W2.8: its pick
    /// names a recordset of the active document), or Quick Import's
    /// (#604 W2.9a: its page imports into the active document). A
    /// document swap or a load landing under it would retarget the
    /// result, so those sites wait the picker out.
    pub(super) fn doc_bound_picker_pending(&self) -> bool {
        matches!(
            self.dialog,
            Some(
                PendingDialog::SaveAs(_)
                    | PendingDialog::DataSource(..)
                    | PendingDialog::QuickImportSource(_)
            )
        )
    }

    pub(super) fn begin_dialog(&mut self, kind: PendingKind) {
        if self.dialog.is_some() {
            return; // one native dialog at a time
        }
        let default_name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "drawing.vsdx".into());
        // The Export pane's suggested file (drawing.svg / .png / .pdf,
        // #35) — the save dialog opens on it.
        // Path::file_name handles both separators (#218 review) — a
        // backslash path would survive rsplit('/') whole.
        let default_export_name = std::path::Path::new(self.export_pane.path())
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "drawing.svg".to_string());
        // #111: re-saving a template opens the save dialog on the
        // user's template folder (a .vstx saved there lists under the
        // gallery's My Templates); decided BEFORE the spawn — the
        // dialog worker must not borrow the app.
        let tpl_start_dir = if self
            .path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("vstx"))
        {
            Self::my_shapes_dir().map(|d| d.join("Templates"))
        } else {
            None
        };
        let (tx, rx) = mpsc::channel();
        // The native dialog is untestable headless (rfd opens GTK);
        // an armed preset answers in its place (tests only).
        let preset = self.dialog_preset_for_test.take();

        // Web (#511): the browser halves. Save As resolves
        // immediately — no dialog exists for it (the download bar is
        // the save dialog), so the virtual pick is the default name.
        // The pickers are rfd's async JS dialogs: the picked file's
        // bytes land over the same channel on the next repaint.
        #[cfg(target_arch = "wasm32")]
        {
            // Native-only inputs (the preset seam, the start dir,
            // the export-name default) stay consumed on this target.
            let _ = (&tpl_start_dir, preset.as_ref(), &default_export_name);
            match kind {
                PendingKind::SaveAs => {
                    let _ = tx.send(Some(crate::platform::Picked::Bytes {
                        name: default_name,
                        bytes: Vec::new(),
                    }));
                }
                _ => {
                    let (label, exts) = web_pick_filters(kind);
                    crate::platform::spawn_pick(label, exts, tx);
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            let picked = match preset {
                Some(p) => p,
                None => match kind {
                    PendingKind::Open => rfd::FileDialog::new()
                        .add_filter(
                            crate::i18n::strs().msg_visio_vsdx_family(),
                            &["vsdx", "vstx", "vssx"],
                        )
                        .pick_file(),
                    // #361: drawings only — the repair flight repairs a
                    // DOCUMENT open; a stencil still lands in the Shapes
                    // pane through the plain path, so the repair picker
                    // does not offer it (CodeRabbit round 3).
                    PendingKind::OpenRepair => rfd::FileDialog::new()
                        .add_filter(
                            crate::i18n::strs().msg_visio_vsdx_family(),
                            &["vsdx", "vstx"],
                        )
                        .pick_file(),
                    PendingKind::OpenStencil => {
                        let mut dlg = rfd::FileDialog::new()
                            .add_filter(crate::i18n::strs().msg_visio_stencil(), &["vssx"]);
                        if let Some(dir) = Self::my_shapes_dir() {
                            let _ = std::fs::create_dir_all(&dir);
                            dlg = dlg.set_directory(dir);
                        }
                        dlg.pick_file()
                    }
                    PendingKind::SaveAs => {
                        // #111: Visio's named save types — Drawing,
                        // Template, Stencil — so custom template
                        // creation is the type picker it is in Visio
                        // (a .vstx saved into the templates dir then
                        // lists under the gallery's My Templates).
                        let mut dlg = rfd::FileDialog::new()
                            .add_filter(crate::i18n::strs().msg_visio_drawing(), &["vsdx"])
                            .add_filter(crate::i18n::strs().msg_visio_template(), &["vstx"])
                            .add_filter(crate::i18n::strs().msg_visio_stencil(), &["vssx"]);
                        if let Some(dir) = tpl_start_dir {
                            dlg = dlg.set_directory(dir);
                        }
                        dlg.set_file_name(&default_name).save_file()
                    }
                    PendingKind::OpenPicture => rfd::FileDialog::new()
                        .add_filter(crate::i18n::strs().msg_pictures(), &["png", "jpg", "jpeg"])
                        .pick_file(),
                    // Any file can be a hyperlink target (#71).
                    PendingKind::HyperlinkAddress => rfd::FileDialog::new().pick_file(),
                    // The External Data window's Browse… (#32 W2.8): the
                    // shown recordset's source file.
                    PendingKind::DataSource(_) => rfd::FileDialog::new()
                        .add_filter(
                            crate::i18n::strs().msg_data_source_files(),
                            &["csv", "json", "xlsx", "db", "sqlite", "sqlite3"],
                        )
                        .pick_file(),
                    // Quick Import's Browse… (#604 W2.9a): the import
                    // source file, same filter.
                    PendingKind::QuickImportSource => rfd::FileDialog::new()
                        .add_filter(
                            crate::i18n::strs().msg_data_source_files(),
                            &["csv", "json", "xlsx", "db", "sqlite", "sqlite3"],
                        )
                        .pick_file(),
                    PendingKind::ExportSave(format) => {
                        // bound so the catalog Strings outlive the call
                        let label = match format {
                            dc::export::Format::Svg => crate::i18n::strs().msg_filter_svg(),
                            dc::export::Format::Png => crate::i18n::strs().msg_filter_png(),
                            dc::export::Format::Pdf => crate::i18n::strs().msg_filter_pdf(),
                        };
                        rfd::FileDialog::new().add_filter(label.as_str(), format.extensions())
                    }
                    .set_file_name(&default_export_name)
                    .save_file(),
                },
            };
            let _ = tx.send(picked.map(crate::platform::Picked::Path));
        });
        self.dialog = Some(match kind {
            PendingKind::Open => PendingDialog::Open(rx),
            PendingKind::OpenRepair => PendingDialog::OpenRepair(rx),
            PendingKind::OpenStencil => PendingDialog::OpenStencil(rx),
            PendingKind::SaveAs => PendingDialog::SaveAs(rx),
            PendingKind::OpenPicture => PendingDialog::OpenPicture(rx),
            PendingKind::HyperlinkAddress => PendingDialog::HyperlinkAddress(rx),
            PendingKind::ExportSave(_) => PendingDialog::ExportSave(rx),
            PendingKind::DataSource(id) => PendingDialog::DataSource(rx, id),
            PendingKind::QuickImportSource => PendingDialog::QuickImportSource(rx),
        });
    }

    /// Poll the background stencil extraction (#104): progress lands
    /// in the status bar — the one piece of UI every shell state
    /// shows — with a repaint heartbeat so it advances without user
    /// input, and a completion note when files were actually written.
    pub(super) fn poll_stencil_extraction(&mut self, ctx: &Context) {
        let Some(h) = self.stencil_extract.take() else {
            return;
        };
        // Drain everything ready this frame (the writer is fast).
        match h.poll() {
            Some(crate::stencil::disk::ExtractionMsg::Progress { done, total }) => {
                self.status = crate::i18n::strs().msg_extracting_built_in_stencils_to(done, total);
                self.stencil_extract = Some(h);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Some(crate::stencil::disk::ExtractionMsg::Done(e)) => {
                if e.failed > 0 {
                    self.status =
                        crate::i18n::strs().msg_builtin_extracted_summary(e.written, e.failed);
                } else if e.written > 0 {
                    self.status = crate::i18n::strs().msg_builtin_extracted_to(e.written);
                }
                // Nothing written (files already current): no noise.
            }
            None => {
                // Nothing ready yet — keep waiting with a heartbeat.
                self.stencil_extract = Some(h);
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    /// Consume a finished dialog result; keep a slow repaint heartbeat
    /// while one is still open so the UI loop (and the window's event
    /// processing) never stalls behind it.
    pub(super) fn poll_dialog(&mut self, ctx: &Context) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        let (picked, again) = match &dialog {
            PendingDialog::Open(rx)
            | PendingDialog::OpenRepair(rx)
            | PendingDialog::SaveAs(rx)
            | PendingDialog::OpenStencil(rx)
            | PendingDialog::OpenPicture(rx)
            | PendingDialog::ExportSave(rx)
            | PendingDialog::HyperlinkAddress(rx)
            | PendingDialog::DataSource(rx, _)
            | PendingDialog::QuickImportSource(rx) => match rx.try_recv() {
                Ok(picked) => (picked, false),
                Err(mpsc::TryRecvError::Empty) => (None, true),
                Err(mpsc::TryRecvError::Disconnected) => (None, false),
            },
        };
        if again {
            self.dialog = Some(dialog);
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        let Some(picked) = picked else {
            // cancelled: drop any chained follow-up
            self.new_after_save = false;
            self.close_after_save = None;
            // #111: the cancelled save dropped the "Save & New" chain —
            // its pending template target goes with it.
            self.new_target = None;
            return;
        };
        match picked {
            crate::platform::Picked::Path(path) => match dialog {
                // #224/#242: the picked-file parse runs on the worker via
                // load() — the scrim's minimum display keeps it visible;
                // a stencil still lands in the Shapes pane synchronously
                // (#83, the routing inside load()).
                PendingDialog::Open(_) => self.load(path),
                // #361: the repair flight — same routing for a stencil,
                // the document open carries the repair fallback.
                PendingDialog::OpenRepair(_) => self.load_with_repair(path),
                PendingDialog::OpenStencil(_) => self.open_stencil(path),
                PendingDialog::OpenPicture(_) => self.insert_picture_file(&path),
                // The picked export target lands in the pane's path field
                // (#35); a typed/picked extension re-targets the format.
                // The External Data window's Browse… (#32 W2.8): the
                // picked file lands in the recordset the Browse was
                // opened for — recorded with the picker, so it holds
                // whichever recordset the window shows on return.
                PendingDialog::DataSource(_, id) => {
                    self.external_data_sources
                        .entry(id)
                        .or_default()
                        .set_picked(path);
                }
                // The picked source lands in the Quick Import page's
                // field (#604 W2.9a) — dropped when the page is no
                // longer up (a swap closed it; reset_external_data_view).
                PendingDialog::QuickImportSource(_) => {
                    if matches!(
                        self.data_selector,
                        Some(data_selector::DataSelector::QuickImport)
                    ) {
                        self.data_selector_model.import.set_picked(path);
                    }
                }
                PendingDialog::ExportSave(_) => self.export_pane.set_path(path.clone()),
                // The picked target lands in the open draft's Address
                // field (#71), stored the way the document's toggle wants
                // it (a path inside the document's directory shows as its
                // relative form when the toggle is on — what 2016 shows).
                PendingDialog::HyperlinkAddress(_) => {
                    let relative = self.relative_paths.get(&self.path);
                    let stored = crate::hyperlink::store_address(
                        &path.to_string_lossy(),
                        crate::hyperlink::doc_dir(&self.path),
                        relative,
                    );
                    if let Some(d) = self.hyperlink_draft.as_mut() {
                        d.address = stored;
                    }
                }
                PendingDialog::SaveAs(_) => {
                    self.save_to(&path);
                    self.finish_save_chains(ctx);
                }
            },
            // The browser picker's result (#511): a picked file's name
            // and bytes, not a path. Only the open flavors produce
            // these (Save As resolves through its immediate virtual
            // pick; ExportSave's Browse is not offered on the web).
            crate::platform::Picked::Bytes { name, bytes } => match dialog {
                PendingDialog::Open(_) => self.load_bytes(name, bytes, false),
                PendingDialog::OpenRepair(_) => self.load_bytes(name, bytes, true),
                PendingDialog::OpenStencil(_) => self.open_stencil_bytes(name, bytes),
                PendingDialog::OpenPicture(_) => self.insert_picture_bytes(&bytes),
                PendingDialog::HyperlinkAddress(_) => {
                    // A picked browser file addresses the draft by its
                    // name — the same store form the native pick uses.
                    let relative = self.relative_paths.get(&self.path);
                    let stored = crate::hyperlink::store_address(
                        &name,
                        crate::hyperlink::doc_dir(&self.path),
                        relative,
                    );
                    if let Some(d) = self.hyperlink_draft.as_mut() {
                        d.address = stored;
                    }
                }
                // The source browse is native-only (#32 W2.8), and so
                // is Quick Import's (#604 W2.9a).
                PendingDialog::DataSource(..) | PendingDialog::QuickImportSource(_) => {}
                PendingDialog::ExportSave(_) => {
                    self.export_pane.set_path(std::path::PathBuf::from(name));
                }
                PendingDialog::SaveAs(_) => {
                    self.save_to(Path::new(&name));
                    self.finish_save_chains(ctx);
                }
            },
        }
    }

    /// The Save As poll's chained follow-ups (#65/#111): a "Save &
    /// New" continues into its template target only on a clean save,
    /// a save-then-close continues only into a clean save's close.
    fn finish_save_chains(&mut self, ctx: &Context) {
        if self.new_after_save {
            if self.dirty {
                // save failed — keep the document open, drop the chain
                self.new_after_save = false;
                self.new_target = None;
            } else {
                self.consume_new_target();
            }
        } else if let Some(target) = self.close_after_save.take() {
            if !self.dirty {
                // save succeeded — the close continues (GitHub #65)
                self.finish_close(ctx, target);
            }
            // save failed — keep everything open
        }
    }

    pub(super) fn save_to(&mut self, path: &Path) {
        let Some(ed) = self.ed.as_mut() else { return };
        // Keep the package KIND aligned with the target extension
        // (`.vsdx` drawing, `.vstx` template, `.vssx` stencil — #111
        // review: Save As `.vstx` writes a real template, saving a
        // starter-derived drawing as `.vsdx` writes a real drawing).
        // Restore on write failure so an aborted save mutates nothing.
        let prev_kind = ed.doc.main_content_type.clone();
        if let Some(ct) = vsdx::opc::main_content_type_for_ext(path) {
            ed.doc.main_content_type = Some(ct.to_string());
        }
        // #511: one write call, two destinations — the native
        // crash-safe file write, or (web) a browser download under
        // the path's file name.
        match crate::platform::write_document(ed, path) {
            Ok(()) => {
                self.status = crate::i18n::strs().msg_saved_path(path.display().to_string());
                self.dirty = false;
                // #213: saving cleanly removes the recovery copies —
                // the document's pre-save stem (a Save As moved it)
                // and the saved name's.
                let old = self.path.clone();
                if !old.as_os_str().is_empty() {
                    self.clear_recovery_copy_for(&old);
                }
                self.path = path.to_path_buf();
                self.clear_recovery_copy_for(path);
                self.recent.record(path);
            }
            Err(e) => {
                if let Some(ed) = self.ed.as_mut() {
                    ed.doc.main_content_type = prev_kind;
                }
                self.status = crate::i18n::strs().msg_save_failed_e(e);
            }
        }
    }

    // -- AutoRecover (#213) -------------------------------------------------

    /// #213: clear one document's recovery snapshot from EVERY
    /// recognized recovery dir (the custom Save-page location and the
    /// app default can each hold a pair written while it was the
    /// write dir), invalidating any in-flight snapshot worker — and
    /// delete the exact files a completed RESTORE left on disk (they
    /// outlive the restore until this decision; the identity clear
    /// alone can miss a snapshot from a since-unconfigured dir,
    /// PR #419 review round 2). Untitled documents have no copy — no
    /// original, never autosaved (owner decision 2026-11-28).
    pub(super) fn clear_recovery_copy_for(&mut self, path: &Path) {
        let dirs = crate::autorecover::recovery_dirs(
            crate::recent::config_base().as_deref(),
            &self.options_store.autorecover_dir,
        );
        crate::autorecover::clear_original(path, &dirs);
        if let Some(r) = self.restored.take() {
            crate::autorecover::clear_restored(&r);
        }
    }

    /// Every open document — the active one first, then the inactive
    /// sessions (the Window switcher's order): (editor, path, dirty).
    fn each_document(&self) -> impl Iterator<Item = (&Editor, &Path, bool)> {
        let active = self
            .ed
            .as_ref()
            .map(|ed| (ed, self.path.as_path(), self.dirty));
        let sessions = self.docs.iter().map(|d| (&d.ed, d.path.as_path(), d.dirty));
        active.into_iter().chain(sessions)
    }

    fn any_dirty_pathed_document(&self) -> bool {
        self.each_document()
            .any(|(_, path, dirty)| dirty && !path.as_os_str().is_empty())
    }

    /// #213: the autosave tick — a per-frame deadline check; when the
    /// interval elapses, every dirty PATHED document (active +
    /// inactive sessions) snapshots to the recovery dir. The snapshot
    /// clones at this frame boundary — a consistent read, never
    /// mid-command — and the write runs on the worker thread (the
    /// stencil-extractor discipline: the UI never blocks on disk).
    /// The tick runs only for a persisting options store (production,
    /// or a test's `persisting_for_test` seam): the ephemeral headless
    /// stores keep kittest inert, and an untitled document never
    /// autosaves (owner decision 2026-11-28).
    pub(super) fn poll_autosave(&mut self, ctx: &Context) {
        if self.closing || !self.options_store.persists() {
            return;
        }
        let dirs = crate::autorecover::recovery_dirs(
            crate::recent::config_base().as_deref(),
            &self.options_store.autorecover_dir,
        );
        let Some(dir) = dirs.into_iter().next() else {
            return; // no config base and no custom location: nowhere to write
        };
        let Some(interval) = crate::autorecover::interval(
            self.options_store.autorecover_minutes,
            self.options_store.autorecover,
        ) else {
            return; // off (the Save page checkbox, or the 0 knob)
        };
        if self.autosave_last.elapsed() >= interval {
            self.autosave_last = web_time::Instant::now();
            for (ed, path, dirty) in self.each_document() {
                if !dirty || path.as_os_str().is_empty() {
                    continue;
                }
                // dispatch_snapshot bumps the document's generation
                // (its publish is generation-checked, so a clear that
                // races this worker wins) and writes on the worker.
                crate::autorecover::dispatch_snapshot(
                    ed.doc.clone(),
                    path.to_path_buf(),
                    dir.clone(),
                );
            }
        }
        // Idle wake-up: an egui app gets no frames while idle, so the
        // deadline check needs the repaint that runs it (the stencil
        // heartbeat rule) — only while there is something to save.
        if self.any_dirty_pathed_document() {
            let remaining = interval
                .saturating_sub(self.autosave_last.elapsed())
                .max(Duration::from_millis(100));
            ctx.request_repaint_after(remaining);
        }
    }

    /// #213: the Document Recovery pane's glue — draw it (it self-
    /// gates on the startup scan's entries), then apply the frame's
    /// outcomes: Discard deletes the recovery files; Restore removes
    /// the entry, arms the landing, and opens the snapshot through
    /// the normal load path. Esc dismisses the pane for this session
    /// (the files stay; the next start offers them again).
    pub(super) fn poll_recovery(&mut self, ctx: &Context) {
        if self.recovery_dismissed || self.recoveries.is_empty() {
            return;
        }
        let esc_blocked = self.confirm_close.is_some() || self.confirm_new;
        let result = crate::autorecover::recovery_window(ctx, &self.recoveries, esc_blocked);
        if result.dismissed {
            self.recovery_dismissed = true;
            return;
        }
        // Descending index order: removals don't shift the pending
        // ones (one action per entry even if a row was double-clicked
        // within the frame).
        let mut actions = result.actions;
        actions.sort_by_key(|(ix, _)| std::cmp::Reverse(*ix));
        actions.dedup_by_key(|(ix, _)| *ix);
        for (ix, action) in actions {
            let Some(entry) = self.recoveries.get(ix).cloned() else {
                continue;
            };
            match action {
                crate::autorecover::EntryAction::Discard => {
                    crate::autorecover::clear_files(&crate::autorecover::entry_files(&entry));
                    self.recoveries.remove(ix);
                }
                crate::autorecover::EntryAction::Restore => {
                    // One in-flight open at a time (the modal-flight
                    // rule): the entry stays for a retry once it lands.
                    if self.loading.is_some() {
                        continue;
                    }
                    let path = entry.recovery_path.clone();
                    self.restore_landing = Some(crate::autorecover::RestoreLanding {
                        original: entry.original.clone(),
                        entry,
                    });
                    self.recoveries.remove(ix);
                    self.load(path);
                }
            }
        }
    }

    // -- hit testing ------------------------------------------------------
}
