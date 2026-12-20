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

use anyhow::{bail, Context as _, Result};
use dc_core::Editor;
use dc_data::Recordset;
use std::path::Path;
use vsdx::AuthoredDataParts;

/// `dc data import <source>` — import one tier-1 source as a
/// snapshot recordset, report it (W2.1), and with `-o` embed it in a
/// package (W2.2).
///
/// The extension selects the reader: `.csv`, `.json`, and
/// `.db`/`.sqlite`/`.sqlite3` (the last requiring `--table` — a
/// database holds several recordsets and Visio's model is that the
/// author picks one). A `--table` against a non-SQLite source is an
/// error, not a silent ignore — the report must reflect the flags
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
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let recordset = match ext.as_deref() {
        Some("csv") => {
            reject_table(source, table, "CSV")?;
            dc_data::from_csv(source)
        }
        Some("json") => {
            reject_table(source, table, "JSON")?;
            dc_data::from_json(source)
        }
        Some("db" | "sqlite" | "sqlite3") => match table {
            Some(table) => dc_data::from_sqlite(source, table),
            None => bail!(
                "a SQLite source needs --table to pick its recordset: {}",
                source.display()
            ),
        },
        _ => bail!(
            "cannot infer a source format from {} — use .csv, .json or .db/.sqlite/.sqlite3",
            source.display()
        ),
    }
    .with_context(|| format!("importing {}", source.display()))?;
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
             (a file is one recordset; --table picks a SQLite table)",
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
