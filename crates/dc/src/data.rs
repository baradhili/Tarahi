//! `dc data` — the data-linking driver group (#32).
//!
//! W0's D2 decision (`Analysis/data-linking-parts.md`, outer repo)
//! pinned the CLI surface: a **noun subcommand group** —
//! `dc data import|link|refresh|export …` — NOT `dc edit` flags,
//! because a recordset lifecycle references an external source and
//! would bloat the flat edit driver's `--help` with multi-arg flag
//! families. The group is the stable test namespace for W2–W4; the
//! verbs land with their waves (`import` here in W2.1; `link` W2.5,
//! `refresh` W2.6, `export` W4.4). Everything that later mutates a
//! document still routes through dc-core commands — the group is a
//! driver, not a bypass.
//!
//! `dc data import` runs the dc-data reader the source's extension
//! selects and prints the snapshot — recordset name, row count,
//! columns with their inferred types, and the key suggestion. With
//! `-o` (W2.2) it also embeds the recordset in a package: a fresh
//! minimal one, or a copy of `--base` — the parts authored in the
//! W0-pinned schema (`recordsets.xml` + the ADO snapshot cache),
//! with content types and the two-level rel wiring.
//!
//! `dc data link` (W2.5) is the Automatic Link analog: every shape
//! whose shape-data row (`--match`) carries a Value keying exactly
//! one cached row of the recordset gets the W2.4 binding batch, all
//! as one undoable step, and the linked copy lands at `-o`.
//!
//! `dc data refresh` (W2.6) is the keyed-diff refresh: the fresh
//! `--source` is diffed against the cached snapshot by the
//! recordset's primary key — changed values write through to every
//! bound shape as one undoable step, added/removed rows keep the
//! bindings stable, `TimeRefreshed` is stamped — and the refreshed
//! copy lands at `-o`. Its conflict modes (W2.7): the recordset's
//! `RefreshOverwriteAll` governs (reconcile by default), a flag
//! overrides AND persists the choice in the same undoable batch,
//! and reconcile keeps a locally-edited binding's values flagged
//! `RefreshConflict` instead of clobbering them.

use anyhow::{bail, Context as _, Result};
use dc_core::Editor;
use dc_data::Recordset;
use std::path::Path;
use vsdx::AuthoredDataParts;

/// Read one tier-1 source as a snapshot recordset — the reader the
/// source's extension selects (`import` and `refresh` share it). A
/// `--table` against a single-recordset source is an error, not a
/// silent ignore; a SQLite source without one names the flag it
/// needs, and an Excel workbook without one takes its only visible
/// worksheet (#605 W3.1) — a multi-sheet workbook names its sheets.
fn read_source(source: &Path, table: Option<&str>) -> Result<Recordset> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("csv") => {
            reject_table(source, table, "CSV")?;
            dc_data::from_csv(source)
        }
        Some("json") => {
            reject_table(source, table, "JSON")?;
            dc_data::from_json(source)
        }
        // `--table` names the worksheet (a workbook is
        // multi-recordset the way a database is; the single visible
        // sheet is its own answer).
        Some("xlsx") => dc_data::from_xlsx(source, table),
        Some("db" | "sqlite" | "sqlite3") => match table {
            Some(table) => dc_data::from_sqlite(source, table),
            None => bail!(
                "a SQLite source needs --table to pick its recordset: {}",
                source.display()
            ),
        },
        _ => bail!(
            "cannot infer a source format from {} — use .csv, .json, .xlsx \
             or .db/.sqlite/.sqlite3",
            source.display()
        ),
    }
    .with_context(|| format!("importing {}", source.display()))
}

/// `dc data import <source>` — import one tier-1 source as a
/// snapshot recordset, report it (W2.1), and with `-o` embed it in a
/// package (W2.2).
///
/// The extension selects the reader: `.csv`, `.json`, `.xlsx` (#605
/// W3.1 — `--table` names the worksheet; a workbook with one visible
/// sheet needs no name), and `.db`/`.sqlite`/`.sqlite3` (requiring
/// `--table` — a database holds several recordsets and Visio's model
/// is that the author picks one). A `--table` against a source it
/// does not apply to is an error, not a silent ignore — the report
/// must reflect the flags
/// the author typed.
///
/// `--key` names the primary-key column the embedding writes; it
/// defaults to the detected suggestion (the import dialog's
/// preselect) and a recordset where neither resolves embeds without
/// a `PrimaryKey` — linking (W2.4) is what requires one.
pub fn run_import(
    source: &Path,
    table: Option<&str>,
    out: Option<&Path>,
    base: Option<&Path>,
    key: Option<&str>,
) -> Result<()> {
    let recordset = read_source(source, table)?;
    report(&recordset);
    if let Some(out) = out {
        embed(&recordset, out, base, key)?;
        println!("embedded: {}", out.display());
    } else {
        // An embedding flag without `-o` is one the import would
        // silently drop — refuse it, as `--table` on a file source
        // already is: the report must reflect the flags the author
        // typed.
        if base.is_some() {
            bail!("--base only applies with -o (it names the package to embed into)");
        }
        if key.is_some() {
            bail!("--key only applies with -o (it names the primary-key column the embed writes)");
        }
    }
    Ok(())
}

/// `dc data link <file> -o <out> --match <ROW>` (#32 W2.5) — the
/// Automatic Link analog. The recordset is `--recordset`'s, or the
/// package's only one (an ambiguous count is an error naming the
/// candidates, never a silent pick); `--match` names the shape-data
/// row whose Value is matched against the recordset's primary key.
/// The whole match applies as ONE undoable step and the linked copy
/// is written to `out` — the input file is untouched.
///
/// The report is the match's story, shapes that matched no row
/// included (the spec's Visio risk is SILENT link failures):
///
/// ```text
/// recordset: 1
/// key: Step_ID
/// match: Step_ID
/// linked: 1 of 2 shapes
///   page:0/shape:1 <- row 1 (Step_ID=100)
/// unlinked: 1 of 2 shapes
///   page:0/shape:2 (Step_ID=999 matches no row)
/// wrote: out.vsdx
/// ```
pub fn run_link(file: &Path, out: &Path, recordset: Option<i64>, match_row: &str) -> Result<()> {
    // The copy contract, same as `import`'s embed: `-o` may not name
    // the input itself (or an alias of it) — the link writes a COPY
    // and the input stays untouched. `save_as`'s atomic rename
    // replaces the destination's own directory entry, so a same-path
    // `-o` would make the linked copy BE the input; the identity
    // check (dev/ino, the Windows file index) catches every true
    // alias. Resolved before the document is even opened — an alias
    // is a flag problem, not a package one. A missing `-o` target is
    // simply not the input yet.
    if same_file::is_same_file(file, out).unwrap_or(false) {
        bail!(
            "-o {} names the input file itself — the link writes a \
             copy; pick a different -o path",
            out.display()
        );
    }
    let mut ed = Editor::open(file).with_context(|| format!("opening {}", file.display()))?;
    let id = resolve_recordset_id(ed.doc.data_parts.as_ref(), recordset, file)?;
    let plan = dc_core::datalink::auto_link(&ed.doc, id, match_row)?;
    let examined = plan.linked.len() + plan.unmatched.len();
    println!("recordset: {id}");
    println!("key: {}", escape_name(&plan.key_column));
    println!("match: {}", escape_name(match_row));
    println!("linked: {} of {examined} shapes", plan.linked.len());
    for hit in &plan.linked {
        println!(
            "  page:{}/shape:{} <- row {} ({}={})",
            hit.page,
            hit.shape,
            hit.row_id,
            escape_name(&plan.key_column),
            escape_name(&hit.key_value)
        );
    }
    if !plan.unmatched.is_empty() {
        println!("unlinked: {} of {examined} shapes", plan.unmatched.len());
        for (page, shape, value) in &plan.unmatched {
            let why = match value {
                None => format!("(no {} row)", escape_name(match_row)),
                Some(v) if v.is_empty() => format!("(empty {})", escape_name(match_row)),
                Some(v) => format!(
                    "({}={} matches no row)",
                    escape_name(match_row),
                    escape_name(v)
                ),
            };
            println!("  page:{page}/shape:{shape} {why}");
        }
    }
    // An empty match applies nothing — a no-op history entry would be
    // an undo step that does nothing.
    if !plan.linked.is_empty() {
        ed.apply(plan.cmd)?;
    }
    ed.save_as(out)?;
    println!("wrote: {}", out.display());
    Ok(())
}

/// `dc data refresh <file> --source <src> -o <out> [--recordset ID]
/// [--overwrite-all|--reconcile]` (#32 W2.6, W2.7) — the keyed-diff
/// refresh, source → diagram only. The snapshot contract means the
/// package carries no live connection (`connections.xml` is the
/// exchange layer's, #605 W3.3), so the refresh is TOLD the fresh
/// source — read once here, never stored as a connection. The
/// recordset is `--recordset`'s, or the package's only one. The
/// whole diff applies as ONE undoable step and the refreshed copy
/// lands at `-o`; the input file is untouched.
///
/// The conflict modes (#32 W2.7): the mode is the recordset's stored
/// `RefreshOverwriteAll` (absent = reconcile), and a flag OVERRIDES
/// it for this refresh AND persists the choice on the recordset —
/// inside the same undoable batch, so one undo reverts the mode with
/// the refresh. Reconcile keeps a locally-edited binding's values
/// and flags it `RefreshConflict`; overwrite-all replaces them.
///
/// The report is the diff's story (the spec's anti-silent-failure
/// stance — a row the refresh could not key is REPORTED, never
/// silently dropped; a binding it declined to clobber is flagged,
/// never silently kept):
///
/// ```text
/// recordset: 1
/// key: Step_ID
/// mode: reconcile
/// source: edited.csv
/// rows: 8 cached, 8 fresh
/// updated: 1 of 8 rows
///   row 2 (Step_ID=200): Name: "" -> "Reviewed" (1 shape)
/// conflicts: 1
///   row 1 (Step_ID=100) page:0/shape:2 — Owner: local Edits Kept vs source New Owner
/// added: 1 row
///   row 9 (Step_ID=900)
/// removed: 1 row
///   row 8 (Step_ID=800)
/// unchanged: 6 rows
/// wrote: out.vsdx
/// ```
pub fn run_refresh(
    file: &Path,
    source: &Path,
    table: Option<&str>,
    out: &Path,
    recordset: Option<i64>,
    mode: Option<dc_core::datalink::RefreshMode>,
) -> Result<()> {
    // The copy contract, same as `link`'s: `-o` may not name the
    // input (or an alias of it). Resolved before anything opens.
    if same_file::is_same_file(file, out).unwrap_or(false) {
        bail!(
            "-o {} names the input file itself — the refresh writes a \
             copy; pick a different -o path",
            out.display()
        );
    }
    // And the source is not the package either — a `.vsdx` "source"
    // is a format confusion the reader selection would refuse anyway,
    // but naming it as a copy-contract breach reads truer.
    if same_file::is_same_file(file, source).unwrap_or(false) {
        bail!(
            "--source {} names the input file itself — the fresh source \
             is the recordset's origin (a .csv/.json/.db), not the package",
            source.display()
        );
    }
    // Nor may `-o` name the source: the command reads the CSV, then
    // saves a VSDX package — over the very file it read — destroying
    // the source the next refresh needs. The three-way check runs
    // before anything opens.
    if same_file::is_same_file(source, out).unwrap_or(false) {
        bail!(
            "-o {} names the source file itself — the refresh reads the \
             source and writes a package; pick a different -o path",
            out.display()
        );
    }
    let fresh = read_source(source, table)?;
    let mut ed = Editor::open(file).with_context(|| format!("opening {}", file.display()))?;
    let id = resolve_recordset_id(ed.doc.data_parts.as_ref(), recordset, file)?;
    let plan = dc_core::datalink::refresh(
        &ed.doc,
        id,
        &fresh_source(&fresh),
        &dc_data::timestamp_now(),
        mode,
    )?;
    let keyed_cache = plan.updated.len() + plan.removed.len() + plan.unchanged;
    println!("recordset: {id}");
    println!("key: {}", escape_name(&plan.key_column));
    // The mode line says which half of the conflict story the writes
    // below told — kept-and-flagged or replaced.
    println!(
        "mode: {}",
        match plan.mode {
            dc_core::datalink::RefreshMode::Reconcile => "reconcile",
            dc_core::datalink::RefreshMode::OverwriteAll => "overwrite-all",
        }
    );
    // The paths escape like the names do: a filename carrying a
    // control character must not forge extra report lines in the
    // surface the tests grep.
    println!("source: {}", escape_name(&source.display().to_string()));
    println!(
        "rows: {} cached, {} fresh",
        keyed_cache + plan.unkeyed_cache,
        fresh.rows.len()
    );
    println!("updated: {} of {keyed_cache} rows", plan.updated.len());
    for up in &plan.updated {
        let changes = up
            .changes
            .iter()
            .map(|c| {
                format!(
                    "{}: {} -> {}",
                    escape_name(&c.column),
                    escape_name(c.from.as_deref().unwrap_or("")),
                    escape_name(c.to.as_deref().unwrap_or(""))
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "  row {} ({}={}): {changes} ({} shape(s))",
            up.row_id,
            escape_name(&plan.key_column),
            escape_name(&up.key),
            up.shapes
        );
    }
    // The conflict story (#32 W2.7): in reconcile mode these are the
    // bindings whose writes were SKIPPED — the local values the
    // refresh kept, flagged `RefreshConflict` in the package; in
    // overwrite-all mode the changed-cell edits were replaced, so an
    // entry here is a divergence on a column the source did not
    // change (still flagged — the binding still reads something the
    // refreshed cache does not carry).
    println!("conflicts: {}", plan.conflicts.len());
    for conflict in &plan.conflicts {
        let columns = conflict
            .columns
            .iter()
            .map(|c| {
                format!(
                    "{}: local {} vs source {}",
                    escape_name(&c.column),
                    escape_name(c.local.as_deref().unwrap_or("")),
                    escape_name(c.source.as_deref().unwrap_or(""))
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "  row {} ({}={}) page:{}/shape:{} — {columns}",
            conflict.row_id,
            escape_name(&plan.key_column),
            escape_name(&conflict.key),
            conflict.page,
            conflict.shape
        );
    }
    if !plan.added.is_empty() {
        println!("added: {} row(s)", plan.added.len());
        for add in &plan.added {
            println!(
                "  row {} ({}={})",
                add.row_id,
                escape_name(&plan.key_column),
                escape_name(&add.key)
            );
        }
    }
    if !plan.removed.is_empty() {
        println!("removed: {} row(s)", plan.removed.len());
        for rm in &plan.removed {
            println!(
                "  row {} ({}={})",
                rm.row_id,
                escape_name(&plan.key_column),
                escape_name(&rm.key)
            );
        }
    }
    println!("unchanged: {} rows", plan.unchanged);
    if plan.unkeyed_fresh > 0 {
        println!(
            "unkeyed: {} fresh row(s) carry no {} — outside the diff",
            plan.unkeyed_fresh,
            escape_name(&plan.key_column)
        );
    }
    // The cache side of the same story: rows already sitting in the
    // snapshot without a key ride through verbatim — said so the
    // retained count cannot read as skipped fresh rows (CodeRabbit
    // round 2 on the W2.6 PR).
    if plan.unkeyed_cache > 0 {
        println!(
            "retained: {} cached row(s) carry no {} — outside the diff, kept as cached",
            plan.unkeyed_cache,
            escape_name(&plan.key_column)
        );
    }
    // The batch always applies — even a zero diff stamps
    // `TimeRefreshed`, which is the refresh's own meaning.
    ed.apply(plan.cmd)?;
    ed.save_as(out)?;
    println!("wrote: {}", escape_name(&out.display().to_string()));
    Ok(())
}

/// `dc data export <file> -o <out.csv|out.xlsx> [--recordset ID]`
/// (#605 W4.4, W4.5a) — the export direction: the recordset's cached
/// snapshot written back out, CSV or an Excel workbook by the
/// output's extension. The recordset is `--recordset`'s, or the
/// package's only one — the same resolution the other verbs use. The
/// export reads the SNAPSHOT the package carries (the cache the
/// refresh keeps current); it never re-reads the source — that is
/// refresh's act — and it mutates nothing, so the input is parsed,
/// not opened as an editor.
///
/// The report is the import report's own shape, so an export-read
/// pair reads the same at both ends:
///
/// ```text
/// recordset: 1
/// name: visio_basic_flowchart_test
/// rows: 8
/// columns: 6
/// wrote: out.csv
/// ```
pub fn run_export(file: &Path, out: &Path, recordset: Option<i64>) -> Result<()> {
    // The copy contract, same as every verb's: `-o` may not name the
    // input (or an alias of it) — the export writes a copy beside
    // the package, never over it. Resolved before anything opens.
    if same_file::is_same_file(file, out).unwrap_or(false) {
        bail!(
            "-o {} names the input file itself — the export writes a \
             copy; pick a different -o path",
            out.display()
        );
    }
    let doc = vsdx::parse::parse(file).with_context(|| format!("opening {}", file.display()))?;
    let id = resolve_recordset_id(doc.data_parts.as_ref(), recordset, file)?;
    let snap = dc_core::datalink::snapshot(&doc, id)?;
    let ext = out
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    // Stage BESIDE the target, then rename over it — the embed's own
    // crash discipline (a plain rename replaces a symlink at the
    // target; a crash mid-write leaves a staged file, never a
    // truncated `-o`).
    let dir = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut staged = tempfile::NamedTempFile::new_in(dir)
        .with_context(|| format!("staging the export beside {}", out.display()))?;
    match ext.as_deref() {
        Some("csv") => {
            let names: Vec<String> = snap.columns.iter().map(|c| c.name.clone()).collect();
            dc_data::to_csv(&names, &snap.rows, staged.as_file_mut())?;
        }
        // The workbook writer (W4.5a): the recordset's name rides the
        // worksheet, its numeric columns ride the workbook's own
        // typing — an exported workbook re-imports through W3.1 as
        // the recordset it came from.
        Some("xlsx") => {
            let columns: Vec<(String, bool)> = snap
                .columns
                .iter()
                .map(|c| (c.name.clone(), c.numeric))
                .collect();
            dc_data::to_xlsx(
                snap.name.as_deref().unwrap_or("Data"),
                &columns,
                &snap.rows,
                staged.as_file_mut(),
            )?;
        }
        _other => bail!(
            "cannot infer an export format from {} — use .csv or .xlsx",
            out.display()
        ),
    }
    staged
        .persist(out)
        .with_context(|| format!("moving the staged export onto {}", out.display()))?;
    println!("recordset: {id}");
    println!(
        "name: {}",
        escape_name(snap.name.as_deref().unwrap_or("(unnamed)"))
    );
    println!("rows: {}", snap.rows.len());
    println!("columns: {}", snap.columns.len());
    println!("wrote: {}", escape_name(&out.display().to_string()));
    Ok(())
}

/// One read recordset as the refresh engine's input: columns and
/// rendered cells, `Value::Empty` (the reader's absent cell) mapping
/// to the ADO null and every other value to its rendered text — the
/// same mapping the embed authoring writes, so a fresh cell and its
/// cached form compare as texts.
fn fresh_source(recordset: &Recordset) -> dc_core::datalink::FreshSource {
    dc_core::datalink::FreshSource {
        columns: recordset.columns.iter().map(|c| c.name.clone()).collect(),
        rows: recordset
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|cell| match cell {
                        dc_data::Value::Empty => None,
                        v => Some(v.render()),
                    })
                    .collect()
            })
            .collect(),
    }
}

/// Read one tier-1 source file and render it as the refresh
/// engine's input, with the wall-clock `TimeRefreshed` stamp
/// (#32 W2.8): the External Data window's Refresh shares the CLI
/// driver's reader and stamp through this one seam, so the window's
/// refresh behaves exactly like `dc data refresh` and dc-ui never
/// touches dc-data (the wasm-graph rule — the browser build keeps a
/// dc-data-free UI).
pub fn read_fresh_source(
    source: &Path,
    table: Option<&str>,
) -> Result<(dc_core::datalink::FreshSource, String)> {
    Ok((
        fresh_source(&read_source(source, table)?),
        dc_data::timestamp_now(),
    ))
}

/// Author one tier-1 source as the MODEL the UI's Quick Import
/// grafts into the open document (#604 W2.9a), through W2.2's own
/// writer: the recordset is authored standalone (`dc data import`'s
/// embed, baseless), saved in memory, and parsed back, so what the
/// UI grafts is exactly what the CLI's `-o` writes — the same seam
/// discipline as [`read_fresh_source`], dc-data kept out of the UI.
pub fn author_data_parts(source: &Path, table: Option<&str>) -> Result<vsdx::model::DataParts> {
    let recordset = read_source(source, table)?;
    let key = recordset
        .detect_key()
        .map(|i| recordset.columns[i].name.clone());
    let authored = dc_data::author(&recordset, key.as_deref(), &dc_data::timestamp_now())
        .with_context(|| format!("authoring the data parts for {}", recordset.name))?;
    let doc = vsdx::Document {
        authored_data: Some(AuthoredDataParts {
            recordsets_xml: authored.recordsets_xml,
            cache_xml: authored.cache_xml,
        }),
        ..vsdx::Document::default()
    };
    let mut bytes: Vec<u8> = Vec::new();
    vsdx::write::save_with(&doc, std::io::Cursor::new(&mut bytes))
        .context("serializing the standalone import package")?;
    vsdx::parse::parse_bytes(&bytes)?
        .data_parts
        .context("the authored package carries no data parts")
}

/// The recordset `--recordset` names, or the package's only one —
/// an ambiguous count is an error naming every candidate, never a
/// silent pick.
fn resolve_recordset_id(
    data: Option<&vsdx::model::DataParts>,
    recordset: Option<i64>,
    file: &Path,
) -> Result<i64> {
    if let Some(id) = recordset {
        return Ok(id);
    }
    let data = data.ok_or_else(|| {
        anyhow::anyhow!(
            "{} carries no data-linking parts — import a recordset first \
             (dc data import -o)",
            file.display()
        )
    })?;
    match data.recordsets.as_slice() {
        [one] => Ok(one.id),
        [] => bail!(
            "{} carries data parts but no recordset — re-import it",
            file.display()
        ),
        many => bail!(
            "{} carries {} recordsets — pass --recordset ID (one of: {})",
            file.display(),
            many.len(),
            many.iter()
                .map(|r| {
                    format!(
                        "{}: {}",
                        r.id,
                        escape_name(r.name.as_deref().unwrap_or("(unnamed)"))
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Author the recordset's two data parts and save them into `out` —
/// a copy of `base` when one is given (the tier-1 flow: import into
/// the drawing that will be linked), else a fresh minimal package.
fn embed(recordset: &Recordset, out: &Path, base: Option<&Path>, key: Option<&str>) -> Result<()> {
    // Resolve the key before touching the document: an unknown
    // `--key` is a source problem, not a package one.
    let key = match key {
        Some(name) => {
            if recordset.column_index(name).is_none() {
                bail!(
                    "--key {name:?} is not a column of the recordset {} \
                     (columns: {})",
                    recordset.name,
                    recordset
                        .columns
                        .iter()
                        .map(|c| c.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            Some(name.to_string())
        }
        None => recordset
            .detect_key()
            .map(|i| recordset.columns[i].name.clone()),
    };
    let mut doc = match base {
        Some(base) => {
            // The copy contract: `save` TRUNCATES its target, so `-o`
            // may not name the base itself (or a hardlink/symlink
            // alias of it) — the "base untouched" promise would
            // destroy the original instead of copying it.
            // `same_file` decides by file identity (dev/ino, the
            // Windows file index), not by path spelling; a missing
            // `-o` target is simply not the base yet.
            if same_file::is_same_file(base, out).unwrap_or(false) {
                bail!(
                    "-o {} names the base itself — the embed writes a \
                     copy; pick a different -o path",
                    out.display()
                );
            }
            vsdx::parse::parse(base)
                .with_context(|| format!("reading the base package {}", base.display()))?
        }
        None => {
            // A pageless shell — the CLI's test driver, not a
            // drawing Visio acceptance has been verified for (no
            // oracle bottle since 2026-11-09; the writer adds no
            // windows part to a document without pages). The tier-1
            // flow is `--base` into a real drawing, and the parts
            // are the corpus-pinned schema either way; opening THIS
            // output in Visio rides the same oracle round as the
            // `Checksum` question.
            vsdx::Document::default()
        }
    };
    let authored = dc_data::author(recordset, key.as_deref(), &dc_data::timestamp_now())
        .with_context(|| format!("authoring the data parts for {}", recordset.name))?;
    doc.authored_data = Some(AuthoredDataParts {
        recordsets_xml: authored.recordsets_xml,
        cache_xml: authored.cache_xml,
    });
    // Stage BESIDE the target, then rename over it: a plain rename
    // REPLACES a symlink sitting at the target instead of writing
    // through it — the swapped-symlink window the identity check
    // above cannot close on its own — and a crash mid-write leaves a
    // staged file to clean up, never a truncated `-o`.
    let dir = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut staged = tempfile::NamedTempFile::new_in(dir)
        .with_context(|| format!("staging the package beside {}", out.display()))?;
    vsdx::write::save_with(&doc, staged.as_file_mut())
        .with_context(|| format!("serializing the package for {}", out.display()))?;
    staged
        .persist(out)
        .with_context(|| format!("moving the staged package onto {}", out.display()))?;
    Ok(())
}

/// `--table` against a file source that has exactly one recordset is
/// a flag the import would silently drop — refuse it instead.
fn reject_table(source: &Path, table: Option<&str>, format: &str) -> Result<()> {
    if let Some(table) = table {
        bail!(
            "--table {table:?} does not apply to the {format} source {} \
             (the file is one recordset; --table picks a SQLite table or \
             an Excel worksheet)",
            source.display()
        );
    }
    Ok(())
}

/// Print the snapshot report — the stable surface W2–W4's tests and
/// the W2.8 External Data window report alike:
///
/// ```text
/// recordset: visio_basic_flowchart_test
/// rows: 8
/// columns: 6
///   Step_ID      number
///   Shape_Name   string
///   …
/// key: Step_ID
/// ```
///
/// Rows are counted, never dumped — a snapshot runs to a million
/// rows and the report is a summary, not a pager.
fn report(recordset: &Recordset) {
    println!("recordset: {}", escape_name(&recordset.name));
    println!("rows: {}", recordset.rows.len());
    println!("columns: {}", recordset.columns.len());
    // Align to the widest name, CAPPED: a header-only source can be
    // legal at the caps and still carry one ~1 MiB column name —
    // padding all 16,384 lines to that width would amplify a ~1 MiB
    // source into ~16 GiB of report. Names past the cap print
    // unpadded (each still appears once, at its own length). The
    // width is the ESCAPED length: the alignment follows what the
    // line actually shows.
    let width = recordset
        .columns
        .iter()
        .map(|c| escape_name(&c.name).len())
        .max()
        .unwrap_or(0)
        .min(32);
    for column in &recordset.columns {
        println!(
            "  {:<width$}  {}",
            escape_name(&column.name),
            match column.ty {
                dc_data::ColumnType::Number => "number",
                dc_data::ColumnType::String => "string",
            },
        );
    }
    // The detection is a SUGGESTION the author confirms (the corpus
    // PrimaryKey was author-picked) — say so when one is found, and
    // say what disqualifies the rest when nothing is.
    match recordset.detect_key() {
        Some(i) => println!("key: {}", escape_name(&recordset.columns[i].name)),
        None => println!("key: (none — no column is unique and non-empty)"),
    }
}

/// One name as one report line. Control characters are LEGAL in the
/// places names come from — RFC 4180 lets a quoted CSV header field
/// carry an embedded newline, a JSON key can encode one, and so can
/// a quoted SQLite identifier or a file stem — but printed raw they
/// split the line-oriented report, and a name like `x\nkey: other`
/// would FORGE a key line in the surface W2–W4's tests grep. Escape
/// them Rust-style at the print boundary; the snapshot model keeps
/// the source's exact bytes untouched. Ordinary names (no control
/// characters) print exactly as before.
fn escape_name(name: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // The rest of C0 plus DEL: never line-breaking, but just
            // as able to corrupt a terminal's rendering of a line.
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\u{{{:x}}}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recordset(id: i64, name: Option<&str>) -> vsdx::model::DataRecordSet {
        vsdx::model::DataRecordSet {
            id,
            name: name.map(str::to_string),
            ..Default::default()
        }
    }

    fn parts(recordsets: Vec<vsdx::model::DataRecordSet>) -> vsdx::model::DataParts {
        vsdx::model::DataParts {
            recordsets,
            ..Default::default()
        }
    }

    /// The `--recordset` default: the ONLY recordset is picked, an
    /// ambiguous count is refused naming every candidate, and a
    /// package without data parts says so naming the import step.
    #[test]
    fn recordset_default_picks_the_only_one_or_refuses() {
        let file = std::path::Path::new("pkg.vsdx");
        // --recordset always wins.
        let one = parts(vec![recordset(1, None)]);
        assert_eq!(resolve_recordset_id(Some(&one), Some(9), file).unwrap(), 9);
        // The only one is the default.
        let four = parts(vec![recordset(4, None)]);
        assert_eq!(resolve_recordset_id(Some(&four), None, file).unwrap(), 4);
        // No parts at all.
        let err = resolve_recordset_id(None, None, file)
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("carries no data-linking parts"), "{err}");
        assert!(err.contains("dc data import -o"), "{err}");
        // An ambiguous count names every candidate, by ID and name.
        let two = parts(vec![recordset(1, Some("first")), recordset(2, None)]);
        let err = resolve_recordset_id(Some(&two), None, file)
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("carries 2 recordsets"), "{err}");
        assert!(err.contains("1: first"), "{err}");
        assert!(err.contains("2: (unnamed)"), "{err}");
        // The empty case too.
        let none = parts(vec![]);
        let err = resolve_recordset_id(Some(&none), None, file)
            .err()
            .unwrap()
            .to_string();
        assert!(err.contains("no recordset"), "{err}");
    }
}
