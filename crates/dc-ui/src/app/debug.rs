//! Test hooks: the debug_* accessors and *_for_test mutators the
//! headless test suite drives state through.

use super::*;

impl App {
    /// Test/introspection hooks for the kittest interaction tests.
    #[doc(hidden)]
    /// #121: seed a shape's text for the spell-check tests — the text
    /// editor's own commit path (one undo step, cache refreshes), so
    /// the dialog walk sees exactly what a user edit produces.
    #[doc(hidden)]
    /// #186: run the AutoAdd pick (the Quick Shapes popup's choice)
    /// directly — the kittest harness cannot hover an arrow and read
    /// the popup in one gesture, so the test drives the same
    /// app-level entry the popup's click runs.
    pub fn debug_autoadd_for_test(&mut self, dir: (f64, f64), key: crate::stencil::MasterKey) {
        self.autoadd(dir, key);
    }

    /// #131: the shape's resolved master id.
    pub fn debug_shape_master(&self, shape: i64) -> Option<i64> {
        let ed = self.ed.as_ref()?;
        let page = ed.doc.pages.get(self.page_idx)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, shape)?;
        sh.master
    }

    /// #131: run the Change Shape pick at the app level (the picker
    /// popup's click), for the kittest harness.
    pub fn debug_change_shape_for_test(&mut self, sid: i64, doc_master: i64) {
        self.apply_change_shape(sid, crate::stencil::StencilId::Document, doc_master);
    }

    /// #131: the same pick resolved through an OPEN STENCIL (the
    /// first-use import path), for the kittest harness.
    pub fn debug_change_shape_stencil_for_test(&mut self, sid: i64, ix: usize, master_id: i64) {
        self.apply_change_shape(sid, crate::stencil::StencilId::Open(ix), master_id);
    }

    pub fn debug_set_shape_text_for_test(&mut self, shape: i64, text: &str) {
        let Some(page) = self.page_id() else {
            return;
        };
        let Some(ed) = self.ed.as_ref() else {
            return;
        };
        let scope = dc_core::Scope::Shape { page, shape };
        let mac = dc::textfunc::text_edit_macro(&ed.doc, &scope, text);
        self.apply(mac);
    }

    /// #121: the word currently flagged by the open spelling pass.
    #[doc(hidden)]
    pub fn debug_spell_word(&self) -> Option<String> {
        self.spell
            .session
            .as_ref()
            .and_then(|s| s.word.as_ref())
            .map(|w| w.token.word.clone())
    }

    /// #121: the ranked suggestions for the flagged word.
    #[doc(hidden)]
    pub fn debug_spell_suggestions(&self) -> Vec<String> {
        self.spell
            .session
            .as_ref()
            .map(|s| s.suggestions.clone())
            .unwrap_or_default()
    }

    /// #121: the session's walk position (page, shape index, total).
    #[doc(hidden)]
    pub fn debug_spell_position(&self) -> Option<(i64, usize, usize)> {
        self.spell
            .session
            .as_ref()
            .map(|s| (s.page, s.idx, s.total))
    }

    /// #121: the app-level custom dictionary's words (Add assertions).
    #[doc(hidden)]
    pub fn debug_spell_custom(&self) -> &[String] {
        &self.spell.custom
    }

    /// #121: a shape's current plain text (the Change assertions).
    #[doc(hidden)]
    pub fn debug_shape_plain_text(&self, shape: i64) -> Option<String> {
        let page = self.page_id()?;
        let ed = self.ed.as_ref()?;
        let p = ed.doc.pages.iter().find(|p| p.id == page)?;
        vsdx::model::find_shape_by_id(&p.shapes, shape).and_then(|s| s.sheet.text.clone())
    }

    pub fn debug_shape_count(&self) -> usize {
        self.ed
            .as_ref()
            .and_then(|ed| ed.doc.pages.get(self.page_idx))
            .map(|p| p.shapes.len())
            .unwrap_or(0)
    }
    #[doc(hidden)]
    pub fn debug_master_cells(&self) -> Vec<(crate::stencil::MasterKey, Rect)> {
        self.stencil.cell_rects.clone()
    }
    /// Column count of the last stencil layout, re-derived from the
    /// actual cell rects (distinct column x positions) so tests check
    /// the rendered layout, not a stored number (GitHub #53).
    #[doc(hidden)]
    pub fn debug_stencil_cols(&self) -> usize {
        let mut xs: Vec<f32> = self
            .stencil
            .cell_rects
            .iter()
            .map(|(_, r)| r.left())
            .collect();
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        xs.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        xs.len()
    }
    /// Width the last stencil layout wrapped into (pane content width
    /// minus the scrollbar allowance) — the input tests use to
    /// re-derive the expected column count (GitHub #53).
    #[doc(hidden)]
    pub fn debug_stencil_wrap_width(&self) -> f32 {
        self.stencil.last_wrap_width
    }
    /// Stencil panel content rect from the last frame; its right edge
    /// plus the 6px frame margin is the panel's resize handle (the
    /// kittest: multi-selection size (#26).
    #[doc(hidden)]
    /// kittest re-wrap tests drag it, GitHub #53).
    #[doc(hidden)]
    pub fn debug_stencil_panel_inner_rect(&self) -> Rect {
        self.stencil_panel_inner
    }
    #[doc(hidden)]
    pub fn debug_canvas_rect(&self) -> Rect {
        self.canvas_rect
    }
    /// kittest: the active view zoom (#22 asserts the entry zoom and
    /// the restore).
    #[doc(hidden)]
    pub fn debug_view_zoom(&self) -> f32 {
        self.view.zoom
    }
    /// #211 kittest: the Pan & Zoom window's thumbnail paper and the
    /// viewport rectangle it drew (screen px; NOTHING while closed) —
    /// the drag targets for the thumb-gesture tests.
    #[doc(hidden)]
    pub fn debug_panzoom_thumb(&self) -> Rect {
        self.panzoom_thumb
    }
    #[doc(hidden)]
    pub fn debug_panzoom_vp(&self) -> Rect {
        self.panzoom_vp
    }
    /// #211 (PR #413 review) kittest: whether the overview's rectangle
    /// lags the live view — the end-of-frame comparison `draw` turns
    /// into the catch-up repaint (kittest's `run()` forces frames, so
    /// the DETECTION is what a test can pin).
    #[doc(hidden)]
    pub fn debug_panzoom_view_lags(&self) -> bool {
        self.panzoom_view_lags()
    }
    /// #211 kittest: the undo-history depth — the Pan & Zoom contract
    /// is that its pan/zoom writes are view-only and never land here.
    #[doc(hidden)]
    pub fn debug_undo_len(&self) -> usize {
        self.ed
            .as_ref()
            .map(|e| e.history.undo_labels().len())
            .unwrap_or(0)
    }
    /// kittest: the open in-place editor session as (page, shape)
    /// (#22).
    #[doc(hidden)]
    /// #267: the open editor's caret (kittest debugging).
    #[doc(hidden)]
    pub fn debug_text_edit_caret(&self) -> Option<usize> {
        self.text_edit.as_ref().map(|s| s.caret)
    }

    pub fn debug_text_edit(&self) -> Option<(i64, i64)> {
        self.text_edit.as_ref().map(|s| (s.page, s.shape))
    }
    /// kittest (#111 S4 review): open the in-place editor on a shape
    /// with a planted UNCOMMITTED draft — the session state the
    /// draft-leak regression drives, without the pointer choreography.
    #[doc(hidden)]
    pub fn debug_begin_text_edit_for_test(&mut self, shape: i64, draft: &str) {
        self.begin_text_edit(shape, draft.to_string());
    }
    /// kittest (#648): end the in-place editor through the real exit
    /// path — a planted session is abandoned (`false`) or committed
    /// (`true`) exactly as the gestures route it, so a test never
    /// leans on two consecutive begins (the second now commits the
    /// first — the #648 contract).
    #[doc(hidden)]
    pub fn debug_end_text_edit_for_test(&mut self, commit: bool) {
        self.end_text_edit(commit);
    }
    /// kittest: the screen rect the editor overlay covers — the
    /// shape's text block mapped through the live view (#22).
    #[doc(hidden)]
    pub fn debug_text_edit_rect(&self) -> Option<Rect> {
        let sess = self.text_edit.as_ref()?;
        let ed = self.ed.as_ref()?;
        let page = ed.doc.pages.iter().find(|p| p.id == sess.page)?;
        let (x, y, w, h) = dc::svg::text_block_page_rect(&ed.doc, page, sess.shape)?;
        let geom = self.page_geom();
        let tl = canvas::page_to_screen(x, y + h, &self.view, &geom);
        let br = canvas::page_to_screen(x + w, y, &self.view, &geom);
        Some(Rect::from_two_pos(tl, br))
    }
    #[doc(hidden)]
    /// kittest: multi-selection size (#26).
    #[doc(hidden)]
    pub fn debug_sel_set_len(&self) -> usize {
        self.sel_set.len()
    }

    /// kittest (#177): the last painted connection-point overlay —
    /// reveal points, glue-target highlight, and the selected
    /// connector's glued sites, all page inches y-up.
    #[doc(hidden)]
    pub fn debug_conn_fx(&self) -> crate::connectors::ConnPointFx {
        self.conn_fx_last.clone()
    }

    /// #109 tests: the live snap & glue toggles.
    pub fn debug_snap_settings(&self) -> crate::snap::SnapSettings {
        self.snap
    }

    /// #109 tests: the document's persisted DocumentSettings values.
    pub fn debug_doc_snap_glue(&self) -> Option<vsdx::model::DocSnapGlue> {
        self.ed.as_ref().and_then(|e| e.doc.doc_snap_glue())
    }

    /// #109 tests: a shape's page rect (inches, y-up, bottom-left
    /// origin) — the snap engine's own frame.
    pub fn debug_shape_page_rect(&self, shape_id: i64) -> Option<(f64, f64, f64, f64)> {
        let ed = self.ed.as_ref()?;
        let page_id = self.page_id()?;
        let page = ed.doc.pages.iter().find(|p| p.id == page_id)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, shape_id)?;
        self.shape_rect(&ed.doc, page_id, sh)
    }

    /// #109 tests: how many dynamic-grid hints the current frame
    /// holds (nonzero only mid-drag).
    pub fn debug_snap_hint_count(&self) -> usize {
        self.snap_live.len()
    }
    /// kittest (#168 diagnosis): the live dynamic-grid hints.
    #[doc(hidden)]
    pub fn debug_snap_hints_for_test(&self) -> Vec<crate::snap::Hint> {
        self.snap_live.clone()
    }

    /// #109 tests: replace the live snap settings in memory (drag
    /// tests that verify pure translation semantics turn snapping
    /// off; the document copy is untouched).
    pub fn debug_set_snap_for_test(&mut self, s: crate::snap::SnapSettings) {
        self.snap = s;
    }

    /// #113 tests: the page's guides — (id, kind name, x, y), page
    /// inches y-up (x = the line for vertical, y for horizontal,
    /// both for points).
    pub fn debug_guides(&self) -> Vec<(i64, &'static str, f64, f64)> {
        self.page_guides()
            .iter()
            .map(|g| {
                let kind = match g.kind {
                    crate::guides::GuideKind::Vertical => "vertical",
                    crate::guides::GuideKind::Horizontal => "horizontal",
                    crate::guides::GuideKind::Point => "point",
                };
                (g.id, kind, g.x, g.y)
            })
            .collect()
    }

    /// #108 tests: the page's Connect records as (from, from_cell,
    /// from_part, to, to_cell, to_part).
    pub fn debug_connects(&self) -> Vec<(i64, String, i64, i64, String, i64)> {
        let Some(page_id) = self.page_id() else {
            return Vec::new();
        };
        let Some(ed) = self.ed.as_ref() else {
            return Vec::new();
        };
        ed.doc
            .pages
            .iter()
            .find(|p| p.id == page_id)
            .map(|p| {
                p.connects()
                    .list
                    .iter()
                    .map(|c| {
                        (
                            c.from_sheet,
                            c.from_cell.clone(),
                            c.from_part,
                            c.to_sheet,
                            c.to_cell.clone(),
                            c.to_part,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// #108 tests: one geometry row cell of a shape.
    pub fn debug_row_cell(
        &self,
        page: i64,
        shape: i64,
        sec_ix: i64,
        row_ix: i64,
        cell: &str,
    ) -> Option<f64> {
        let ed = self.ed.as_ref()?;
        let page = ed.doc.pages.iter().find(|p| p.id == page)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, shape)?;
        sh.sheet
            .sections_named("Geometry")
            .into_iter()
            .find(|s| s.ix == sec_ix)?
            .rows
            .iter()
            .find(|r| r.ix == row_ix)?
            .cell(cell)
            .and_then(|c| c.numeric())
    }

    /// #202 tests: one geometry-row cell's FORMULA (the control-drag
    /// customizes it away).
    #[doc(hidden)]
    pub fn debug_row_cell_formula(
        &self,
        page: i64,
        shape: i64,
        sec_ix: i64,
        row_ix: i64,
        cell: &str,
    ) -> Option<String> {
        let ed = self.ed.as_ref()?;
        let page = ed.doc.pages.iter().find(|p| p.id == page)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, shape)?;
        sh.sheet
            .sections_named("Geometry")
            .into_iter()
            .find(|s| s.ix == sec_ix)?
            .rows
            .iter()
            .find(|r| r.ix == row_ix)?
            .cell(cell)
            .and_then(|c| c.f.clone())
    }

    /// #108 tests: the active mouse tool.
    pub fn debug_tool(&self) -> Tool {
        self.tool
    }

    /// #108 tests: the shape's LOCAL Connection-section rows as
    /// (row ix, X, Y) — empty until a point is materialized onto the
    /// instance.
    pub fn debug_conn_rows(&self, page: i64, shape: i64) -> Vec<(i64, f64, f64)> {
        let Some(ed) = self.ed.as_ref() else {
            return Vec::new();
        };
        let Some(page) = ed.doc.pages.iter().find(|p| p.id == page) else {
            return Vec::new();
        };
        let Some(sh) = vsdx::model::find_shape_by_id(&page.shapes, shape) else {
            return Vec::new();
        };
        sh.sheet
            .sections_named("Connection")
            .into_iter()
            .flat_map(|sec| {
                sec.rows.iter().map(|r| {
                    (
                        r.ix,
                        r.cell("X").and_then(|c| c.numeric()).unwrap_or(0.0),
                        r.cell("Y").and_then(|c| c.numeric()).unwrap_or(0.0),
                    )
                })
            })
            .collect()
    }

    /// #108 tests: the Connection Point tool's selection.
    pub fn debug_connpt_sel(&self) -> Option<(i64, i64)> {
        self.connpt_sel
    }

    /// #108 tests: the line-jump hops painted on the last frame.
    pub fn debug_jump_count(&self) -> usize {
        self.jumps_last
    }

    /// #113 tests: the last copy-as-picture payload as text (the SVG
    /// vector flavor); None for the PNG flavor.
    pub fn debug_last_picture_text(&self) -> Option<String> {
        self.last_picture
            .as_ref()
            .and_then(|b| String::from_utf8(b.clone()).ok())
            .filter(|t| t.starts_with("<svg"))
    }

    /// #113 tests: whether the page carries the background mark.
    pub fn debug_page_is_bg(&self, page: i64) -> bool {
        self.is_background_page(page)
    }

    /// #156 tests: a shape's effective User-row value by name.
    pub fn debug_user_row(&self, page: i64, shape: i64, row: &str) -> Option<String> {
        let ed = self.ed.as_ref()?;
        let page = ed.doc.pages.iter().find(|p| p.id == page)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, shape)?;
        let chain = shape_chain(&ed.doc, page.id, shape).ok()?;
        // #191: chain-aware — master-root rows resolve too.
        ed.doc
            .effective_user_row(sh, &chain, row)?
            .cell("Value")
            .and_then(|c| c.v.clone())
    }

    /// #156 tests: whether the Container Tools contextual tab is up.
    pub fn debug_tab_is_container_tools(&self) -> bool {
        self.tab == Tab::ContainerTools
    }

    /// #190/#192 tests: whether any ShapeSheet window is open.
    pub fn debug_shapesheet_open(&self) -> bool {
        !self.shapesheets.is_empty()
    }

    /// #192 tests: the open shape sheets' ids, in open order.
    pub fn debug_shapesheets(&self) -> Vec<i64> {
        self.shapesheets
            .iter()
            .filter_map(|t| match t {
                crate::shapesheet::SheetTarget::Shape(id) => Some(*id),
                _ => None,
            })
            .collect()
    }

    /// #272 tests: every open ShapeSheet window's target, in open order.
    pub fn debug_sheet_targets(&self) -> Vec<crate::shapesheet::SheetTarget> {
        self.shapesheets.clone()
    }

    /// #157 tests: a geometry row's type.
    pub fn debug_geo_row_type_for_test(&self, shape: i64, row_ix: i64) -> Option<String> {
        let ed = self.ed()?;
        let page = ed.doc.pages.get(self.page_idx)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, shape)?;
        sh.sheet
            .sections_named("Geometry")
            .first()?
            .rows
            .iter()
            .find(|r| r.ix == row_ix)?
            .t
            .clone()
    }

    /// #157 tests: replace one of the shape's OWN geometry rows (the
    /// section must exist) — sets the row type and cell values.
    pub fn debug_set_geo_row_for_test(
        &mut self,
        page: i64,
        shape: i64,
        sec_ix: i64,
        row_ix: i64,
        t: &str,
        cells: &[(&str, f64)],
    ) {
        let Some(ed) = self.ed.as_mut() else { return };
        let Some(page) = ed.doc.pages.iter_mut().find(|p| p.id == page) else {
            return;
        };
        let Some(sh) = vsdx::model::find_shape_by_id_mut(&mut page.shapes, shape) else {
            return;
        };
        let mut row_cells: Vec<(String, vsdx::Cell)> = vec![
            ("X".into(), vsdx::Cell::value("0.5")),
            ("Y".into(), vsdx::Cell::value("0.5")),
        ];
        for (n, v) in cells {
            row_cells.retain(|(k, _)| k != n);
            row_cells.push((n.to_string(), vsdx::Cell::value(format!("{v:.6}"))));
        }
        let mut hit = false;
        for sec in sh.sheet.children.iter_mut() {
            if let vsdx::model::SheetChild::Section(sec) = sec {
                if sec.name == "Geometry" && sec.ix == sec_ix {
                    match sec.rows.iter_mut().find(|r| r.ix == row_ix) {
                        Some(row) => {
                            row.t = Some(t.to_string());
                            row.cells
                                .retain(|(n, _)| !cells.iter().any(|(c, _)| c == n));
                            for (n, v) in cells {
                                row.cells
                                    .push((n.to_string(), vsdx::Cell::value(format!("{v:.6}"))));
                            }
                        }
                        None => {
                            // The section exists, the row does not —
                            // append it.
                            sec.rows.push(vsdx::model::Row {
                                ix: row_ix,
                                t: Some(t.to_string()),
                                cells: row_cells,
                                ..vsdx::model::Row::default()
                            });
                        }
                    }
                    hit = true;
                    break;
                }
            }
        }
        if !hit {
            // Materialize the section (a master-based shape has none
            // locally): a MoveTo at the origin + the requested row.
            let mut row = vsdx::model::Row {
                ix: row_ix,
                t: Some(t.to_string()),
                ..vsdx::model::Row::default()
            };
            let mut all: Vec<(String, vsdx::Cell)> = vec![
                ("X".into(), vsdx::Cell::value("0.5")),
                ("Y".into(), vsdx::Cell::value("0.5")),
            ];
            for (n, v) in cells {
                all.retain(|(k, _)| k != n);
                all.push((n.to_string(), vsdx::Cell::value(format!("{v:.6}"))));
            }
            row.cells = all;
            sh.sheet
                .children
                .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
                    name: "Geometry".into(),
                    ix: sec_ix,
                    rows: vec![
                        vsdx::model::Row {
                            ix: 1,
                            t: Some("MoveTo".into()),
                            cells: vec![
                                ("X".into(), vsdx::Cell::value("0")),
                                ("Y".into(), vsdx::Cell::value("0")),
                            ],
                            ..vsdx::model::Row::default()
                        },
                        row,
                    ],
                    ..vsdx::model::Section::default()
                }));
        }
        // The write bypasses the command layer: bump the version like
        // every edit does, so the version-keyed caches (the jump
        // overlay, #389) recompute (CodeRabbit on PR #391).
        self.version += 1;
    }

    /// #113 tests: the page ids in order.
    pub fn debug_page_ids(&self) -> Vec<i64> {
        self.ed()
            .map(|e| e.doc.pages.iter().map(|p| p.id).collect())
            .unwrap_or_default()
    }

    /// #113 tests: the last copy-as-picture PNG's byte length.
    pub fn debug_last_picture_len(&self) -> Option<usize> {
        self.last_picture.as_ref().map(|v| v.len())
    }

    /// #113 tests: insert a picture from bytes (the kittest path —
    /// no native dialog).
    pub fn debug_insert_picture_bytes(&mut self, bytes: &[u8]) {
        self.insert_picture_bytes(bytes);
    }

    /// #113 tests: the current page's background assignment.
    pub fn debug_back_page(&self) -> Option<i64> {
        self.page_id().and_then(|p| self.back_page_of(p))
    }

    /// #113 tests: assign the current page's background (kittest
    /// path — no dialog).
    pub fn debug_set_back_page(&mut self, bg: Option<i64>) {
        self.set_back_page(bg);
    }

    /// #113 tests: add a fresh page and return its id.
    pub fn debug_add_page(&mut self) -> i64 {
        let page_id = self.page_id().unwrap_or(0);
        let _ = page_id;
        // The AddPage command through the normal path.
        let ed = self.ed.as_ref().expect("doc");
        let id = ed.doc.pages.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        self.apply(dc_core::commands::AddPage::new(format!("Page-{}", id)));
        id
    }

    /// #113 tests: the document's runtime media parts.
    pub fn debug_media_parts(&self) -> Vec<String> {
        self.ed
            .as_ref()
            .map(|e| e.doc.extra_media.iter().map(|m| m.part.clone()).collect())
            .unwrap_or_default()
    }

    /// #113 tests: the page's current size in inches.
    pub fn debug_page_size(&self) -> (f64, f64) {
        let g = self.page_geom();
        (g.w_in, g.h_in)
    }

    /// #113 tests: a cell's formula (the `F` attribute) on a shape.
    pub fn debug_cell_formula(&self, page: i64, shape: i64, cell: &str) -> Option<String> {
        let ed = self.ed.as_ref()?;
        let page = ed.doc.pages.iter().find(|p| p.id == page)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, shape)?;
        sh.sheet.cell(cell).and_then(|c| c.f.clone())
    }
    /// #115 phase 2: the Find dialog's "Found in:" location — the
    /// page and shape display names of the last Find Next.
    #[doc(hidden)]
    pub fn debug_find_found_in(&self) -> Option<(String, String)> {
        match &self.find.status {
            crate::find_dlg::FindStatus::Found { page, shape } => {
                Some((page.clone(), shape.clone()))
            }
            _ => None,
        }
    }

    /// #115 phase 2: the Find dialog reported no match for the query.
    #[doc(hidden)]
    pub fn debug_find_not_found(&self) -> bool {
        matches!(self.find.status, crate::find_dlg::FindStatus::NotFound)
    }

    pub fn debug_sel(&self) -> Option<(i64, i64)> {
        self.sel
    }
    /// #453 tests: run one ribbon command through the app's own
    /// dispatch — the same route a live ribbon button's click takes.
    #[doc(hidden)]
    pub fn debug_dispatch_for_test(&mut self, a: crate::ribbon::Action) {
        self.dispatch(a);
    }
    /// #454 C15 tests: select one shape on the current page — the
    /// shell goldens' selection, so the enabled colour buttons carry
    /// their carets and current-value bars.
    #[doc(hidden)]
    pub fn debug_select_shape_for_test(&mut self, shape: i64) {
        let Some(page) = self.page_id() else {
            return;
        };
        self.sel = Some((page, shape));
        self.sel_set = vec![(page, shape)];
    }
    /// #454 C9 tests: open the More Colors… picker against a target —
    /// the route the palette's More Colors… row takes (C10's wiring;
    /// until then the tests open it here).
    #[doc(hidden)]
    pub fn debug_open_more_colors_for_test(&mut self, page: i64, shape: i64) {
        let _ = (page, shape);
        self.more_colors = Some(crate::app::colordrop::MoreColorsSession {
            target: ColorTarget::Fill,
            draft: [255, 255, 255],
            // The entry starts EMPTY: the draft shows in the picker,
            // and typing a hex is the deliberate act (a garbage tail
            // from a pre-filled field commits nothing).
            hex: String::new(),
        });
    }
    /// #453 tests: the shape's OWN first-row cell of a Character /
    /// Paragraph section (row 0), as the committed string — `None`
    /// when the row or cell is not on the shape's sheet.
    #[doc(hidden)]
    pub fn debug_textfmt_row_cell(
        &self,
        page: i64,
        shape: i64,
        section: &str,
        cell: &str,
    ) -> Option<String> {
        let ed = self.ed.as_ref()?;
        let page = ed.doc.pages.iter().find(|p| p.id == page)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, shape)?;
        sh.sheet
            .sections_named(section)
            .into_iter()
            .next()?
            .rows
            .first()?
            .cell(cell)
            .and_then(|c| c.v.clone())
    }
    /// The open group-edit stack, outermost first (#78).
    #[doc(hidden)]
    pub fn debug_group_edit(&self) -> Vec<i64> {
        self.group_edit.clone()
    }
    #[doc(hidden)]
    pub fn debug_sel_set(&self) -> Vec<(i64, i64)> {
        self.sel_set.clone()
    }
    /// #414: a landed layer texture's pixel dimensions — the HiDPI
    /// density probe (a 2× device scale must double them).
    #[doc(hidden)]
    pub fn debug_layer_tex_size_for_test(&self, id: i64) -> Option<[usize; 2]> {
        self.layers.tex_size_for_test(id)
    }
    /// Selection rect in SCREEN coords (for corner-handle tests).
    #[doc(hidden)]
    pub fn debug_sel_br_corner(&self) -> Option<egui::Pos2> {
        let r = self.sel_page_rect()?;
        let ppi = self.view.px_per_in();
        Some(egui::pos2(
            self.view.pan.x + r.right() * ppi,
            self.view.pan.y + r.bottom() * ppi,
        ))
    }
    #[doc(hidden)]
    pub fn debug_sel_width(&self) -> f64 {
        self.sel_page_rect()
            .map(|r| r.width() as f64)
            .unwrap_or(0.0)
    }
    #[doc(hidden)]
    pub fn debug_sel_height(&self) -> f64 {
        self.sel_page_rect()
            .map(|r| r.height() as f64)
            .unwrap_or(0.0)
    }
    #[doc(hidden)]
    pub fn debug_sel_tl_corner(&self) -> Option<egui::Pos2> {
        let r = self.sel_page_rect()?;
        let ppi = self.view.px_per_in();
        Some(egui::pos2(
            self.view.pan.x + r.left() * ppi,
            self.view.pan.y + r.top() * ppi,
        ))
    }
    /// One shape's bbox in SCREEN coords (context-menu placement tests).
    #[doc(hidden)]
    pub fn debug_shape_screen_rect(&self, shape_id: i64) -> Option<egui::Rect> {
        self.shape_screen_rect(shape_id)
    }
    /// The AutoConnect arrow the pointer hovered last frame, if any
    /// (#186: the Quick Shapes popup's trigger).
    #[doc(hidden)]
    pub fn debug_arrow_hover(&self) -> Option<((f64, f64), egui::Pos2)> {
        self.arrow_hover_at
    }
    /// The ACTIVE AutoAdd popup state (#186 review: lifetime tests).
    #[doc(hidden)]
    pub fn debug_autoadd_open(&self) -> Option<((f64, f64), egui::Pos2)> {
        self.autoadd_open
    }
    /// The AutoAdd popup's last rendered rect (#186 review).
    #[doc(hidden)]
    pub fn debug_autoadd_rect(&self) -> Option<egui::Rect> {
        self.autoadd_rect
    }
    /// Context-menu rect from the last frame; None while closed
    /// (placement tests, issue #49).
    #[doc(hidden)]
    pub fn debug_ctx_menu_rect(&self) -> Option<egui::Rect> {
        self.ctx_menu_rect
    }
    #[doc(hidden)]
    pub fn debug_armed(&self) -> Option<MasterKey> {
        self.stencil.armed
    }
    /// kittest (#63): open a stencil file into the pane exactly like
    /// the "Open Existing Stencil…" flow (minus the native dialog).
    #[doc(hidden)]
    pub fn open_stencil_for_test(&mut self, path: &std::path::Path) {
        self.open_stencil(path.to_path_buf());
    }
    /// kittest (#83): File→Open through the real dialog-worker seam —
    /// the next dialog resolves with `path` instead of opening rfd.
    #[doc(hidden)]
    pub fn open_file_for_test(&mut self, path: std::path::PathBuf) {
        self.dialog_preset_for_test = Some(Some(path));
        self.do_open();
    }
    /// kittest (#63): open-stencil entry titles + expansion, pane order.
    #[doc(hidden)]
    pub fn debug_stencil_entries(&self) -> Vec<(String, bool)> {
        self.stencils
            .iter()
            .map(|(_, st)| (st.title.clone(), st.expanded))
            .collect()
    }
    /// kittest (#86): set the pane's search box (the results-view
    /// filter) without driving the text edit widget.
    #[doc(hidden)]
    pub fn set_search_for_test(&mut self, q: &str) {
        self.stencil.search = q.to_string();
    }
    /// kittest (#88): scroll the stencil pane back to its top next
    /// frame (a just-opened stencil's reveal may have scrolled the
    /// Quick Shapes cells out of the viewport).
    #[doc(hidden)]
    pub fn scroll_pane_to_top_for_test(&mut self) {
        self.stencil.scroll_fix = Some(0.0);
    }
    /// kittest (#88): the Quick Shapes header rect from the last
    /// layout.
    #[doc(hidden)]
    pub fn debug_quick_rect_for_test(&self) -> Option<egui::Rect> {
        self.stencil.quick_rect
    }
    /// kittest (#88): the search box rect from the last layout.
    #[doc(hidden)]
    pub fn debug_search_rect_for_test(&self) -> Option<egui::Rect> {
        self.stencil.search_rect
    }
    /// kittest (#102): reveal the document-stencil entry for this
    /// session (masters outside Quick Shapes' head set — e.g. the 1D
    /// Line — are only listed there).
    #[doc(hidden)]
    pub fn show_doc_stencil_for_test(&mut self) {
        self.stencil.doc_stencil_visible = true;
    }
    /// kittest (#86): the pane entries currently VISIBLE (headers
    /// rendered this frame) — a search hides zero-match entries.
    #[doc(hidden)]
    pub fn debug_visible_entry_ids(&self) -> Vec<crate::stencil::StencilId> {
        self.stencil.entry_rects.iter().map(|(id, _)| *id).collect()
    }
    /// kittest (#84): the edited document's masters (id, NameU).
    #[doc(hidden)]
    pub fn debug_doc_masters(&self) -> Vec<(i64, String)> {
        self.ed
            .as_ref()
            .map(|ed| {
                ed.doc
                    .masters
                    .iter()
                    .map(|m| (m.id, m.name_u.clone().unwrap_or_default()))
                    .collect()
            })
            .unwrap_or_default()
    }
    /// kittest (#85): the landed thumbnail texture for one pane cell.
    #[doc(hidden)]
    pub fn debug_thumb_id_for_test(
        &self,
        stencil: StencilId,
        master: i64,
    ) -> Option<egui::TextureId> {
        let serial = match stencil {
            StencilId::Document => crate::stencil::DOC_SERIAL,
            StencilId::Open(ix) => self.stencils.get(ix).map(|s| s.serial())?,
        };
        self.stencil.thumb_id(serial, master)
    }
    /// kittest (#63): stencil list entry header rects, document entry
    /// first.
    #[doc(hidden)]
    pub fn debug_stencil_entry_rects(&self) -> Vec<(StencilId, egui::Rect)> {
        self.stencil.entry_rects.clone()
    }
    #[doc(hidden)]
    pub fn debug_carry(&self) -> Option<MasterKey> {
        self.stencil.carry
    }
    /// MRU entries, most recent first (recent-files tests).
    #[doc(hidden)]
    pub fn debug_recent(&self) -> &[PathBuf] {
        self.recent.entries()
    }
    /// Adopt an MRU verbatim, never persisted (kittest snapshot of the
    /// populated Recent panes).
    #[doc(hidden)]
    pub fn set_recent_for_test(&mut self, files: Vec<PathBuf>) {
        self.recent.set_entries_for_test(files);
    }
    /// kittest: pin the displayed document path so the backstage Info
    /// page renders a fixed Location instead of the test's random
    /// tempdir (goldens must be identical on every OS/runner).
    #[doc(hidden)]
    pub fn set_path_for_test(&mut self, path: PathBuf) {
        self.path = path;
    }
    /// kittest: enter the backstage exactly like the File tab does —
    /// the #55 landing rule included (Info with a document, Recent
    /// without one).
    #[doc(hidden)]
    pub fn open_backstage_for_test(&mut self) {
        self.backstage = true;
        self.backstage_page = if self.ed.is_some() {
            BackPage::Info
        } else {
            BackPage::Recent
        };
        self.export_pane.reset_for(&self.path);
    }
    /// kittest: jump straight to one backstage page ("info" | "recent"
    /// | "new" | "print" | "share" | "export").
    #[doc(hidden)]
    pub fn set_backstage_page_for_test(&mut self, name: &str) {
        if let Some(p) = BackPage::from_test_name(name) {
            self.backstage_page = p;
        }
    }
    /// kittest (#111): point the template gallery at `dir` — the
    /// templates-dir override that keeps gallery tests off the user's
    /// real My Shapes (the `stencil_disk` rule). `None` restores the
    /// production resolution.
    #[doc(hidden)]
    pub fn set_templates_dir_for_test(&mut self, dir: Option<PathBuf>) {
        self.tpl.dir_for_test = dir;
    }
    /// kittest (#111): the gallery's active category filter (`None` =
    /// all categories).
    #[doc(hidden)]
    pub fn debug_tpl_filter(&self) -> Option<&'static str> {
        self.tpl.filter.map(|c| match c {
            crate::templates::Category::General => "general",
            crate::templates::Category::Flowcharts => "flowcharts",
            crate::templates::Category::Networks => "networks",
            crate::templates::Category::FloorPlans => "floor-plans",
            crate::templates::Category::SoftwareDatabase => "software-database",
            crate::templates::Category::Azure => "azure",
            crate::templates::Category::Aws => "aws",
            crate::templates::Category::Schedules => "schedules",
            crate::templates::Category::Business => "business",
            crate::templates::Category::Engineering => "engineering",
        })
    }
    /// kittest (#111): whether a download is in flight.
    #[doc(hidden)]
    pub fn debug_tpl_downloading(&self) -> bool {
        self.tpl.download.is_some()
    }
    /// kittest (#111): install a synthetic in-flight download (the
    /// networked flight itself is untestable) and hand back its
    /// sender — the test completes the flight when it chooses.
    #[doc(hidden)]
    pub fn debug_set_tpl_download_for_test(
        &mut self,
        name: &str,
        path: std::path::PathBuf,
    ) -> std::sync::mpsc::Sender<Result<(), String>> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.tpl.download = Some(super::tpl::TplDownload {
            name: name.to_string(),
            path,
            rx,
            superseded: false,
        });
        tx
    }
    /// kittest (#111): whether the gallery has a landed preview for
    /// the file at `path` (the sync seam makes the parse land inline).
    #[doc(hidden)]
    pub fn debug_tpl_preview_ready(&self, path: &std::path::Path) -> bool {
        self.tpl
            .previews
            .get(&path.display().to_string())
            .is_some_and(|p| p.svg.is_some())
    }
    /// kittest (#111): whether a document load (open or New-from-
    /// template) is in flight — the pump-until-landed deadline loop.
    #[doc(hidden)]
    pub fn debug_tpl_loading_for_test(&self) -> bool {
        self.loading.is_some() || self.rendering.is_some()
    }
    /// kittest (#111 review): install a synthetic in-flight
    /// New-from-template load (the async window is untestable under
    /// the sync seam) and hand back its sender — holding it keeps the
    /// "worker" alive; the test never sends.
    #[doc(hidden)]
    pub fn debug_set_tpl_newflight_for_test(
        &mut self,
        name: &str,
    ) -> std::sync::mpsc::Sender<(
        Result<vsdx::Document, String>,
        Vec<vsdx::validate::AppliedRepair>,
    )> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.loading = Some(super::InflightLoad {
            path: std::path::PathBuf::from(name),
            started: web_time::Instant::now(),
            rx,
            result: None,
            repairs: Vec::new(),
            new_name: Some(name.to_string()),
        });
        tx
    }
    /// kittest (#111 review): install a ready New-from-template flight
    /// whose minimum scrim duration has already elapsed, so it lands on
    /// the very next frame unless deferred by a prompt or Save As picker.
    #[doc(hidden)]
    pub fn debug_set_tpl_newflight_ready_for_test(&mut self, name: &str, doc: vsdx::Document) {
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = tx.send((Ok(doc), Vec::new()));
        self.loading = Some(super::InflightLoad {
            path: std::path::PathBuf::from(name),
            started: web_time::Instant::now()
                .checked_sub(std::time::Duration::from_secs(5))
                .unwrap_or_else(web_time::Instant::now),
            rx,
            result: None,
            repairs: Vec::new(),
            new_name: Some(name.to_string()),
        });
    }
    /// kittest (#111 review): install a synthetic ordinary File → Open
    /// flight (`new_name: None`) to verify the Open modal guard stays
    /// intact against Backstage starter clicks.
    #[doc(hidden)]
    pub fn debug_set_open_flight_for_test(
        &mut self,
        path: std::path::PathBuf,
    ) -> std::sync::mpsc::Sender<(
        Result<vsdx::Document, String>,
        Vec<vsdx::validate::AppliedRepair>,
    )> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.loading = Some(super::InflightLoad {
            path,
            started: web_time::Instant::now(),
            rx,
            result: None,
            repairs: Vec::new(),
            new_name: None,
        });
        tx
    }
    /// kittest (#111 review): install an in-flight native Save As picker
    /// and return a synchronous resolver so a test can hold the picker
    /// open across frames while another load is ready, then deliver a
    /// chosen path (or `None` to cancel).
    #[doc(hidden)]
    pub fn debug_set_save_as_dialog_for_test(&mut self) -> impl FnOnce(Option<std::path::PathBuf>) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.dialog = Some(super::PendingDialog::SaveAs(rx));
        move |picked| {
            let _ = tx.send(picked.map(crate::platform::Picked::Path));
        }
    }
    /// kittest (#111 review): trigger File → New (`do_new`), identical
    /// to pressing Ctrl+N.
    #[doc(hidden)]
    pub fn debug_do_new_for_test(&mut self) {
        self.do_new();
    }
    /// kittest (#558 review): arm a Window-menu activation of inactive
    /// document `ix` (exactly what the menu's click does) and run one
    /// frame so the post-strip `pending_activate` dispatch consumes it.
    #[doc(hidden)]
    pub fn debug_activate_doc_for_test(&mut self, ix: usize) {
        self.pending_activate = Some(ix);
    }
    /// kittest (#558 review): how many INACTIVE documents are stashed
    /// (the Window menu's other rows).
    #[doc(hidden)]
    pub fn debug_inactive_doc_count(&self) -> usize {
        self.docs.len()
    }
    /// kittest (#111 review): toggle a shape's ShapeSheet window open.
    #[doc(hidden)]
    pub fn debug_toggle_shapesheet_for_test(&mut self, shape: i64) {
        self.toggle_shapesheet(crate::shapesheet::SheetTarget::Shape(shape));
    }
    /// kittest (#111 S4): whether the gallery has a landed preview
    /// for the built-in starter `name` (the embedded bytes parse
    /// inline under the sync seam).
    #[doc(hidden)]
    pub fn debug_tpl_starter_preview_ready(&self, name: &str) -> bool {
        self.tpl
            .previews
            .get(&format!("starter:{name}"))
            .is_some_and(|p| p.svg.is_some())
    }
    /// kittest (#111): set the backstage New page's search query (the
    /// TextEdit has no queryable label to type into).
    #[doc(hidden)]
    pub fn set_backstage_search_for_test(&mut self, q: String) {
        self.backstage_search = q;
    }
    /// kittest: open the Options dialog exactly like the rail's
    /// Options entry does (#268).
    #[doc(hidden)]
    pub fn open_options_for_test(&mut self) {
        self.open_options_dialog();
    }
    /// kittest: jump straight to one Options page ("general" | "save"
    /// | "language") — a no-op while the dialog is closed (#268).
    #[doc(hidden)]
    pub fn set_options_page_for_test(&mut self, name: &str) {
        if let Some(d) = self.options_draft.as_mut() {
            if let Some(p) = crate::options::Page::from_test_name(name) {
                d.page = p;
            }
        }
    }
    /// kittest: whether the Options dialog is showing (#268).
    #[doc(hidden)]
    pub fn debug_options_open(&self) -> bool {
        self.options_open
    }
    /// kittest: the live options store (#268 round-trip asserts).
    #[doc(hidden)]
    pub fn debug_options(&self) -> &crate::options::Options {
        &self.options_store
    }
    /// kittest: whether the File backstage is showing.
    #[doc(hidden)]
    pub fn debug_backstage(&self) -> bool {
        self.backstage
    }
    /// Current canvas zoom (fit-mode interaction tests).
    #[doc(hidden)]
    pub fn debug_zoom(&self) -> f32 {
        self.view.zoom
    }
    /// kittest: a manual zoom (#62's second ruler density) — leaves fit
    /// mode like the real control so the zoom actually applies.
    #[doc(hidden)]
    pub fn set_zoom_for_test(&mut self, z: f32) {
        self.view.zoom = z.clamp(0.1, 8.0);
        self.view.fit_mode = false;
        self.view.fit_pending = false;
    }

    /// #237: the view's (zoom, pan) for zoom-behavior assertions.
    /// #283: jump the view's vertical pan to the page's top (true) or
    /// bottom edge — Ctrl+Home/End. The horizontal pan is untouched
    /// (Visio's jump is vertical); the per-frame extent clamp in the
    /// canvas bounds it, and this pre-computes the same range so the
    /// jump lands exactly on the paper edge.
    pub(super) fn jump_view_vertical(&mut self, top: bool) {
        let geom = self.page_geom();
        let (origin, content) = canvas::content_area(self.canvas_rect, self.view.show_rulers);
        // The jump targets the PAPER edges literally (PR #284 review
        // round 5): the extent range bounds are the manual-pan
        // room (half-viewport around the fit center when pinned), and
        // riding them hid half the page on fitted drawings. The
        // per-frame extent clamp still validates the result.
        let page_px = geom.h_in as f32 * self.view.px_per_in();
        self.view.pan.y = if top {
            origin.y
        } else {
            origin.y + content.y - page_px
        };
        self.view.fit_mode = false;
    }

    pub fn debug_view_for_test(&self) -> (f32, f32, f32) {
        (self.view.zoom, self.view.pan.x, self.view.pan.y)
    }

    /// #224: arm/clear the splash moment directly (the kittest path —
    /// `App::new`'s production splash is ctor-bound).
    #[doc(hidden)]
    pub fn debug_splash_for_test(&mut self, started: Option<web_time::Instant>) {
        self.splash = started;
    }

    /// #224: whether the splash overlay is up.
    #[doc(hidden)]
    pub fn debug_splash_active_for_test(&self) -> bool {
        self.splash.is_some()
    }

    /// #224: whether a file open is in flight (the worker parse).
    #[doc(hidden)]
    pub fn debug_loading_for_test(&self) -> bool {
        self.loading.is_some()
    }

    /// #32 W2.8: whether the External Data window is open.
    #[doc(hidden)]
    pub fn debug_external_data_open_for_test(&self) -> bool {
        self.external_data_open
    }
    /// kittest (#32 W2.8): the External Data window's last report
    /// line, and its current (►) row by RowID.
    #[doc(hidden)]
    pub fn debug_external_data_note_for_test(&self) -> String {
        self.external_data_note.clone()
    }
    #[doc(hidden)]
    pub fn debug_external_data_row_for_test(&self) -> Option<i64> {
        self.external_data_row
    }
    /// kittest (#32 W2.8): whether a refresh's source reads are in
    /// the air — the flight polls each frame until they land, so a
    /// test waits this out before it reads the report.
    #[doc(hidden)]
    pub fn debug_data_refresh_for_test(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.data_refresh.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }
    /// kittest (#604 W2.9a): whether a Quick Import's read is in the
    /// air — same wait discipline as the refresh flight's.
    #[doc(hidden)]
    pub fn debug_quick_import_for_test(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.quick_import.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
        }
    }
    /// kittest (#604 W2.9b): the link dialog's match field draft.
    #[doc(hidden)]
    pub fn debug_link_data_field_for_test(&self) -> Option<String> {
        self.link_data.as_ref().map(|d| d.field.clone())
    }
    /// kittest (#604 W2.9b): the open document's `RowMap` binding
    /// count across every recordset — what a link batch lands and an
    /// undo removes.
    #[doc(hidden)]
    pub fn debug_row_maps_for_test(&self) -> usize {
        self.ed
            .as_ref()
            .and_then(|ed| ed.doc.data_parts.as_ref())
            .map(|parts| parts.recordsets.iter().map(|rs| rs.row_maps.len()).sum())
            .unwrap_or(0)
    }
    /// kittest (#604 W2.9a): the open document's data recordsets as
    /// (ID, name) pairs in ID order — what an import lands and an
    /// undo removes.
    #[doc(hidden)]
    pub fn debug_data_recordsets_for_test(&self) -> Vec<(i64, String)> {
        self.ed
            .as_ref()
            .and_then(|ed| ed.doc.data_parts.as_ref())
            .map(|parts| {
                parts
                    .recordsets
                    .iter()
                    .map(|rs| (rs.id, rs.name.clone().unwrap_or_default()))
                    .collect()
            })
            .unwrap_or_default()
    }
    /// kittest (#32 W2.8): the sources named for the document's
    /// recordsets, as (recordset ID, path) pairs in ID order.
    #[doc(hidden)]
    pub fn debug_data_sources_for_test(&self) -> Vec<(i64, String)> {
        let mut v: Vec<(i64, String)> = self
            .external_data_sources
            .iter()
            .map(|(id, src)| (*id, src.path.clone()))
            .collect();
        v.sort();
        v
    }
    /// kittest (#32 W2.8): name a recordset's source directly — the
    /// Browse… and the field drive the same state.
    #[doc(hidden)]
    pub fn debug_set_data_source_for_test(&mut self, id: i64, path: &str, table: &str) {
        self.external_data_sources
            .insert(id, external_data::DataSource::typed(path, table));
    }
    #[doc(hidden)]
    pub fn debug_data_source_for_test(&self, id: i64) -> Option<(String, String)> {
        self.external_data_sources
            .get(&id)
            .map(|s| (s.path.clone(), s.table.clone()))
    }
    /// kittest (#32 W2.8): open a Data Selector surface — Quick
    /// Import's page, or Custom Import wizard page `page` (1–6).
    #[doc(hidden)]
    pub fn debug_open_data_selector_for_test(&mut self, quick_import: bool, page: u8) {
        self.data_selector = Some(if quick_import {
            data_selector::DataSelector::QuickImport
        } else {
            data_selector::DataSelector::Wizard(match page {
                1 => data_selector::WizardPage::SourceKind,
                2 => data_selector::WizardPage::Workbook,
                3 => data_selector::WizardPage::Worksheet,
                4 => data_selector::WizardPage::ColumnsRows,
                5 => data_selector::WizardPage::UniqueId,
                _ => data_selector::WizardPage::Finished,
            })
        });
    }
    /// kittest (#32 W2.8): open a wizard sub-dialog (1 = Select
    /// Columns, 2 = Filter Rows) above the showing page.
    #[doc(hidden)]
    pub fn debug_open_data_selector_sub_for_test(&mut self, which: u8) {
        self.data_selector_sub = Some(if which == 1 {
            data_selector::SubDialog::SelectColumns
        } else {
            data_selector::SubDialog::FilterRows
        });
    }
    /// kittest (#32 W2.8): open Quick Import's processing dialog with
    /// its four stage ticks and the workbook it names.
    #[doc(hidden)]
    pub fn debug_open_quick_import_progress_for_test(&mut self, ticks: [bool; 4], file: String) {
        self.quick_import_progress = Some((ticks, file));
    }
    /// kittest (#32 W2.8): what the Data Selector is showing — None,
    /// Some(0) for Quick Import, Some(1–6) for a wizard page.
    #[doc(hidden)]
    pub fn debug_data_selector_for_test(&self) -> Option<u8> {
        self.data_selector.map(|d| match d {
            data_selector::DataSelector::QuickImport => 0,
            data_selector::DataSelector::Wizard(page) => match page {
                data_selector::WizardPage::SourceKind => 1,
                data_selector::WizardPage::Workbook => 2,
                data_selector::WizardPage::Worksheet => 3,
                data_selector::WizardPage::ColumnsRows => 4,
                data_selector::WizardPage::UniqueId => 5,
                data_selector::WizardPage::Finished => 6,
            },
        })
    }
    #[doc(hidden)]
    pub fn debug_data_selector_sub_for_test(&self) -> Option<u8> {
        self.data_selector_sub.map(|s| match s {
            data_selector::SubDialog::SelectColumns => 1,
            data_selector::SubDialog::FilterRows => 2,
        })
    }
    #[doc(hidden)]
    pub fn debug_quick_import_progress_for_test(&self) -> Option<([bool; 4], String)> {
        self.quick_import_progress.clone()
    }
    /// kittest (#32 W2.8): the wizard's choices — the source kind
    /// (1–6, the first page's order), the heading toggle, and whether
    /// the key is the row order.
    #[doc(hidden)]
    pub fn debug_data_selector_model_for_test(&self) -> (Option<u8>, bool, bool) {
        let m = &self.data_selector_model;
        let kind = m.source.map(|k| match k {
            data_selector::SourceKind::Excel => 1,
            data_selector::SourceKind::Access => 2,
            data_selector::SourceKind::SharePointList => 3,
            data_selector::SourceKind::SqlServer => 4,
            data_selector::SourceKind::OtherOledbOdbc => 5,
            data_selector::SourceKind::PreviousConnection => 6,
        });
        (kind, m.first_row_headings, m.key_by_row_order)
    }
    /// kittest (#604 W2.9a): Quick Import's source as the page holds
    /// it — (path, SQLite table).
    #[doc(hidden)]
    pub fn debug_quick_import_source_for_test(&self) -> Option<(String, String)> {
        let m = &self.data_selector_model;
        Some((m.import.path.clone(), m.import.table.clone()))
    }

    /// #242: whether the landed document's first render is still
    /// behind the scrim.
    #[doc(hidden)]
    pub fn debug_rendering_for_test(&self) -> bool {
        self.rendering.is_some()
    }

    /// #242: whether the About window is open.
    #[doc(hidden)]
    pub fn debug_about_open_for_test(&self) -> bool {
        self.about_open
    }

    /// #209: whether Presentation Mode (the hidden chrome) is on.
    #[doc(hidden)]
    pub fn debug_chrome_hidden_for_test(&self) -> bool {
        self.chrome_hidden
    }

    /// #130: whether the Slide Show is running.
    #[doc(hidden)]
    pub fn debug_slideshow_for_test(&self) -> bool {
        self.slideshow.is_some()
    }

    /// #130: the last Fullscreen(on) viewport command sent (None
    /// when none was) — kittest cannot read viewport output after a
    /// pass, so the close path's debug-counter pattern carries it.
    #[doc(hidden)]
    pub fn debug_fullscreen_for_test(&self) -> Option<bool> {
        self.debug_fullscreen
    }

    /// #130: the active page index in document order — kittest
    /// observability for the show's navigation and restore.
    #[doc(hidden)]
    pub fn debug_page_idx_for_test(&self) -> usize {
        self.page_idx
    }

    /// #242: a pointer click at the screen center, for the splash-skip
    /// test (the splash reads raw input, not widgets).
    #[doc(hidden)]
    pub fn debug_click_for_test(&mut self) {
        // The frame runs inside the harness; the click rides egui's
        // input replay — record it for the next update().
        self.test_click = true;
    }
    /// kittest: page names in tab order (#54).
    #[doc(hidden)]
    pub fn debug_page_names(&self) -> Vec<String> {
        self.ed()
            .map(|e| e.doc.pages.iter().map(|p| p.name.clone()).collect())
            .unwrap_or_default()
    }

    /// kittest: the first top-level shape's layer texture id (#92/#93)
    /// — `None` while its first raster is still on a worker.
    #[doc(hidden)]
    pub fn debug_page_tex_id_for_test(&self) -> Option<egui::TextureId> {
        let ed = self.ed.as_ref()?;
        let page = ed.doc.pages.get(self.page_idx)?;
        let first = page.shapes.first()?;
        self.layers.tex_id_for_test(first.id)
    }

    /// kittest: one shape's layer texture id (#93) — stable across a
    /// pure move (the texture is translation-invariant).
    #[doc(hidden)]
    pub fn debug_layer_tex_id_for_test(&self, shape_id: i64) -> Option<egui::TextureId> {
        self.layers.tex_id_for_test(shape_id)
    }

    /// kittest: a shape layer's content version (#22 review) — the
    /// cache probe that a ppi-bucket re-raster cannot perturb.
    #[doc(hidden)]
    pub fn debug_layer_version_for_test(&self, shape_id: i64) -> u64 {
        self.layers.version_for_test(shape_id)
    }

    /// kittest (#124 item 4): total RGBA bytes of the cached layer
    /// textures — the LRU budget's volume probe.
    #[doc(hidden)]
    pub fn debug_layer_tex_bytes_for_test(&self) -> u64 {
        self.layers.tex_bytes_for_test()
    }

    /// kittest (#124 item 4): pin the texture byte budget for an
    /// eviction test (the production default is 768 MiB).
    #[doc(hidden)]
    pub fn set_layer_texture_budget_for_test(&mut self, bytes: u64) {
        self.layers.set_texture_budget_for_test(bytes)
    }

    /// kittest (#143): the Quick Shapes entry's cell keys from the
    /// last stencil layout, in display order.
    #[doc(hidden)]
    pub fn debug_quick_cells_for_test(&self) -> Vec<(StencilId, i64)> {
        self.stencil.quick_keys.clone()
    }

    /// kittest (#143): point Quick Shapes persistence at an explicit
    /// store (loading any existing membership) — the restart
    /// simulation. Never persisted by the ephemeral constructors.
    #[doc(hidden)]
    pub fn set_quick_shapes_store_for_test(&mut self, path: &std::path::Path) {
        self.quick_shapes = crate::quickshapes::QuickShapes::at(path.to_path_buf());
    }

    /// kittest (#137): one cell of a shape's OWN Geometry section-0
    /// row, as (value, formula) — the vertex-drag probe.
    #[doc(hidden)]
    pub fn debug_geo_row_cell_for_test(
        &self,
        shape: i64,
        row_ix: i64,
        cell: &str,
    ) -> Option<(Option<String>, Option<String>)> {
        let ed = self.ed()?;
        let page = ed.doc.pages.get(self.page_idx)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, shape)?;
        let row = sh
            .sheet
            .sections_named("Geometry")
            .iter()
            .find(|s| s.ix == 0)?
            .rows
            .iter()
            .find(|r| r.ix == row_ix)?;
        let c = row.cell(cell)?;
        Some((c.v.clone(), c.f.clone()))
    }

    /// kittest (#138): how many `User.msvSDContainerShape` rows the
    /// page carries (any container) — the dangling-row detector.
    #[doc(hidden)]
    pub fn debug_membership_rows_for_test(&self) -> usize {
        self.ed()
            .and_then(|ed| ed.doc.pages.get(self.page_idx))
            .map(|p| {
                p.shapes
                    .iter()
                    .flat_map(|s| s.sheet.sections_named("User"))
                    .filter(|sec| sec.named_row("msvSDContainerShape").is_some())
                    .count()
            })
            .unwrap_or(0)
    }

    /// kittest (#75): the shapes whose membership row names
    /// `container` (Visio's `User.msvSDContainerShape` convention).
    #[doc(hidden)]
    pub fn debug_container_members_for_test(&self, container: i64) -> Vec<i64> {
        self.page_id()
            .map(|p| self.container_member_ids(p, container))
            .unwrap_or_default()
    }

    /// kittest (#69): a group's direct member ids.
    #[doc(hidden)]
    pub fn debug_group_members_for_test(&self, group: i64) -> Vec<i64> {
        self.ed
            .as_ref()
            .and_then(|ed| ed.doc.pages.get(self.page_idx))
            .and_then(|p| vsdx::model::find_shape_by_id(&p.shapes, group))
            .map(|g| g.sub_shapes.iter().map(|m| m.id).collect())
            .unwrap_or_default()
    }

    /// kittest (#67): the window title last pushed to the OS (name +
    /// dirty marker) — headless stands in for the OS chrome.
    #[doc(hidden)]
    pub fn debug_window_title_for_test(&self) -> String {
        self.window_title.clone()
    }

    /// kittest (#68): the active page's geometry in inches — an
    /// inserted page must carry its source's sheet size, not the
    /// 0.1-in missing-cell clamp.
    #[doc(hidden)]
    pub fn debug_page_geom_for_test(&self) -> (f64, f64) {
        let g = self.page_geom();
        (g.w_in, g.h_in)
    }

    /// kittest: how many live drag ghosts the last frame drew (#96).
    #[doc(hidden)]
    /// kittest: whether the last frame painted the styled
    /// endpoint-drag ghost (#226).
    pub fn debug_endpoint_ghost_for_test(&self) -> bool {
        self.last_endpoint_ghost
    }

    pub fn debug_drag_ghosts_for_test(&self) -> usize {
        self.last_drag_ghosts
    }

    /// kittest (#283 review): the live drag's PRIMARY ghost quad on
    /// screen — the #96 contract is "the shape lands where the ghost
    /// showed", so drag tests assert against this rect (snap included)
    /// instead of a raw pixel delta.
    pub fn debug_drag_ghost_rect_for_test(&self) -> Option<egui::Rect> {
        self.last_drag_ghost_rect
    }

    /// kittest: how many shape layers have landed (#93) — the post cap
    /// keeps the first frame from rasterizing the whole page inline.
    #[doc(hidden)]
    pub fn debug_layer_count_for_test(&self) -> usize {
        self.layers.landed_count_for_test()
    }
    /// kittest (#593): how many shape-layer raster jobs are
    /// outstanding (posted, not yet landed) — the async quiet gate's
    /// other half, beside the counter streak.
    #[doc(hidden)]
    pub fn debug_layer_inflight_count_for_test(&self) -> usize {
        self.layers.inflight_count_for_test()
    }
    /// kittest (#222): landed shape-layer texture bytes — the
    /// neighbor-retention profile's memory-cost datum (a retained
    /// adjacent-bucket raster per entry is roughly this footprint
    /// again).
    #[doc(hidden)]
    pub fn debug_layer_texture_bytes_for_test(&self) -> u64 {
        self.layers.texture_bytes_for_test()
    }

    /// kittest: how many stencil master thumbnails have landed (#92).
    #[doc(hidden)]
    pub fn debug_stencil_thumb_count_for_test(&self) -> usize {
        self.stencil.thumb_count_for_test()
    }
    /// kittest (#92): the per-frame post cap the async contract asserts
    /// against.
    #[doc(hidden)]
    pub fn debug_pool_post_cap_for_test(&self) -> usize {
        self.pool.post_cap()
    }
    /// kittest (#220): the raster pool's worker-thread count — part of
    /// the real-pool open-fill profile's record.
    #[doc(hidden)]
    pub fn debug_pool_workers_for_test(&self) -> usize {
        self.pool.worker_count()
    }
    /// kittest (#92): the most raster jobs any single frame ever
    /// queued — must never exceed the cap (the anti-burst invariant).
    #[doc(hidden)]
    pub fn debug_pool_peak_posts_per_frame_for_test(&self) -> usize {
        self.pool.debug_peak_posts_per_frame()
    }
    /// kittest (#92): lifetime queued raster jobs.
    #[doc(hidden)]
    pub fn debug_pool_total_posts_for_test(&self) -> u64 {
        self.pool.debug_total_posts()
    }
    /// kittest: a shape's INSTANCE-LOCAL User row value (#25) — None
    /// while the row is inherited from the master.
    #[doc(hidden)]
    pub fn debug_user_value_for_test(&self, shape_id: i64, row: &str) -> Option<f64> {
        let ed = self.ed.as_ref()?;
        let page = ed.doc.pages.get(self.page_idx)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, shape_id)?;
        sh.sheet
            .sections_named("User")
            .iter()
            .find_map(|sec| sec.named_row(row))?
            .cell("Value")?
            .numeric()
    }
    /// kittest: a shape's effective hyperlink rows as (address,
    /// sub-address) — instance rows first, then unshadowed
    /// master-inherited rows (#28, #139).
    #[doc(hidden)]
    pub fn debug_hyperlinks_for_test(&self, shape_id: i64) -> Vec<(String, String)> {
        self.shape_hyperlinks(shape_id)
            .into_iter()
            .map(|(a, s, _)| (a, s))
            .collect()
    }
    /// kittest: the shape's INSTANCE hyperlink rows as (ix, address,
    /// sub-address, description) — empty until a row is materialized
    /// onto the instance sheet (#139).
    #[doc(hidden)]
    pub fn debug_instance_hyperlinks_for_test(
        &self,
        shape_id: i64,
    ) -> Vec<(i64, String, String, String)> {
        self.hyperlink_rows(shape_id)
            .into_iter()
            .filter(|r| !r.inherited)
            .map(|r| (r.ix, r.addr, r.sub, r.desc))
            .collect()
    }
    /// kittest: the shape's MASTER's hyperlink rows verbatim as
    /// (address, sub-address) — the edit-materialization path must
    /// leave these unchanged (#139).
    #[doc(hidden)]
    pub fn debug_master_hyperlinks_for_test(&self, shape_id: i64) -> Vec<(String, String)> {
        let Some(ed) = self.ed() else {
            return Vec::new();
        };
        let Some(page) = ed.doc.pages.get(self.page_idx) else {
            return Vec::new();
        };
        let Some(sh) = vsdx::model::find_shape_by_id(&page.shapes, shape_id) else {
            return Vec::new();
        };
        sh.master
            .and_then(|id| ed.doc.master(id))
            .map(|m| {
                m.shapes
                    .iter()
                    .flat_map(|s| s.sheet.sections_named("Hyperlink"))
                    .flat_map(|sec| sec.rows.iter())
                    .map(|r| {
                        (
                            r.cell("Address")
                                .and_then(|c| c.v.clone())
                                .unwrap_or_default(),
                            r.cell("SubAddress")
                                .and_then(|c| c.v.clone())
                                .unwrap_or_default(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
    /// kittest: annotation shapes on the Annotation layer (#29) as
    /// (shape id, text).
    #[doc(hidden)]
    pub fn debug_annotations_for_test(&self) -> Vec<(i64, String)> {
        let Some(ed) = self.ed() else {
            return Vec::new();
        };
        let Some(page) = ed.doc.pages.get(self.page_idx) else {
            return Vec::new();
        };
        let layer_ix = dc_core::layers::layer_rows(&ed.doc, page.id)
            .unwrap_or_default()
            .into_iter()
            .find(|r| dc_core::layers::layer_name(r) == Some("Annotation"))
            .map(|r| r.ix);
        let Some(layer_ix) = layer_ix else {
            return Vec::new();
        };
        page.shapes
            .iter()
            .filter(|s| {
                s.sheet.cell("LayerMember").and_then(|c| c.numeric()) == Some(layer_ix as f64)
            })
            .map(|s| (s.id, s.sheet.text.clone().unwrap_or_default()))
            .collect()
    }
    /// kittest: annotation visibility state (#29).
    #[doc(hidden)]
    pub fn show_comments_for_test(&self) -> bool {
        self.show_comments
    }
    /// kittest: flip annotation visibility directly (#29) — the ribbon
    /// button shares the standard toggle dispatch.
    #[doc(hidden)]
    pub fn set_show_comments_for_test(&mut self, on: bool) {
        self.show_comments = on;
    }
    /// kittest: one cell of a shape's effective Prop row (#30) —
    /// instance first, then the master.
    #[doc(hidden)]
    pub fn debug_prop_cell_for_test(&self, shape_id: i64, row: &str, cell: &str) -> Option<String> {
        self.prop_rows(shape_id)
            .iter()
            .find(|(n, _)| n == row)?
            .1
            .cell(cell)
            .and_then(|c| c.v.clone())
    }
    /// kittest: give a placed shape a shape-data row through the
    /// command layer (#30) — one undo step, like a real authoring
    /// edit, into the canonical `Property` section (#433).
    #[doc(hidden)]
    pub fn debug_add_prop_row_for_test(
        &mut self,
        shape_id: i64,
        name: &str,
        type_: &str,
        format: &str,
        value: &str,
    ) {
        let Some(page_id) = self.page_id() else {
            return;
        };
        let scope = Scope::Shape {
            page: page_id,
            shape: shape_id,
        };
        let row = dc_core::commands::RowSel::Named(name.to_string());
        let cell = |v: &str| vsdx::model::Cell::value(v.to_string());
        self.apply(dc_core::Macro::new(
            crate::i18n::strs().msg_add_name_prop_row_test(name),
            vec![
                Box::new(dc_core::SetRowCell::new(
                    scope.clone(),
                    vsdx::model::SHAPE_DATA_SECTIONS[0],
                    0,
                    row.clone(),
                    "Type",
                    cell(type_),
                )),
                Box::new(dc_core::SetRowCell::new(
                    scope.clone(),
                    vsdx::model::SHAPE_DATA_SECTIONS[0],
                    0,
                    row.clone(),
                    "Format",
                    cell(format),
                )),
                Box::new(dc_core::SetRowCell::new(
                    scope,
                    vsdx::model::SHAPE_DATA_SECTIONS[0],
                    0,
                    row,
                    "Value",
                    cell(value),
                )),
            ],
        ));
    }
    /// kittest: a shape's effective Prop row Value (#30) — instance
    /// first, then the master.
    #[doc(hidden)]
    pub fn debug_prop_value_for_test(&self, shape_id: i64, row: &str) -> Option<String> {
        let rows = self.prop_rows(shape_id);
        rows.iter()
            .find(|(n, _)| n == row)?
            .1
            .cell("Value")
            .and_then(|c| c.v.clone())
    }
    /// kittest (#32 W2.8): edit one of the shape's OWN shape-data rows
    /// the way the Shape Data dialog commits it — one `SetRowCell` on
    /// the row's Value through the command layer, so it is an
    /// undoable edit that moves the revision, as a user's edit is.
    /// False where the shape's own sheet carries no such row.
    #[doc(hidden)]
    pub fn debug_set_prop_value_for_test(&mut self, shape_id: i64, row: &str, value: &str) -> bool {
        let Some(page_id) = self.page_id() else {
            return false;
        };
        // The SHAPE-DATA section (by its spelling and IX) that carries
        // the row — only those: a same-named row elsewhere (a User
        // section's) is not shape data. The canonical spelling is
        // searched first; it wins a name collision (#433's rule).
        let target = self.ed.as_ref().and_then(|ed| {
            let page = ed.doc.pages.iter().find(|p| p.id == page_id)?;
            let sh = vsdx::model::find_shape_by_id(&page.shapes, shape_id)?;
            vsdx::model::SHAPE_DATA_SECTIONS
                .iter()
                .find_map(|spelling| {
                    sh.sheet.children.iter().find_map(|child| {
                        let vsdx::model::SheetChild::Section(sec) = child else {
                            return None;
                        };
                        (sec.name == *spelling
                            && sec.rows.iter().any(|r| r.n.as_deref() == Some(row)))
                        .then(|| (sec.name.clone(), sec.ix))
                    })
                })
        });
        let Some((section, ix)) = target else {
            return false;
        };
        self.apply(dc_core::SetRowCell::new(
            dc_core::scope::Scope::Shape {
                page: page_id,
                shape: shape_id,
            },
            section,
            ix,
            dc_core::commands::RowSel::Named(row.to_string()),
            "Value",
            vsdx::model::Cell::value(value.to_string()),
        ))
    }
    /// kittest: a shape's effective cell value (#31).
    #[doc(hidden)]
    pub fn debug_cell_for_test(&self, shape_id: i64, cell: &str) -> Option<String> {
        let ed = self.ed()?;
        let page_id = self.page_id()?;
        let page = ed.doc.pages.iter().find(|p| p.id == page_id)?;
        let sh = vsdx::model::find_shape_by_id(&page.shapes, shape_id)?;
        let chain = shape_chain(&ed.doc, page_id, shape_id).ok()?;
        // Char.X / Para.X read the effective first Character/Paragraph
        // row cell.
        if let Some(row_cell) = cell.strip_prefix("Char.") {
            return ed
                .doc
                .effective_sheet(sh, &chain)
                .sections_named("Character")
                .first()
                .and_then(|sec| sec.rows.first())
                .and_then(|r| r.cell(row_cell))
                .and_then(|c| c.v.clone())
                .map(|v| v.trim().to_string());
        }
        if let Some(row_cell) = cell.strip_prefix("Para.") {
            return ed
                .doc
                .effective_sheet(sh, &chain)
                .sections_named("Paragraph")
                .first()
                .and_then(|sec| sec.rows.first())
                .and_then(|r| r.cell(row_cell))
                .and_then(|c| c.v.clone())
                .map(|v| v.trim().to_string());
        }
        ed.doc
            .resolve_cell(sh, &chain, cell)
            .and_then(|c| c.v.clone())
            .map(|v| v.trim().to_string())
    }

    /// kittest: the current page's own PageSheet cell value (#324
    /// phase 5 — the Layout and Routing dialog's writes).
    #[doc(hidden)]
    pub fn debug_page_sheet_cell_for_test(&self, cell: &str) -> Option<String> {
        let ed = self.ed()?;
        let page = ed
            .doc
            .pages
            .get(self.page_idx.min(ed.doc.pages.len().saturating_sub(1)))?;
        page.sheet()?.cell(cell).and_then(|c| c.v.clone())
    }

    /// kittest: a document with a crossing connector pair plus the
    /// Page Setup dialog open (#324 phase 5 — the reconcile has a hop
    /// to rewrite when the style changes; the witness-geometry band
    /// like the cmd tests).
    #[doc(hidden)]
    pub fn debug_page_setup_with_crossing_for_test() -> App {
        let mut ed = dc_core::Editor::new_blank();
        let mut h5 = crate::connectors::connector_shape(5, (1.5, 5.0), (6.5, 5.0));
        h5.sheet.set_cell("Height", vsdx::Cell::value("0.25"));
        h5.sheet.set_cell("LocPinY", vsdx::Cell::value("0.125"));
        {
            use vsdx::model::Row;
            let xy = |x: f64, y: f64| {
                vec![
                    ("X".to_string(), vsdx::Cell::value(format!("{x}"))),
                    ("Y".to_string(), vsdx::Cell::value(format!("{y}"))),
                ]
            };
            // REPLACE connector_shape's own geometry rows (the
            // set_geo_rows pattern) — appending a second section
            // would leave the shape with two and the reconcile's
            // one-section eligibility guard skips it.
            for child in h5.sheet.children.iter_mut() {
                if let vsdx::model::SheetChild::Section(sec) = child {
                    if sec.name == "Geometry" {
                        sec.rows = vec![
                            Row {
                                t: Some("MoveTo".into()),
                                ix: 1,
                                cells: xy(0.0, 0.125),
                                ..Default::default()
                            },
                            Row {
                                t: Some("LineTo".into()),
                                ix: 2,
                                cells: xy(5.0, 0.125),
                                ..Default::default()
                            },
                        ];
                    }
                }
            }
        }
        let v6 = crate::connectors::connector_shape(6, (4.0, 2.0), (4.0, 8.0));
        ed.doc.pages[0].shapes.push(h5);
        ed.doc.pages[0].shapes.push(v6);
        let mut app = App::with_blank();
        app.ed = Some(ed);
        app.pagesetup_open = true;
        app.page_idx = 0;
        app
    }

    /// kittest: shape geometry row types on the current page (#324
    /// phase 5 — the stored-hop row forms after a reconcile).
    #[doc(hidden)]
    pub fn debug_geometry_row_types_for_test(&self, shape_id: i64) -> Vec<String> {
        let Some(ed) = self.ed() else {
            return Vec::new();
        };
        let Some(page) = ed
            .doc
            .pages
            .get(self.page_idx.min(ed.doc.pages.len().saturating_sub(1)))
        else {
            return Vec::new();
        };
        let Some(sh) = vsdx::model::find_shape_by_id(&page.shapes, shape_id) else {
            return Vec::new();
        };
        sh.sheet
            .sections_named("Geometry")
            .first()
            .map(|sec| {
                sec.rows
                    .iter()
                    .map(|r| r.t.clone().unwrap_or_default())
                    .collect()
            })
            .unwrap_or_default()
    }
    /// kittest: the active page's name (#54).
    #[doc(hidden)]
    pub fn debug_active_page_name(&self) -> String {
        self.ed()
            .and_then(|e| e.doc.pages.get(self.page_idx))
            .map(|p| p.name.clone())
            .unwrap_or_default()
    }
    /// A shape's current text (double-click edit tests).
    #[doc(hidden)]
    /// #267: the open text editor's current draft (kittest).
    #[doc(hidden)]
    pub fn debug_text_edit_draft(&self) -> Option<String> {
        self.text_edit.as_ref().map(|s| s.draft.clone())
    }

    /// #267: the shape's Field rows (Value formulas) and raw text, for
    /// the Insert Field kittest flow.
    #[doc(hidden)]
    pub fn debug_field_state(&self, shape_id: i64) -> Option<(Vec<String>, Option<String>)> {
        let s = self.ed.as_ref().and_then(|ed| {
            ed.doc
                .pages
                .get(self.page_idx)
                .and_then(|p| vsdx::model::find_shape_by_id(&p.shapes, shape_id))
        })?;
        let formulas = s
            .sheet
            .sections_named("Field")
            .iter()
            .flat_map(|sec| {
                sec.rows
                    .iter()
                    .filter_map(|r| r.cell("Value").and_then(|c| c.f.clone()))
            })
            .collect();
        Some((formulas, s.sheet.text_raw.clone()))
    }

    pub fn debug_shape_text(&self, shape_id: i64) -> Option<String> {
        self.selected_text(shape_id)
    }
    /// The page SVG the canvas is currently showing (scratch debugging).
    #[doc(hidden)]
    pub fn debug_page_svg(&self) -> Option<String> {
        let ed = self.ed.as_ref()?;
        let page = &ed.doc.pages[self.page_idx.min(ed.doc.pages.len().saturating_sub(1))];
        dc::svg::render_page(&ed.doc, page).ok()
    }
    /// All four selection-frame corners in SCREEN coords, [tl, tr, bl,
    /// br] — the four-corner resize tests (GitHub #59).
    #[doc(hidden)]
    pub fn debug_sel_corners(&self) -> Option<[egui::Pos2; 4]> {
        let r = self.sel_page_rect()?;
        let ppi = self.view.px_per_in();
        let at = |x: f32, y: f32| egui::pos2(self.view.pan.x + x * ppi, self.view.pan.y + y * ppi);
        Some([
            at(r.left(), r.top()),
            at(r.right(), r.top()),
            at(r.left(), r.bottom()),
            at(r.right(), r.bottom()),
        ])
    }
    /// One selection handle's screen position (line endpoint/midpoint
    /// drag tests, GitHub #59).
    #[doc(hidden)]
    pub fn debug_handle_screen(&self, id: crate::canvas::HandleId) -> Option<egui::Pos2> {
        let h = self.selection_handles().into_iter().find(|h| h.id == id)?;
        let geom = self.page_geom();
        Some(crate::canvas::page_to_screen(
            h.pos.0, h.pos.1, &self.view, &geom,
        ))
    }
    /// #202: whether the selection layer skips the 1D begin→end chord
    /// (the selected connector carries a curve row).
    #[doc(hidden)]
    pub fn debug_sel_1d_curved(&self) -> bool {
        self.sel_1d_curved()
    }
    /// The status-bar text (guard-refusal tests).
    #[doc(hidden)]
    pub fn debug_status(&self) -> &str {
        &self.status
    }
    /// #475 tests: the plain table insert — this wave's suites put a
    /// table on the page through it (the wave-2 dialog owns the real
    /// entry).
    #[doc(hidden)]
    pub fn debug_insert_table_for_test(&mut self, rows: usize, cols: usize) {
        self.insert_table(rows, cols);
    }
    /// #475 S7 tests: a plain top-level rectangle at `pin` sized
    /// `size` (inches) — the shape a mixed-selection drag needs next
    /// to a table's cell. Returns the new id.
    #[doc(hidden)]
    pub fn debug_add_rect_for_test(&mut self, pin: (f64, f64), size: (f64, f64)) -> i64 {
        let Some(page_id) = self.page_id() else {
            return -1;
        };
        let Some(ed) = self.ed.as_ref() else {
            return -1;
        };
        let id = dc_core::commands::next_shape_id(&ed.doc, page_id);
        let mut shape = vsdx::model::Shape {
            id,
            ..Default::default()
        };
        shape
            .sheet
            .set_cell("PinX", vsdx::Cell::value(format!("{:.6}", pin.0)));
        shape
            .sheet
            .set_cell("PinY", vsdx::Cell::value(format!("{:.6}", pin.1)));
        shape
            .sheet
            .set_cell("Width", vsdx::Cell::value(format!("{:.6}", size.0)));
        shape
            .sheet
            .set_cell("Height", vsdx::Cell::value(format!("{:.6}", size.1)));
        shape
            .sheet
            .set_cell("LocPinX", vsdx::Cell::value(format!("{:.6}", size.0 / 2.0)));
        shape
            .sheet
            .set_cell("LocPinY", vsdx::Cell::value(format!("{:.6}", size.1 / 2.0)));
        self.apply(dc_core::AddShape {
            page: page_id,
            parent: None,
            shape,
        });
        id
    }
    /// #475 S7 tests: the container-membership row
    /// (`User.msvSDContainerShape`, Value = container id) written
    /// through the command layer — the state the wrap/add flows
    /// materialize on members.
    #[doc(hidden)]
    pub fn debug_set_container_membership_for_test(
        &mut self,
        page: i64,
        member: i64,
        container: i64,
    ) {
        self.apply(dc_core::SetRowCell::new(
            dc_core::Scope::Shape {
                page,
                shape: member,
            },
            "User",
            0,
            dc_core::commands::RowSel::Named("msvSDContainerShape".into()),
            "Value",
            vsdx::Cell::value(container.to_string()),
        ));
    }
    /// #149 item 2 tests: the Format pane section a mini-toolbar
    /// Format icon targeted. This is the LAST target (the one-shot
    /// scroll focus is consumed by the pane's first render).
    #[doc(hidden)]
    pub fn debug_format_pane_focus(&self) -> Option<&'static str> {
        self.format_pane_last_focus.map(|f| match f {
            FormatSection::Fill => "fill",
            FormatSection::Line => "line",
            FormatSection::Text => "text",
        })
    }
    /// One resolved cell of a shape, as (value, formula) — asserting
    /// guarded cells stay untouched (GitHub #59 tests).
    #[doc(hidden)]
    pub fn debug_cell(&self, page: i64, shape: i64, name: &str) -> Option<(String, String)> {
        let ed = self.ed.as_ref()?;
        let p = ed.doc.pages.iter().find(|p| p.id == page)?;
        let sh = vsdx::model::find_shape_by_id(&p.shapes, shape)?;
        let chain = shape_chain(&ed.doc, page, shape).ok()?;
        let c = ed.doc.resolve_cell(sh, &chain, name)?;
        Some((
            c.v.clone().unwrap_or_default(),
            c.f.clone().unwrap_or_default(),
        ))
    }
    /// Test hook: write a cell on a shape's own sheet, optionally with a
    /// formula (e.g. `GUARD(2 in)`), through the command layer.
    #[doc(hidden)]
    pub fn set_cell_for_test(
        &mut self,
        page: i64,
        shape: i64,
        name: &str,
        v: &str,
        f: Option<&str>,
    ) {
        let cell = vsdx::model::Cell {
            v: Some(v.to_string()),
            f: f.map(|s| s.to_string()),
            ..vsdx::model::Cell::default()
        };
        self.apply(SetCell::new(Scope::Shape { page, shape }, name, cell));
    }
    /// Test hook: turn a Protection-section lock on for a shape
    /// (LockWidth/LockHeight/LockBegin/LockEnd — GitHub #59 tests).
    #[doc(hidden)]
    pub fn set_protection_for_test(&mut self, page: i64, shape: i64, name: &str, on: bool) {
        use vsdx::model::{Row, Section, SheetChild};
        let Some(ed) = self.ed_mut() else { return };
        let Some(p) = ed.doc.pages.iter_mut().find(|p| p.id == page) else {
            return;
        };
        let Some(sh) = vsdx::model::find_shape_by_id_mut(&mut p.shapes, shape) else {
            return;
        };
        let val = if on { "1" } else { "0" };
        // Replace an existing lock cell in place (Row::cell reads the
        // first match — appending would make a later `on=false`
        // unreadable and the lock uncleearable); create the section
        // otherwise. Both paths bump the version so the view refreshes.
        let set_cell = |cells: &mut Vec<(String, vsdx::model::Cell)>| match cells
            .iter_mut()
            .find(|(n, _)| n == name)
        {
            Some((_, c)) => *c = vsdx::model::Cell::value(val),
            None => cells.push((name.to_string(), vsdx::model::Cell::value(val))),
        };
        if let Some(SheetChild::Section(sec)) = sh
            .sheet
            .children
            .iter_mut()
            .find(|c| matches!(c, SheetChild::Section(s) if s.name == "Protection"))
        {
            match sec.rows.first_mut() {
                Some(row) => set_cell(&mut row.cells),
                None => sec.rows.push(Row {
                    cells: vec![(name.to_string(), vsdx::model::Cell::value(val))],
                    ..Row::default()
                }),
            }
        } else {
            sh.sheet.children.push(SheetChild::Section(Section {
                name: "Protection".into(),
                rows: vec![Row {
                    cells: vec![(name.to_string(), vsdx::model::Cell::value(val))],
                    ..Row::default()
                }],
                ..Section::default()
            }));
        }
        self.dirty = true;
        self.version += 1;
    }
}
