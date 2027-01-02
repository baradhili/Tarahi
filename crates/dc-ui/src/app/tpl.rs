//! The New-from-template gallery's app glue (GitHub #111): the
//! backstage New page (categories, cards, previews, the user's own
//! templates), the user-initiated download flight, and the
//! new-from-template open path. The shipped index, cache paths, and
//! the fetch itself live in [`crate::templates`].

use super::*;
use crate::templates::Category;

/// How many preview parses may be in flight at once — each spawns a
/// thread that reads and parses a multi-megabyte package; two keeps
/// the gallery filling progressively without a thread burst.
const PREVIEW_INFLIGHT_CAP: usize = 2;

/// The gallery's session state.
#[derive(Default)]
pub(super) struct Gallery {
    /// kittest hermeticity (the `stencil_disk` rule): the templates
    /// dir the gallery uses, overriding the production My Shapes
    /// location. `None` in every headless constructor so tests never
    /// read the user's real folder; a test plants `Some(tempdir)`.
    pub(super) dir_for_test: Option<PathBuf>,
    /// The category filter (`None` = all categories).
    pub(super) filter: Option<Category>,
    /// The one user-initiated download in flight.
    pub(super) download: Option<TplDownload>,
    /// Per-file preview state, keyed by the file's path string.
    pub(super) previews: std::collections::HashMap<String, TplPreview>,
}

/// A template download in flight: everything the landing needs (the
/// entry's display name and where the cached file was to land) plus
/// the worker's result channel.
pub(super) struct TplDownload {
    pub(super) name: String,
    pub(super) path: PathBuf,
    pub(super) rx: Receiver<Result<(), String>>,
    /// A newer New-decision already STARTED while this flight was
    /// running (another template's load, a starter, or a blank): the
    /// worker still finishes caching the file, but its landing defers
    /// (the note points back at the gallery) instead of replacing the
    /// newer document.
    pub(super) superseded: bool,
}

/// A preview worker's result: the first page's SVG plus its size in
/// inches.
type PreviewResult = Result<(String, f64, f64), String>;

/// One file's preview state. The preview is an SVG serialization of
/// the file's first page, built on a worker thread (never the UI
/// thread — the parse is the expensive half of the open pipeline) and
/// rasterized through the shared [`TextureCache`] with `gen` as the
/// version: a completed download bumps it so the card re-previews the
/// new bytes instead of serving the old texture.
#[derive(Default)]
pub(super) struct TplPreview {
    gen: u64,
    pub(super) svg: Option<(String, f64, f64)>,
    rx: Option<Receiver<PreviewResult>>,
    /// The parse failed — stop retrying for this session (a corrupt
    /// file is the user's to fix, not a per-frame retry loop).
    failed: bool,
}

/// What a gallery click starts: a catalog entry (by its stable slug —
/// the file downloads on first use), a file already on disk (the
/// user's own template, or an already-cached entry), or a built-in
/// starter (embedded bytes — no disk, no network, works on the web
/// build).
#[derive(Clone)]
pub(super) enum TplTarget {
    Catalog { slug: String },
    File { path: PathBuf, name: String },
    Starter { name: String },
}

/// A template package's first page as SVG plus its page size in
/// inches — the pre-built half of a card preview (`render_page` on
/// the worker, so the UI thread never parses a package for a
/// thumbnail).
fn build_preview_bytes(bytes: &[u8]) -> PreviewResult {
    let doc = vsdx::parse::parse_bytes(bytes).map_err(|e| format!("{e:#}"))?;
    let page = doc.pages.first().ok_or("the template has no pages")?;
    let svg = dc::svg::render_page(&doc, page).map_err(|e| format!("{e:#}"))?;
    let n = |name: &str| {
        page.sheet()
            .and_then(|s| s.cell(name))
            .and_then(|c| c.numeric())
            .unwrap_or(0.0)
    };
    Ok((svg, n("PageWidth").max(0.1), n("PageHeight").max(0.1)))
}

/// The file-backed form of [`build_preview_bytes`].
fn build_preview(path: &Path) -> PreviewResult {
    let bytes = std::fs::read(path).map_err(|e| format!("{e}"))?;
    build_preview_bytes(&bytes)
}

impl App {
    /// The gallery's template dir: the test override, else (production
    /// only — the `stencil_disk` gate keeps headless kittest off the
    /// user's real My Shapes) `<My Shapes>/Templates`.
    fn tpl_dir(&self) -> Option<PathBuf> {
        self.tpl.dir_for_test.clone().or_else(|| {
            self.stencil_disk
                .then(Self::my_shapes_dir)
                .flatten()
                .map(|m| crate::templates::templates_dir(&m))
        })
    }

    /// A catalog entry's cache file, when a dir is configured.
    fn tpl_cache_path(&self, slug: &str, format: &str) -> Option<PathBuf> {
        self.tpl_dir()
            .map(|d| crate::templates::cache_path(&d, slug, format))
    }

    /// Gallery click: the same unsaved-changes gate as File → New —
    /// a dirty document prompts first, and the confirmed prompt runs
    /// the template instead of the blank drawing (`new_target`).
    pub(super) fn use_template(&mut self, target: TplTarget) {
        if self.doc_bound_picker_pending() || self.tpl_blocked_by_open(&target) {
            return;
        }
        // A live draft commits BEFORE the gate: the commit is what
        // makes in-progress typing visible to the dirty check —
        // gating first would run the start over a "clean" document
        // and the landing's own commit would drop the text with the
        // outgoing editor (greptile round). A REFUSED commit stops
        // the template start (#656): the draft stays live with its
        // document — fix it (or abandon the edit) and click again.
        if self.text_edit.is_some() && !self.end_text_edit(true) {
            return;
        }
        if self.dirty && self.ed.is_some() {
            self.confirm_new = true;
            self.new_target = Some(target);
            return;
        }
        self.run_tpl(target);
    }

    /// Whether an ordinary File → Open flight currently owns
    /// `self.loading`. Ordinary Open flights keep their modal guard;
    /// an older New-from-template/starter flight (`new_name.is_some()`)
    /// may be replaced by a newer New choice (#111 review).
    fn open_flight_blocking_new(&self) -> bool {
        self.loading.as_ref().is_some_and(|l| l.new_name.is_none())
    }

    /// Whether `target` requires `self.loading` and is currently blocked
    /// by an ordinary File → Open flight.
    fn tpl_blocked_by_open(&self, target: &TplTarget) -> bool {
        if !self.open_flight_blocking_new() {
            return false;
        }
        match target {
            TplTarget::File { .. } | TplTarget::Starter { .. } => true,
            TplTarget::Catalog { slug } => crate::templates::by_slug(slug)
                .and_then(|e| self.tpl_cache_path(slug, crate::templates::format(e)))
                .is_some_and(|p| p.is_file()),
        }
    }

    /// Run a confirmed template start: a file opens straight through
    /// the new-document load; a catalog entry opens its cached file,
    /// or fetches it first (user-initiated, into the cache dir — the
    /// cached file becomes the entry's identity).
    fn run_tpl(&mut self, target: TplTarget) {
        self.new_target = None;
        // Visio semantics: the New screen closes the moment a start
        // runs (blank or template) — the document (or the download
        // status) takes over. The dirty-gate prompt already ran by
        // here, so nothing is left open behind it. If an ordinary Open
        // flight owns `self.loading`, keep the gallery open rather than
        // dismissing it into a silent no-op (#111 review).
        match target {
            TplTarget::File { path, name } => {
                if self.open_flight_blocking_new() {
                    return;
                }
                self.backstage = false;
                self.begin_tpl_load(path, name);
            }
            TplTarget::Starter { name } => {
                if self.open_flight_blocking_new() {
                    return;
                }
                let Some(e) = crate::templates::starter_by_name(&name) else {
                    return;
                };
                self.backstage = false;
                self.begin_async_load_bytes_as_new(e.bytes.to_vec(), e.name.to_string());
            }
            TplTarget::Catalog { slug } => {
                let Some(e) = crate::templates::by_slug(&slug) else {
                    return;
                };
                let Some(path) = self.tpl_cache_path(&slug, crate::templates::format(e)) else {
                    self.backstage = false;
                    self.status = crate::i18n::strs().msg_template_storage_missing();
                    return;
                };
                if path.is_file() {
                    if self.open_flight_blocking_new() {
                        return;
                    }
                    self.backstage = false;
                    self.begin_tpl_load(path, e.name.to_string());
                    return;
                }
                if self.tpl.download.is_some() {
                    self.backstage = false;
                    self.status = crate::i18n::strs().msg_template_download_in_progress();
                    return;
                }
                self.backstage = false;
                if self.loading.as_ref().is_some_and(|l| l.new_name.is_some()) {
                    self.loading = None;
                }
                let (tx, rx) = mpsc::channel();
                let url = e.url.to_string();
                let dir = path.parent().map(Path::to_path_buf);
                let wpath = path.clone();
                std::thread::spawn(move || {
                    // The dir is created on demand (first download into
                    // a fresh My Shapes); the write goes through a
                    // .part temp so a crash mid-write never leaves a
                    // half package under the entry's own name.
                    let work = || -> Result<(), String> {
                        let dir = dir.ok_or("no template storage location")?;
                        std::fs::create_dir_all(&dir).map_err(|e| format!("{e}"))?;
                        let bytes = crate::templates::download(&url)?;
                        let tmp = wpath.with_extension("part");
                        std::fs::write(&tmp, &bytes).map_err(|e| format!("{e}"))?;
                        std::fs::rename(&tmp, &wpath).map_err(|e| format!("{e}"))?;
                        Ok(())
                    };
                    let _ = tx.send(work());
                });
                self.status = crate::i18n::strs().msg_downloading_template_name(e.name);
                self.tpl.download = Some(TplDownload {
                    name: e.name.to_string(),
                    path,
                    rx,
                    superseded: false,
                });
            }
        }
    }

    /// A newer New-decision is STARTING (this template's load flight,
    /// a starter's, or a blank's — see the call sites): revoke the
    /// pending download's auto-open. The worker still finishes caching
    /// the file; the landing defers with the back-at-the-gallery note
    /// (CodeRabbit round: a starter that started while a catalog
    /// download was in flight used to be silently replaced by the
    /// older completion — the poll only deferred for a pending prompt
    /// or target, not for a start that had already landed).
    pub(super) fn supersede_pending_tpl_download(&mut self) {
        if let Some(d) = self.tpl.download.as_mut() {
            d.superseded = true;
        }
    }

    /// Open a template file as a NEW untitled drawing (Visio's
    /// New-from-template): the async parse pipeline with a different
    /// landing — no MRU entry, no file path (Save asks for a name).
    fn begin_tpl_load(&mut self, path: PathBuf, name: String) {
        // A newer template start replaces an older in-flight New load
        // (#111 review), while keeping an ordinary Open flight intact.
        if self.loading.as_ref().is_some_and(|l| l.new_name.is_some()) {
            self.loading = None;
        }
        if self.loading.is_some() {
            return; // one in-flight open at a time (the modal rule)
        }
        self.supersede_pending_tpl_download();
        self.begin_async_load_as_new(path, name);
    }

    /// #111: the confirmed New decision — the pending template target
    /// the unsaved-changes prompt was armed with, else the blank
    /// drawing. Every confirmed-New landing site (the prompt's Save
    /// and Discard arms, the save-as chain after "Save & New") routes
    /// through here so a template click and a blank click behave
    /// identically past the prompt.
    pub(super) fn consume_new_target(&mut self) {
        let target = self.new_target.take();
        // The decision is consumed HERE, even when the target's work
        // goes async (an uncached template downloads first): a prompt
        // left armed would re-ask after Discard, and its second
        // Discard would run the now-empty target as a blank New
        // (review round 2). The same one-shot rule clears a "Save &
        // New" continuation — a download that outlives it must not
        // hijack a later, unrelated Save As into a surprise blank.
        self.confirm_new = false;
        self.new_after_save = false;
        match target {
            Some(t) => self.run_tpl(t),
            None => self.start_new(),
        }
    }

    /// Poll the gallery's workers once per frame: the download flight
    /// (a landed file opens straight into the new-document load; a
    /// failure surfaces as a status note — a dead index entry
    /// degrades gracefully) and every in-flight preview parse.
    /// Heartbeat repaints while anything is pending (the
    /// stencil-extraction rule: an idle window runs no frames).
    pub(super) fn poll_tpl(&mut self, ctx: &Context) {
        if let Some(d) = self.tpl.download.take() {
            match d.rx.try_recv() {
                Ok(Ok(())) => {
                    // The file changed on disk — age the preview so the
                    // card re-previews the new bytes.
                    if let Some(p) = self.tpl.previews.get_mut(&d.path.display().to_string()) {
                        p.gen = p.gen.wrapping_add(1);
                        p.svg = None;
                        p.failed = false;
                    }
                    // Review round 2: a NEWER New decision pending (a
                    // prompt is up over a dirty document, or another
                    // target waits behind it) outranks this completion
                    // — dispatching would overwrite `new_target` and
                    // Discard would open THIS template instead of the
                    // one the user picked last. And a decision that
                    // already STARTED (another template, a starter, a
                    // blank — the flag `supersede_pending_tpl_download`
                    // set on the flight) outranks it the same way. The
                    // file stays cached; a note says where to find it.
                    // And so does a document-bound picker (a Save As, or
                    // the External Data window's source browse, #32
                    // W2.8): `use_template` would drop the start under
                    // it silently — the file stays cached, the note
                    // says where.
                    let superseded = d.superseded
                        || self.confirm_new
                        || self.new_target.is_some()
                        || self.doc_bound_picker_pending();
                    if superseded {
                        self.status = crate::i18n::strs().msg_template_download_deferred(&d.name);
                    } else {
                        // The click's dirty gate ran BEFORE the
                        // download; the flight took seconds, and the
                        // shell was live the whole time (the backstage
                        // closed on click) — edits made meanwhile must
                        // not be silently discarded by the landing
                        // (review round). Route through the same
                        // decision: dirty re-prompts (the target waits
                        // in `new_target`), clean opens.
                        self.use_template(TplTarget::File {
                            path: d.path,
                            name: d.name,
                        });
                    }
                }
                Ok(Err(e)) => self.status = crate::i18n::strs().msg_template_download_failed_e(e),
                Err(mpsc::TryRecvError::Empty) => {
                    self.tpl.download = Some(d);
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.status = crate::i18n::strs()
                        .msg_template_download_failed_e(String::from("the download worker died"));
                }
            }
        }
        let mut pending = false;
        for p in self.tpl.previews.values_mut() {
            let Some(rx) = &p.rx else { continue };
            match rx.try_recv() {
                Ok(Ok(svg)) => {
                    p.svg = Some(svg);
                    p.rx = None;
                }
                Ok(Err(_)) => {
                    p.failed = true;
                    p.rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => pending = true,
                Err(mpsc::TryRecvError::Disconnected) => {
                    p.failed = true;
                    p.rx = None;
                }
            }
        }
        if pending {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    /// The card preview for a cached template file: the landed SVG
    /// (cloned for the texture closure) with its page size and cache
    /// generation, `None` while the parse is on a worker (or failed).
    /// Spawns at most [`PREVIEW_INFLIGHT_CAP`] parses; under the sync
    /// seam (kittest) the parse runs inline so goldens are
    /// deterministic.
    fn tpl_preview(&mut self, ctx: &Context, path: &Path) -> Option<(String, f64, f64, u64)> {
        // Counted before the entry borrow (read before the map's
        // mutable borrow starts); only consulted on the spawn path.
        let inflight = self
            .tpl
            .previews
            .values()
            .filter(|p| p.rx.is_some())
            .count();
        let key = path.display().to_string();
        let entry = self.tpl.previews.entry(key).or_default();
        if entry.failed {
            return None;
        }
        // A landed preview serves regardless of other workers in
        // flight — the cap gates only STARTING a new parse (review
        // round: the early return hid completed previews behind the
        // fallback icon while unrelated parses ran).
        if let Some((svg, w, h)) = &entry.svg {
            return Some((svg.clone(), *w, *h, entry.gen));
        }
        if entry.rx.is_none() {
            if inflight >= PREVIEW_INFLIGHT_CAP {
                ctx.request_repaint_after(Duration::from_millis(100));
                return None;
            }
            if crate::svgimg::sync_forced() {
                match build_preview(path) {
                    Ok(svg) => {
                        entry.svg = Some(svg.clone());
                        return Some((svg.0, svg.1, svg.2, entry.gen));
                    }
                    Err(_) => {
                        entry.failed = true;
                        return None;
                    }
                }
            }
            let (tx, rx) = mpsc::channel();
            let p = path.to_path_buf();
            std::thread::spawn(move || {
                let _ = tx.send(build_preview(&p));
            });
            entry.rx = Some(rx);
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        None
    }

    /// The card preview for a built-in starter: the embedded bytes
    /// through the same worker/seam split as [`Self::tpl_preview`],
    /// keyed by the starter's name (nothing ever lands in the
    /// templates dir — the cache stays user-only). Web (#511): no
    /// worker threads — the tiny embedded package parses inline.
    fn tpl_preview_starter(&mut self, ctx: &Context, name: &str) -> Option<(String, f64, f64)> {
        let inflight = self
            .tpl
            .previews
            .values()
            .filter(|p| p.rx.is_some())
            .count();
        let key = format!("starter:{name}");
        let entry = self.tpl.previews.entry(key).or_default();
        if entry.failed {
            return None;
        }
        if let Some((svg, w, h)) = &entry.svg {
            return Some((svg.clone(), *w, *h));
        }
        if entry.rx.is_none() {
            if inflight >= PREVIEW_INFLIGHT_CAP {
                ctx.request_repaint_after(Duration::from_millis(100));
                return None;
            }
            let e = crate::templates::starter_by_name(name)?;
            let bytes = e.bytes.to_vec();
            if crate::svgimg::sync_forced() || crate::platform::is_web() {
                return match build_preview_bytes(&bytes) {
                    Ok(svg) => {
                        entry.svg = Some(svg.clone());
                        Some(svg)
                    }
                    Err(_) => {
                        entry.failed = true;
                        None
                    }
                };
            }
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(build_preview_bytes(&bytes));
            });
            entry.rx = Some(rx);
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        None
    }

    /// The backstage New page (#111): search-first header, the
    /// category filter row, the Blank drawing card, and the gallery —
    /// the built-in starters (always available, offline and web), the
    /// per-category sections of catalog cards (live previews for
    /// cached files, a cloud-download glyph for the rest), and the
    /// user's own templates from the templates dir. Returns whether
    /// the blank card was clicked (the caller owns that flow).
    pub(super) fn backstage_new_page(&mut self, ui: &mut Ui, search_text: &mut str) -> bool {
        // Category filter row: All + every populated category.
        // Web (#511): no catalog sections below — the chips cover the
        // starter categories instead (the only categorised content).
        {
            let cats = if crate::platform::is_web() {
                crate::templates::starter_categories()
            } else {
                crate::templates::categories()
            };
            ui.horizontal_wrapped(|ui| {
                let mut all = egui::Button::new(
                    egui::RichText::new(crate::i18n::strs().msg_all_categories()).size(12.0),
                );
                if self.tpl.filter.is_none() {
                    all = all.fill(theme::shell_tokens(ui.visuals()).rail_selected);
                }
                if ui.add(all).clicked() {
                    self.tpl.filter = None;
                }
                for c in cats {
                    let mut b = egui::Button::new(egui::RichText::new(c.label()).size(12.0));
                    if self.tpl.filter == Some(c) {
                        b = b.fill(theme::shell_tokens(ui.visuals()).rail_selected);
                    }
                    if ui.add(b).clicked() {
                        self.tpl.filter = Some(c);
                    }
                }
            });
        }
        ui.add_space(10.0);
        ui.weak(crate::i18n::strs().msg_new_page_note());

        let q = crate::i18n::search_fold(search_text.trim());
        let dir = self.tpl_dir();
        let user_files = crate::templates::scan_user_templates(dir.as_deref());
        let mut new_blank = false;
        // Cards actually shown under the ACTIVE filter and query — the
        // search-miss note keys off this, not off a second predicate
        // that could disagree with what painted (review round: matches
        // in unselected categories used to suppress the note).
        let mut shown_cards = 0usize;
        // The gallery scrolls (42 catalog entries plus the user's own
        // templates far exceed one screen); the header, chips, and
        // note stay pinned above the scroll.
        egui::ScrollArea::vertical()
            .id_salt("tpl_gallery_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(12.0);
                // The blank drawing card: always first, always
                // available — the pure-offline floor under the
                // starters.
                ui.horizontal_wrapped(|ui| {
                    if backstage_card(
                        ui,
                        Icon::New,
                        &crate::i18n::strs().msg_blank_drawing(),
                        true,
                    ) {
                        new_blank = true;
                    }
                });
                // The user's own templates (save-as-`.vstx` into the
                // templates dir, or dropped there): name-sorted,
                // outside the catalog.
                if !user_files.is_empty() && self.tpl.filter.is_none() {
                    let shown: Vec<_> = user_files
                        .iter()
                        .filter(|(n, _)| q.is_empty() || crate::i18n::search_fold(n).contains(&q))
                        .collect();
                    if !shown.is_empty() {
                        ui.add_space(8.0);
                        let heading = ui.label(
                            egui::RichText::new(crate::i18n::strs().msg_my_templates()).strong(),
                        );
                        if let Some(d) = &dir {
                            heading.on_hover_text(
                                crate::i18n::strs().msg_my_templates_tip(d.display().to_string()),
                            );
                        }
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            for (name, path) in shown {
                                shown_cards += 1;
                                if self.tpl_card(ui, name, CardSrc::File(path.as_path()), true) {
                                    let t = TplTarget::File {
                                        path: path.clone(),
                                        name: name.clone(),
                                    };
                                    self.use_template(t);
                                }
                            }
                        });
                    }
                }
                // The built-in starters (#111): always available —
                // embedded packages, no download, no cache, and the
                // web build's only template content. Cards join the
                // category filter and the search (which also matches
                // the section heading, like the catalog sections).
                {
                    let heading = crate::i18n::strs().msg_builtin_templates();
                    let shown: Vec<&crate::templates::StarterEntry> = crate::templates::STARTERS
                        .iter()
                        .filter(|s| self.tpl.filter.is_none_or(|f| f == s.category))
                        .filter(|s| {
                            q.is_empty()
                                || crate::i18n::search_fold(s.name).contains(&q)
                                || crate::i18n::search_fold(&heading).contains(&q)
                                // The category matches too, exactly like
                                // the catalog sections' cards — searching
                                // "business" keeps the Business starter
                                // (on web the translated chip is the only
                                // localized handle for it).
                                || crate::i18n::search_fold(&s.category.label()).contains(&q)
                        })
                        .collect();
                    if !shown.is_empty() {
                        if q.is_empty() {
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new(&heading).strong());
                            ui.add_space(4.0);
                        }
                        ui.horizontal_wrapped(|ui| {
                            for e in shown {
                                shown_cards += 1;
                                if self.tpl_card(ui, e.name, CardSrc::Starter, true) {
                                    let t = TplTarget::Starter {
                                        name: e.name.to_string(),
                                    };
                                    self.use_template(t);
                                }
                            }
                        });
                    }
                }
                // The catalog sections: one per category (filtered to
                // the selection), cards filtered by the search query —
                // which also matches a category's own name (searching
                // "network" keeps the Networks section).
                // Web (#511): the downloadable catalog is native-only
                // in v1 (no cache dir to land in, no fetch) — the
                // Blank card and the built-in starters remain.
                for c in crate::templates::categories()
                    .into_iter()
                    .filter(|_| !crate::platform::is_web())
                {
                    if let Some(f) = self.tpl.filter {
                        if f != c {
                            continue;
                        }
                    }
                    let label = c.label();
                    let entries: Vec<&crate::templates::TemplateEntry> = crate::templates::CATALOG
                        .iter()
                        .filter(|e| e.category == c)
                        .filter(|e| {
                            q.is_empty()
                                || crate::i18n::search_fold(e.name).contains(&q)
                                || crate::i18n::search_fold(&label).contains(&q)
                        })
                        .collect();
                    if entries.is_empty() {
                        continue;
                    }
                    if q.is_empty() {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(label).strong());
                        ui.add_space(4.0);
                    }
                    ui.horizontal_wrapped(|ui| {
                        for e in entries {
                            shown_cards += 1;
                            let cached = self
                                .tpl_cache_path(
                                    &crate::templates::slug(e),
                                    crate::templates::format(e),
                                )
                                .filter(|p| p.is_file());
                            if self.tpl_card(
                                ui,
                                e.name,
                                cached.as_deref().map_or(CardSrc::Download, CardSrc::File),
                                true,
                            ) {
                                let t = TplTarget::Catalog {
                                    slug: crate::templates::slug(e),
                                };
                                self.use_template(t);
                            }
                        }
                    });
                }
                // The search-miss note: nothing is shown under the
                // active filter and query (`shown_cards` counts exactly
                // what painted, so a match in another category no
                // longer suppresses it).
                if !q.is_empty() && !"blank drawing".contains(&q) && shown_cards == 0 {
                    ui.add_space(8.0);
                    ui.weak(crate::i18n::strs().msg_no_templates_match(search_text.trim()));
                }
            });
        new_blank
    }

    /// One template card: the 2010 tile metrics with a live preview
    /// when the art is at hand (rendered by OUR renderer from the
    /// package bytes — never a hotlinked PNG), the cloud-download
    /// glyph for an uncached catalog entry, and the built-in tip for
    /// a starter. The caption is a real Label (kittest queries it);
    /// `src` decides the preview source and affordance.
    fn tpl_card(&mut self, ui: &mut Ui, name: &str, src: CardSrc<'_>, enabled: bool) -> bool {
        let t = theme::shell_tokens(ui.visuals());
        // Sized allocation so the card wraps inside
        // `horizontal_wrapped` (a bare layout child reserves the row's
        // whole remaining width — see backstage_card's note).
        ui.allocate_ui_with_layout(
            Vec2::new(120.0, 128.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                let (tile, _) = ui.allocate_exact_size(Vec2::new(120.0, 96.0), Sense::hover());
                ui.painter().rect_filled(tile, 3.0, t.card_bg);
                ui.painter().rect_stroke(
                    tile,
                    3.0,
                    Stroke::new(1.0, t.ribbon_group),
                    egui::StrokeKind::Middle,
                );
                let tip = match src {
                    CardSrc::Starter => crate::i18n::strs().msg_builtin_template_tip(),
                    CardSrc::File(_) => crate::i18n::strs().msg_template_open_tip(),
                    CardSrc::Download => crate::i18n::strs().msg_template_download_tip(),
                };
                // The widget id keys by the card's SOURCE, not its
                // caption: sibling card sections share one egui scope,
                // so a starter named like a catalog entry (or a user
                // file named like either) would collide and trip egui's
                // id-clash marker. The prefixes are disjoint across
                // sections and names/paths/slugs are unique within one.
                let id = match src {
                    CardSrc::File(path) => format!("tpl-file-{}", path.display()),
                    CardSrc::Download => format!("tpl-catalog-{name}"),
                    CardSrc::Starter => format!("tpl-starter-{name}"),
                };
                // (svg, w, h, texture gen, texture key) — the starter
                // key carries its name (nothing lands on disk), files
                // key by path; a starter's bytes never change so its
                // gen stays 0.
                let art: Option<(String, f64, f64, u64, String)> = match src {
                    CardSrc::File(path) => {
                        self.tpl_preview(ui.ctx(), path).map(|(svg, w, h, gen)| {
                            (svg, w, h, gen, format!("tpl-{}", path.display()))
                        })
                    }
                    CardSrc::Starter => self
                        .tpl_preview_starter(ui.ctx(), name)
                        .map(|(svg, w, h)| (svg, w, h, 0, format!("tpl-starter-{name}"))),
                    CardSrc::Download => None,
                };
                let mut painted = false;
                if let Some((svg, w_in, h_in, gen, key)) = art {
                    // Aspect-true page fitted into the tile.
                    let ppi = (104.0 / w_in).min(88.0 / h_in) as f32;
                    let fit = Vec2::new((w_in * ppi as f64) as f32, (h_in * ppi as f64) as f32);
                    let r = Rect::from_center_size(tile.center(), fit);
                    let svg2 = svg.clone();
                    if let Ok(Some(tex)) =
                        self.tex
                            .get(ui.ctx(), &mut self.pool, w_in, &key, gen, ppi, || {
                                Ok(svg2.clone())
                            })
                    {
                        ui.painter().rect_filled(r, 1.0, Color32::WHITE);
                        ui.painter().image(
                            tex.id(),
                            r,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        painted = true;
                    }
                }
                if !painted {
                    let icon = if src == CardSrc::Download {
                        Icon::CloudDownload
                    } else {
                        Icon::New
                    };
                    icon.paint(
                        ui,
                        Rect::from_center_size(tile.center(), Vec2::splat(44.0)),
                        enabled,
                    );
                }
                let caption = ui
                    .add(
                        egui::Label::new(egui::RichText::new(name).size(12.0).color(t.back_title))
                            .selectable(false),
                    )
                    .on_hover_text(tip);
                let card = tile.union(caption.rect);
                let resp = ui.interact(card, ui.scope_id().with(("tpl_card", id)), Sense::click());
                if resp.hovered() && enabled {
                    ui.painter().rect_stroke(
                        card.shrink(1.0),
                        3.0,
                        Stroke::new(1.5, t.ribbon_hover_edge),
                        egui::StrokeKind::Middle,
                    );
                }
                enabled && resp.clicked()
            },
        )
        .inner
    }
}

/// What a template card's tile shows: a live preview from a file on
/// disk (a cached catalog entry or the user's own template), the
/// cloud-download affordance for an uncached catalog entry, or the
/// embedded-package preview of a built-in starter.
#[derive(Clone, Copy, PartialEq)]
enum CardSrc<'a> {
    File(&'a Path),
    Download,
    Starter,
}
