//! dc — Tarahi command line.
//!
//! Subcommands:
//!   dc info      <file>              package/part inventory
//!   dc inspect   <file>              pages, shapes, resolved placement cells
//!   dc render    <file> -o out.svg   render every page to SVG
//!   dc roundtrip <file> -o out.vsdx  re-write the package from the model
//!   dc edit      <file> -o out.vsdx  apply undoable edits, save (M4)
//!   dc data      import <source>     data linking (#32): recordsets
//!   dc perf      <file>              wall-clock perf scenarios (#221):
//!                                    median-of-K runs, loadavg noise
//!                                    detection, --strict relative budgets

#[cfg(not(target_arch = "wasm32"))]
use dc::{data, perf};
use dc::{edit, export, roundtrip, svg};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(name = "dc", version, about = "Tarahi — Linux Visio (VSDX) toolchain")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

// Parsed once per process and immediately consumed; the size
// difference between the subcommand variants (Edit's flag set vs
// Info's single PathBuf) buys nothing worth boxing clap fields for.
#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)]
enum Cmd {
    /// Show OPC package inventory
    Info { file: PathBuf },
    /// Show the parsed document model
    Inspect { file: PathBuf },
    /// Validate a package and optionally repair it (#361): the
    /// Open-and-Repair diagnosis — OPC integrity, XML
    /// well-formedness, model references
    Validate {
        file: PathBuf,
        /// Emit a JSON report instead of text
        #[arg(long)]
        json: bool,
        /// Apply the safe repairs and write the fixed package here
        #[arg(long, value_name = "OUT")]
        repair: Option<PathBuf>,
    },
    /// Render pages to SVG
    Render {
        file: PathBuf,
        /// Output file (page N appends `-N` for multi-page docs)
        #[arg(short, long, default_value = "out.svg")]
        out: PathBuf,
        /// 1-based page number
        #[arg(long)]
        page: Option<usize>,
        /// Render the stencil's masters as a contact sheet instead of pages
        #[arg(long)]
        masters: bool,
    },
    /// Re-write the package from the parsed model (lossless round-trip)
    Roundtrip {
        file: PathBuf,
        /// Output package path
        #[arg(short, long, default_value = "out.vsdx")]
        out: PathBuf,
        /// Verify the result: part inventory, canonical XML of re-serialized
        /// parts, byte equality of untouched parts, model and render equality
        #[arg(long)]
        verify: bool,
    },
    /// Export pages to SVG / PNG / PDF (#35)
    Export {
        file: PathBuf,
        /// Output file; format comes from the extension (.svg/.png/.pdf).
        /// SVG/PNG write one file per page (`-N` suffix for multi-page);
        /// PDF merges every selected page into one file.
        #[arg(short, long, default_value = "out.svg")]
        out: PathBuf,
        /// Pages to export: 1-based, comma-separated ranges ("1,3-5");
        /// default is every page
        #[arg(long, value_name = "PAGES")]
        pages: Option<String>,
        /// Omit the white page fill (PNG gets a real alpha channel)
        #[arg(long)]
        transparent: bool,
        /// PNG raster density, pixels per inch
        #[arg(long, default_value_t = 96.0, value_name = "DPI")]
        dpi: f32,
    },
    /// Edit a document through the command layer (undo/redo history)
    Edit {
        file: PathBuf,
        /// Output package path
        #[arg(short, long, default_value = "edited.vsdx")]
        out: PathBuf,
        /// Set a cell value: TARGET NAME VALUE (e.g. page:0/shape:1 LineWeight 0.02)
        #[arg(long, num_args = 3, value_names = ["TARGET", "NAME", "VALUE"])]
        cell: Vec<String>,
        /// Set a cell formula: TARGET NAME FORMULA
        #[arg(long, num_args = 3, value_names = ["TARGET", "NAME", "FORMULA"])]
        formula: Vec<String>,
        /// Set a shape's text: TARGET TEXT
        #[arg(long, num_args = 2, value_names = ["TARGET", "TEXT"])]
        text: Vec<String>,
        /// Add a placeholder shape to a page (page ID)
        #[arg(long, value_name = "PAGE_ID")]
        add_shape: Vec<i64>,
        /// Remove a shape: PAGE_ID SHAPE_ID
        #[arg(long, num_args = 2, value_names = ["PAGE_ID", "SHAPE_ID"])]
        remove_shape: Vec<i64>,
        /// Append a page (name)
        #[arg(long, value_name = "NAME")]
        add_page: Vec<String>,
        /// Remove a page (page ID)
        #[arg(long, value_name = "PAGE_ID")]
        remove_page: Vec<i64>,
        /// Rename a page: PAGE_ID NEW_NAME
        #[arg(long, num_args = 2, value_names = ["PAGE_ID", "NEW_NAME"])]
        rename_page: Vec<String>,
        /// Move a page: FROM TO (1-based positions)
        #[arg(long, num_args = 2, value_names = ["FROM", "TO"])]
        move_page: Vec<usize>,
        /// Add a layer to a page: PAGE_ID NAME
        #[arg(long, num_args = 2, value_names = ["PAGE_ID", "NAME"])]
        add_layer: Vec<String>,
        /// Remove a layer row: PAGE_ID IX
        #[arg(long, num_args = 2, value_names = ["PAGE_ID", "IX"])]
        remove_layer: Vec<i64>,
        /// Rename a layer: PAGE_ID IX NEW_NAME
        #[arg(long, num_args = 3, value_names = ["PAGE_ID", "IX", "NEW_NAME"])]
        rename_layer: Vec<String>,
        /// Add a connection: OWNER FROM_SHEET FROM_CELL FROM_PART TO_SHEET TO_CELL TO_PART
        /// (OWNER is `page:N`, `master:N`, or a bare page ID)
        #[arg(long, num_args = 7, value_names = ["OWNER", "FROM_SHEET", "FROM_CELL", "FROM_PART", "TO_SHEET", "TO_CELL", "TO_PART"])]
        connect: Vec<String>,
        /// Remove a connection: OWNER INDEX
        #[arg(long, num_args = 2, value_names = ["OWNER", "INDEX"])]
        disconnect: Vec<String>,
        /// Undo the N most recent edits before saving (repeatable)
        #[arg(long, action = clap::ArgAction::Count)]
        undo: u8,
        /// Print the command history
        #[arg(long)]
        history: bool,
    },
    /// Data linking (#32): recordsets from external sources. A noun
    /// group per the W0 D2 decision — the recordset lifecycle
    /// (import → link → refresh → export) outgrows `dc edit`'s flat
    /// flag surface; the verbs land with their waves.
    #[cfg(not(target_arch = "wasm32"))]
    Data {
        #[command(subcommand)]
        cmd: DataCmd,
    },
    /// Wall-clock perf harness (#221): the document pipeline's
    /// scenarios (open, render, exports, save) timed median-of-K with
    /// load-average noise detection, and opt-in RELATIVE budgets
    /// against a recorded baseline run. The counter-based regression
    /// gates stay the CI contract; this reports milliseconds, not
    /// behavior, and numbers are host-specific.
    #[cfg(not(target_arch = "wasm32"))]
    Perf {
        file: PathBuf,
        /// Timed runs per scenario (the median is the headline
        /// number); one further untimed warm-up runs first
        #[arg(long, default_value_t = 5, value_name = "K")]
        runs: usize,
        /// The normalized 1-minute load average (loadavg / cpu count)
        /// above which a scenario is flagged noisy
        #[arg(long, default_value_t = 1.0, value_name = "LOAD")]
        load_threshold: f64,
        /// Write this run's medians as a baseline JSON file
        #[arg(long, value_name = "PATH")]
        save_baseline: Option<PathBuf>,
        /// Load a recorded baseline and report per-scenario drift
        #[arg(long, value_name = "PATH")]
        baseline: Option<PathBuf>,
        /// Enforce the budgets: exit 1 when a median exceeds its
        /// baseline × margin or the machine was loaded (requires
        /// --baseline)
        #[arg(long, requires = "baseline")]
        strict: bool,
        /// Budget margin: a median fails strict when it exceeds
        /// baseline × margin
        #[arg(long, default_value_t = 1.25, value_name = "M")]
        margin: f64,
        /// Emit one JSON document instead of the text report
        #[arg(long)]
        json: bool,
    },
}

/// The `dc data` verbs — one per lifecycle step, landed wave by wave.
/// Native-only with the whole `dc data` surface (dc-data has no
/// wasm32 build; the lib gates the module the same way).
#[derive(Subcommand)]
#[cfg(not(target_arch = "wasm32"))]
enum DataCmd {
    /// Import a source as a snapshot recordset and report it:
    /// columns, inferred types, key suggestion, row count (#32 W2.1);
    /// with -o, embed the recordset's data parts in a package (#32 W2.2)
    Import {
        /// Source file (.csv, .json, .xlsx, or .db/.sqlite/.sqlite3)
        source: PathBuf,
        /// The SQLite table or Excel worksheet to import (required
        /// for SQLite; an .xlsx with one visible worksheet needs none)
        #[arg(long, value_name = "TABLE")]
        table: Option<String>,
        /// Write a package carrying the recordset (fresh, or a copy
        /// of --base) instead of only reporting
        #[arg(short, long, value_name = "OUT")]
        out: Option<PathBuf>,
        /// The existing package -o embeds into (a copy; the base is
        /// untouched)
        #[arg(long, value_name = "BASE")]
        base: Option<PathBuf>,
        /// The primary-key column (default: the detected suggestion)
        #[arg(long, value_name = "COLUMN")]
        key: Option<String>,
    },
    /// Link recordset rows onto shapes by key (#32 W2.5) — the
    /// Automatic Link analog: every shape whose shape-data row
    /// (--match) keys exactly one cached row of the recordset gets
    /// the full binding batch (minted rows + RowMap), applied as ONE
    /// undoable step; the linked copy is written to -o
    Link {
        /// The linked package (a `dc data import -o` output carrying
        /// a recordset)
        file: PathBuf,
        /// Write the linked copy here (the input file is untouched)
        #[arg(short, long, value_name = "OUT")]
        out: PathBuf,
        /// The recordset to link (default: the package's only one)
        #[arg(long, value_name = "ID")]
        recordset: Option<i64>,
        /// The shape-data row NAME whose Value is matched against the
        /// recordset's primary key (e.g. Step_ID)
        #[arg(long = "match", value_name = "ROW")]
        match_row: String,
    },
    /// Refresh a linked recordset from its source (#32 W2.6) — the
    /// keyed diff: changed values write through to every bound shape
    /// as ONE undoable step, added/removed rows keep the bindings
    /// stable, TimeRefreshed stamped; the refreshed copy is written
    /// to -o (the input file is untouched). #32 W2.7: the conflict
    /// modes — a locally-edited binding is flagged RefreshConflict
    /// and kept (reconcile, the default) or replaced (overwrite-all)
    Refresh {
        /// The linked package to refresh
        file: PathBuf,
        /// The fresh source to diff against the cached snapshot
        /// (.csv, .json, .xlsx, or .db/.sqlite/.sqlite3) — the package
        /// stores no connection, so the refresh is told the source
        #[arg(long, value_name = "SOURCE")]
        source: PathBuf,
        /// The SQLite table or Excel worksheet to read (required for
        /// SQLite; an .xlsx with one visible worksheet needs none)
        #[arg(long, value_name = "TABLE")]
        table: Option<String>,
        /// Write the refreshed copy here
        #[arg(short, long, value_name = "OUT")]
        out: PathBuf,
        /// The recordset to refresh (default: the package's only one)
        #[arg(long, value_name = "ID")]
        recordset: Option<i64>,
        /// Refresh in overwrite-all mode and persist it on the
        /// recordset (RefreshOverwriteAll=1): local edits on changed
        /// cells are replaced
        #[arg(long)]
        overwrite_all: bool,
        /// Refresh in reconcile mode and persist it
        /// (RefreshOverwriteAll=0): locally-edited bindings are
        /// flagged RefreshConflict, not clobbered — the default when
        /// the recordset never chose a mode
        #[arg(long, conflicts_with = "overwrite_all")]
        reconcile: bool,
    },
    /// Export a recordset's cached snapshot back out (#605 W4.4/W4.5a)
    /// — the export direction: the rows the package carries (the
    /// cache the refresh keeps current) written as a source file, CSV
    /// or an Excel workbook by the -o extension; the source is never
    /// re-read and the input file is untouched
    Export {
        /// The package carrying the recordset
        file: PathBuf,
        /// Write the export here (.csv or .xlsx)
        #[arg(short, long, value_name = "OUT")]
        out: PathBuf,
        /// The recordset to export (default: the package's only one)
        #[arg(long, value_name = "ID")]
        recordset: Option<i64>,
    },
}

fn main() -> Result<()> {
    // Before ANY subcommand can measure or rasterize text: the
    // complex-script fallback face must sit in the lazily-built font
    // databases (#257 text-direction; PR #269 review — a CLI export of
    // RTL text used to raster without it because only dc-ui
    // registered it).
    dc::register_complex_script_faces();
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Info { file } => info(&file),
        Cmd::Inspect { file } => inspect(&file),
        Cmd::Validate { file, json, repair } => validate_cmd(&file, json, repair.as_deref()),
        Cmd::Render {
            file,
            out,
            page,
            masters,
        } => render(&file, &out, page, masters),
        Cmd::Roundtrip { file, out, verify } => roundtrip(&file, &out, verify),
        Cmd::Export {
            file,
            out,
            pages,
            transparent,
            dpi,
        } => run_export(&file, &out, pages.as_deref(), transparent, dpi),
        Cmd::Edit {
            file,
            out,
            cell,
            formula,
            text,
            add_shape,
            remove_shape,
            add_page,
            remove_page,
            rename_page,
            move_page,
            add_layer,
            remove_layer,
            rename_layer,
            connect,
            disconnect,
            undo,
            history,
        } => {
            let triples = |v: &[String]| -> Vec<(String, String, String)> {
                v.chunks(3)
                    .map(|c| (c[0].clone(), c[1].clone(), c[2].clone()))
                    .collect()
            };
            let pairs_i64 =
                |v: &[i64]| -> Vec<(i64, i64)> { v.chunks(2).map(|c| (c[0], c[1])).collect() };
            let parse = |s: &str, what: &str| -> Result<i64> {
                s.parse::<i64>()
                    .with_context(|| format!("{what}: {s:?} is not a number"))
            };
            let args = edit::EditArgs {
                cell: triples(&cell),
                formula: triples(&formula),
                text: text
                    .chunks(2)
                    .map(|c| (c[0].clone(), c[1].clone()))
                    .collect(),
                add_shape,
                remove_shape: pairs_i64(&remove_shape),
                add_page,
                remove_page,
                rename_page: rename_page
                    .chunks(2)
                    .map(|c| Ok((parse(&c[0], "PAGE_ID")?, c[1].clone())))
                    .collect::<Result<Vec<_>>>()?,
                move_page: move_page.chunks(2).map(|c| (c[0], c[1])).collect(),
                add_layer: add_layer
                    .chunks(2)
                    .map(|c| Ok((parse(&c[0], "PAGE_ID")?, c[1].clone())))
                    .collect::<Result<Vec<_>>>()?,
                remove_layer: pairs_i64(&remove_layer),
                rename_layer: rename_layer
                    .chunks(3)
                    .map(|c| Ok((parse(&c[0], "PAGE_ID")?, parse(&c[1], "IX")?, c[2].clone())))
                    .collect::<Result<Vec<_>>>()?,
                connect: connect
                    .chunks(7)
                    .map(|c| {
                        Ok(edit::ConnectSpec {
                            owner: edit::connect_owner(&c[0])?,
                            from_sheet: parse(&c[1], "FROM_SHEET")?,
                            from_cell: c[2].clone(),
                            from_part: parse(&c[3], "FROM_PART")?,
                            to_sheet: parse(&c[4], "TO_SHEET")?,
                            to_cell: c[5].clone(),
                            to_part: parse(&c[6], "TO_PART")?,
                        })
                    })
                    .collect::<Result<Vec<_>>>()?,
                disconnect: disconnect
                    .chunks(2)
                    .map(|c| Ok((edit::connect_owner(&c[0])?, parse(&c[1], "INDEX")?)))
                    .collect::<Result<Vec<_>>>()?,
                undo_count: undo,
                print_history: history,
            };
            edit::run(&file, &out, args)
        }
        #[cfg(not(target_arch = "wasm32"))]
        Cmd::Data { cmd } => match cmd {
            DataCmd::Import {
                source,
                table,
                out,
                base,
                key,
            } => data::run_import(
                &source,
                table.as_deref(),
                out.as_deref(),
                base.as_deref(),
                key.as_deref(),
            ),
            DataCmd::Link {
                file,
                out,
                recordset,
                match_row,
            } => data::run_link(&file, &out, recordset, &match_row),
            DataCmd::Refresh {
                file,
                source,
                table,
                out,
                recordset,
                overwrite_all,
                reconcile,
            } => data::run_refresh(
                &file,
                &source,
                table.as_deref(),
                &out,
                recordset,
                if overwrite_all {
                    Some(dc_core::datalink::RefreshMode::OverwriteAll)
                } else if reconcile {
                    Some(dc_core::datalink::RefreshMode::Reconcile)
                } else {
                    None
                },
            ),
            DataCmd::Export {
                file,
                out,
                recordset,
            } => data::run_export(&file, &out, recordset),
        },
        #[cfg(not(target_arch = "wasm32"))]
        Cmd::Perf {
            file,
            runs,
            load_threshold,
            save_baseline,
            baseline,
            strict,
            margin,
            json,
        } => perf_cmd(
            &file,
            PerfArgs {
                runs,
                load_threshold,
                save_baseline: save_baseline.as_deref(),
                baseline: baseline.as_deref(),
                strict,
                margin,
                json,
            },
        ),
    }
}

fn info(path: &Path) -> Result<()> {
    // #279: a 0-byte file is Visio's empty placeholder (it opens as a
    // new document), not a broken archive — the raw inventory is
    // simply empty, so say that instead of raising a zip error.
    if std::fs::metadata(path).is_ok_and(|m| m.len() == 0) {
        println!(
            "OPC package: {} (0 bytes — empty placeholder, no parts; opens as a new document)",
            path.display()
        );
        return Ok(());
    }
    let pkg = vsdx::Package::open(path).with_context(|| format!("opening {}", path.display()))?;
    println!("OPC package: {}", path.display());
    for name in pkg.part_names() {
        let ct = pkg.content_type_of(name).unwrap_or_default();
        println!("  {name:<50} {ct}");
    }
    Ok(())
}

fn inspect(path: &Path) -> Result<()> {
    let doc = vsdx::parse::parse(path).with_context(|| format!("opening {}", path.display()))?;
    println!(
        "document: {} page(s), {} master(s), {} stylesheet(s), {} color(s)",
        doc.pages.len(),
        doc.masters.len(),
        doc.stylesheets.len(),
        doc.colors.len()
    );
    for m in &doc.masters {
        println!(
            "  master {} {:?} ({} root shape(s)) [{}]",
            m.id,
            m.name_u.as_deref().unwrap_or("-"),
            m.shapes.len(),
            m.part
        );
    }
    // Visio order (#435): foreground pages listed (and numbered)
    // first, background pages after — a background stored ahead of the
    // drawing in `pages.xml` is not page 1.
    for (i, idx) in doc.visio_page_order().into_iter().enumerate() {
        let page = &doc.pages[idx];
        let w = page
            .sheet()
            .and_then(|s| s.cell("PageWidth"))
            .and_then(|c| c.numeric());
        let h = page
            .sheet()
            .and_then(|s| s.cell("PageHeight"))
            .and_then(|c| c.numeric());
        let kind = if page.is_background() {
            "background"
        } else {
            "foreground"
        };
        println!(
            "page {} ({}): {:?} — {:?} × {:?} in, {} top-level shape(s), {}",
            i + 1,
            page.name,
            page.part,
            w.unwrap_or(0.0),
            h.unwrap_or(0.0),
            page.shapes.len(),
            kind
        );
        for s in &page.shapes {
            print_shape(&doc, s, &[], 2);
        }
    }
    Ok(())
}

/// The Open-and-Repair diagnosis as a CLI (#361): print the
/// validator's report (text or `--json`), optionally apply the safe
/// repairs with `--repair OUT` and re-validate the result. Exit code
/// 1 when error-severity diagnostics remain in whatever report the
/// command ends on (the repaired one when `--repair` wrote a file).
fn validate_cmd(path: &Path, json: bool, repair: Option<&Path>) -> Result<()> {
    // ONE read of the input (CodeRabbit round 3): the report and the
    // repair see the same bytes even if the file changes underneath.
    // The read is BOUNDED at 1 GiB on the bytes actually read
    // (round 4) — an over-limit file is rejected without first
    // landing whole in memory. An unreadable input is a DIAGNOSTIC,
    // not a bare error (round 5): --json callers get their one
    // document, and no repair is attempted.
    let bytes = match vsdx::validate::read_package_bytes(path) {
        Ok(bytes) => bytes,
        Err(message) => {
            let diags = vec![vsdx::validate::Diagnostic {
                rule_id: "io-read",
                severity: vsdx::validate::Severity::Error,
                part: String::new(),
                message,
            }];
            if json {
                print_validate_json(&diags);
            } else {
                print_validate_report(path, &diags);
            }
            std::process::exit(1);
        }
    };
    let diags = vsdx::validate::validate_bytes(&bytes);
    let remaining; // post-repair report, when --repair wrote one
    let final_diags;
    if !json {
        print_validate_report(path, &diags);
    }
    if let Some(out) = repair {
        let (fixed, applied) = vsdx::validate::repair_package(&bytes);
        // --json keeps stdout ONE parseable document (the FINAL
        // report array, printed below): the repair chatter goes to
        // stderr beside it.
        let note = |message: String| {
            if json {
                eprintln!("{message}");
            } else {
                println!("{message}");
            }
        };
        if !applied.is_empty() {
            // Publish only on a complete write (CodeRabbit round 3),
            // through a PRIVATE staging file (round 4): a fixed
            // `.repair.tmp` name would collide between two repairs
            // of the same OUT (one renames it while the other is
            // still writing) and truncate a pre-existing file. The
            // staging name is SHORT and OUT-independent (round 7):
            // suffixing OUT's own basename breaks a 255-byte name.
            // Exclusive create keeps it this invocation's own; any
            // failure removes it — OUT is never left beside a
            // stray or partial copy.
            let dir = out
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let staging = dir.join(format!(".dc-repair-{}.tmp", std::process::id()));
            let publish = (|| -> std::io::Result<()> {
                let mut staged = create_private(&staging)?;
                // Exclusively created — ours from here (CodeRabbit
                // round 5): cleanup is armed only NOW, so a create
                // failure (a concurrent invocation's staging file)
                // never removes a file this invocation did not
                // create.
                let written = (|| -> std::io::Result<()> {
                    // Access rules on Windows (#492): the staging
                    // file is created user-only FROM CREATION
                    // (create_private) — nothing is ever wider than
                    // that, and the bytes below land behind those
                    // rules. An existing OUT's own rules are copied
                    // ON here, before the bytes, so publishing keeps
                    // exactly them (stage_windows_access, best effort
                    // Unix-style). Unix needs nothing — create_private
                    // opens 0600 — and narrows to OUT's owner bits
                    // after the write, below.
                    #[cfg(windows)]
                    stage_windows_access(out, staged.file.as_ref().expect("the staging handle"));
                    std::io::Write::write_all(
                        staged.file.as_mut().expect("the staging handle"),
                        &fixed,
                    )?;
                    // Access controls land AFTER the successful write
                    // (round 8; round 9 narrowed what is copied):
                    // staging stays 0600 while the bytes land, and the
                    // published file keeps OUT's OWNER bits only.
                    // Group/other bits are never carried onto a file
                    // this invocation created — and neither are the
                    // POSIX ACL entries a directory can graft onto new
                    // files, which a chmod that raises the group bits
                    // would re-arm (the ACL mask). A repaired file that
                    // comes out tighter than its predecessor is the
                    // safe direction; sharing can be re-granted
                    // deliberately.
                    #[cfg(unix)]
                    if let Ok(out_meta) = std::fs::metadata(out) {
                        use std::os::unix::fs::PermissionsExt;
                        let owner = out_meta.permissions().mode() & 0o700;
                        staged
                            .file
                            .as_ref()
                            .expect("the staging handle")
                            .set_permissions(std::fs::Permissions::from_mode(owner))?;
                    }
                    // Both platforms close the write handle before the
                    // rename: the Windows creation handle is exclusive,
                    // and the rename opens the source itself. The
                    // Windows cleanup handle stays open — its sharing
                    // modes include FILE_SHARE_DELETE, which is exactly
                    // what that open asks for.
                    staged.file.take();
                    std::fs::rename(&staging, out)
                })();
                if written.is_err() {
                    // The copied rules can deny DELETE (a restrictive
                    // OUT), and Windows then refuses BOTH the rename
                    // and any later path-based removal — the cleanup
                    // goes through the retained cleanup handle instead
                    // (opened with DELETE before any rule change), so
                    // OUT is still never left beside a stray or partial
                    // copy (CodeRabbit round on #662).
                    drop(staged.file.take());
                    #[cfg(windows)]
                    if let Some(cleanup) = staged.cleanup.take() {
                        cleanup.delete_now();
                    }
                    let _ = std::fs::remove_file(&staging);
                }
                written
            })();
            if let Err(e) = publish {
                // A publication failure still reports in the SELECTED
                // format (round 6): the original diagnostics plus an
                // output-error diagnostic — `--json` callers get
                // their one document instead of empty stdout beside
                // a stderr error.
                let mut report = diags.clone();
                report.push(vsdx::validate::Diagnostic {
                    rule_id: "output-write",
                    severity: vsdx::validate::Severity::Error,
                    part: out.display().to_string(),
                    message: format!("cannot publish the repaired package: {e}"),
                });
                if json {
                    print_validate_json(&report);
                } else {
                    print_validate_report(path, &report);
                }
                std::process::exit(1);
            }
            note(String::new());
            note(format!(
                "repairs applied ({}), wrote {}:",
                applied.len(),
                out.display()
            ));
            for r in &applied {
                note(format!("  [{}] {}: {}", r.rule_id, r.part, r.message));
            }
            remaining = vsdx::validate::validate_bytes(&fixed);
            note(format!(
                "remaining after repair: {} error(s), {} warning(s)",
                remaining
                    .iter()
                    .filter(|d| d.severity == vsdx::validate::Severity::Error)
                    .count(),
                remaining
                    .iter()
                    .filter(|d| d.severity == vsdx::validate::Severity::Warning)
                    .count()
            ));
            // List WHAT remains (round 6): a dropped page leaves the
            // index's rId unresolved, and a count alone cannot name
            // the new warning.
            for d in &remaining {
                note(validate_diag_line(d));
            }
            final_diags = &remaining;
        } else {
            note(String::new());
            note(format!(
                "no safe repairs apply; {} left unwritten",
                out.display()
            ));
            final_diags = &diags;
        }
    } else {
        final_diags = &diags;
    }
    if json {
        print_validate_json(final_diags);
    }
    if final_diags
        .iter()
        .any(|d| d.severity == vsdx::validate::Severity::Error)
    {
        std::process::exit(1);
    }
    Ok(())
}

/// The JSON report: one array of the diagnostics that decide the
/// exit code (post-repair when `--repair` wrote a file).
fn print_validate_json(diags: &[vsdx::validate::Diagnostic]) {
    use std::fmt::Write as _;
    let mut out = String::from("[");
    for (i, d) in diags.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            r#"{{"rule_id":"{}","severity":"{}","part":"{}","message":"{}"}}"#,
            json_escape(d.rule_id),
            d.severity.as_str(),
            json_escape(&d.part),
            json_escape(&d.message)
        );
    }
    out.push(']');
    println!("{out}");
}

/// The text report: a one-line summary, then one line per
/// diagnostic — severity, rule, part, message.
fn print_validate_report(path: &Path, diags: &[vsdx::validate::Diagnostic]) {
    let errors = diags
        .iter()
        .filter(|d| d.severity == vsdx::validate::Severity::Error)
        .count();
    let warnings = diags
        .iter()
        .filter(|d| d.severity == vsdx::validate::Severity::Warning)
        .count();
    if diags.is_empty() {
        println!(
            "package: {} — clean (OPC package, XML well-formedness, model references)",
            path.display()
        );
        return;
    }
    println!(
        "package: {} — {errors} error(s), {warnings} warning(s)",
        path.display()
    );
    for d in diags {
        println!("{}", validate_diag_line(d));
    }
}

/// One diagnostic as a text line — severity, rule, part, message
/// (shared by the report and the post-repair listing, round 6).
fn validate_diag_line(d: &vsdx::validate::Diagnostic) -> String {
    let part = if d.part.is_empty() {
        "(package)"
    } else {
        &d.part
    };
    format!(
        "{:<7} [{}] {}: {}",
        d.severity.as_str(),
        d.rule_id,
        part,
        d.message
    )
}

/// The staging write: the file handle (`None` once closed for the
/// rename) and, on Windows, the cleanup handle that keeps the DELETE
/// right across rule changes (see `create_private`).
struct Staging {
    file: Option<std::fs::File>,
    #[cfg(windows)]
    cleanup: Option<StagingCleanup>,
}

/// The cleanup-capable handle, opened with DELETE right after
/// creation — the creation default grants it — so the DELETE right
/// survives any later rule change; its sharing modes include
/// FILE_SHARE_DELETE, so the publication rename can still open the
/// file while it is held. `delete_now` marks the delete disposition
/// and drops the handle: the kernel removes the file at close,
/// without a path-based permission check (CodeRabbit round on #662:
/// OUT's copied rules can deny DELETE, and then the rename fails AND
/// `remove_file` fails, leaving the staging file — a stray repaired
/// copy — behind).
#[cfg(windows)]
struct StagingCleanup {
    handle: std::fs::File,
}

#[cfg(windows)]
impl StagingCleanup {
    fn delete_now(self) {
        use std::os::windows::io::AsRawHandle as _;

        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::{
            FileDispositionInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO,
        };

        let info = FILE_DISPOSITION_INFO { DeleteFile: 1 };
        unsafe {
            let _ = SetFileInformationByHandle(
                HANDLE(self.handle.as_raw_handle()),
                FileDispositionInfo,
                std::ptr::addr_of!(info).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            );
        }
        // `self` drops here: the handle closes and the kernel removes
        // the marked file.
    }
}

/// Exclusive-create a staging file — 0600 on Unix (round 7): a
/// default-mode staging file replacing a restrictive OUT would
/// WIDEN who can read the repaired drawing. On Windows the private
/// default (the current user only) rides the CreateFileW security
/// attributes — the file is user-only FROM CREATION (CodeRabbit round
/// on #662): opening it std-style first left a window under the
/// staging directory's inherited access where excluded users could
/// open the file, and the repaired bytes then reach that handle.
/// Nothing is ever published wider than the creation default: an
/// existing OUT's own rules are copied ON afterwards by
/// stage_windows_access. The write handle carries WRITE_DAC so that
/// copy can change the DACL, and the cleanup handle carries DELETE so
/// a failed publication can still remove the file once OUT's rules
/// deny it.
fn create_private(path: &Path) -> std::io::Result<Staging> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
        Ok(Staging { file: Some(file) })
    }
    #[cfg(windows)]
    {
        use std::iter::once;
        use std::os::windows::ffi::OsStrExt as _;
        use std::os::windows::io::FromRawHandle as _;

        use windows::core::PCWSTR;
        use windows::Win32::Security::{
            InitializeSecurityDescriptor, SetSecurityDescriptorDacl, PSECURITY_DESCRIPTOR,
            SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR,
        };
        use windows::Win32::Storage::FileSystem::{
            CreateFileW, CREATE_NEW, DELETE, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE,
            FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        };

        // Access: the standard read-write mask rides WRITE_DAC (#492)
        // — the DACL copy of stage_windows_access goes through this
        // handle, and SetSecurityInfo refuses a DACL change on a
        // handle without that right.
        const GENERIC_READ: u32 = 0x8000_0000;
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const WRITE_DAC: u32 = 0x0004_0000;
        // SECURITY_DESCRIPTOR_REVISION is fixed at 1 (it lives in
        // SystemServices; named here to spare the extra feature gate).
        const SECURITY_DESCRIPTOR_REVISION: u32 = 1;

        fn wide(path: &Path) -> Vec<u16> {
            path.as_os_str().encode_wide().chain(once(0)).collect()
        }

        let dacl = private_dacl_for_current_user()?;
        let mut descriptor = SECURITY_DESCRIPTOR::default();
        unsafe {
            InitializeSecurityDescriptor(
                PSECURITY_DESCRIPTOR(std::ptr::addr_of_mut!(descriptor).cast()),
                SECURITY_DESCRIPTOR_REVISION,
            )
            .map_err(|_| std::io::Error::last_os_error())?;
            SetSecurityDescriptorDacl(
                PSECURITY_DESCRIPTOR(std::ptr::addr_of_mut!(descriptor).cast()),
                true,
                Some(dacl.as_ptr().cast()),
                false,
            )
            .map_err(|_| std::io::Error::last_os_error())?;
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::addr_of_mut!(descriptor).cast(),
            bInheritHandle: false.into(),
        };
        let name = wide(path);
        // The write handle shares READ/WRITE/DELETE (CI round on
        // #662: an exclusive share mode forbids the very next open —
        // the cleanup handle below, and any path-based security read
        // while it is held — with ERROR_SHARING_VIOLATION). Sharing
        // modes grant nothing: every open still passes the DACL.
        // CREATE_NEW keeps the name exclusive.
        let handle = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                GENERIC_READ | GENERIC_WRITE | WRITE_DAC,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                Some(&attributes),
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .map_err(|_| std::io::Error::last_os_error())?;
        // The File owns the handle and closes it on drop.
        let file = unsafe { std::fs::File::from_raw_handle(handle.0 as _) };
        // The cleanup handle retains DELETE through any rule change;
        // its sharing modes let the publication rename open the file.
        // The creation default grants DELETE to the current user, so
        // this open succeeds wherever the creation did.
        let cleanup = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                DELETE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        };
        let cleanup = match cleanup {
            Ok(handle) => handle,
            Err(_) => {
                // The cleanup open failed — the created file would
                // outlive this call with no cleanup capability left,
                // so remove it now (the creation default grants the
                // current user DELETE; the write handle's sharing
                // allows the removal while it is open) before
                // reporting the error. last_os_error is still the
                // failed open's code — nothing ran in between.
                drop(file);
                let _ = std::fs::remove_file(path);
                return Err(std::io::Error::last_os_error());
            }
        };
        let cleanup = StagingCleanup {
            handle: unsafe { std::fs::File::from_raw_handle(cleanup.0 as _) },
        };
        Ok(Staging {
            file: Some(file),
            cleanup: Some(cleanup),
        })
    }
    #[cfg(not(any(unix, windows)))]
    {
        std::fs::File::create_new(path)
    }
}

/// Windows staging access (#492): `create_private` has already made
/// the staging file current-user-only FROM CREATION, so the bytes
/// land behind the rules they were always meant to have. An existing
/// OUT's own DACL is copied ONTO the file here, before any bytes are
/// written, so the published file keeps exactly the access rules OUT
/// had — PROTECTED, so the staging directory's inherited grants never
/// re-arm on top of OUT's restrictions (the widening the issue
/// reports). OWNER and GROUP are deliberately left out — the defect
/// here is access rules, and setting a foreign owner would fail the
/// whole copy for no access-rule gain.
///
/// Best effort, exactly like the Unix branch's owner-bits copy: when
/// OUT's rules would not read, or the copy fails, the file keeps the
/// private default from creation — never wider than OUT, tighter when
/// the copy fails; sharing can be re-granted deliberately (round 9's
/// direction).
#[cfg(windows)]
fn stage_windows_access(out: &Path, file: &std::fs::File) {
    use std::iter::once;
    use std::os::windows::ffi::OsStrExt as _;
    use std::os::windows::io::AsRawHandle as _;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, ERROR_SUCCESS, HANDLE, HLOCAL};
    use windows::Win32::Security::Authorization::{
        GetNamedSecurityInfoW, SetSecurityInfo, SE_FILE_OBJECT,
    };
    use windows::Win32::Security::ACL;
    use windows::Win32::Security::{
        DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(once(0)).collect()
    }

    if std::fs::metadata(out).is_err() {
        return; // a new OUT keeps the creation default
    }
    let handle = HANDLE(file.as_raw_handle());
    // PROTECTED: the copied rules are the WHOLE rule set — the
    // staging directory's inherited grants must never re-arm on top
    // of OUT's restrictions (the widening this fix removes).
    let protected = DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
    // GetNamedSecurityInfoW opens the name itself — feed it an
    // absolute path rather than trusting the process CWD.
    let target = std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf());
    let name = wide(&target);
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    unsafe {
        let read = GetNamedSecurityInfoW(
            PCWSTR(name.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut dacl),
            None,
            &mut descriptor,
        );
        if read == ERROR_SUCCESS && !dacl.is_null() {
            // Best effort (the doc comment): the outcome on failure is
            // the creation default — tighter, never wider.
            let _ = SetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                protected,
                None,
                None,
                Some(dacl),
                None,
            );
        }
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
    }
}

/// The private-by-default DACL: one allow ACE — full control for the
/// current user — the Windows direction of the Unix branch's 0600
/// (Administrators retain recovery through ownership, like root on
/// Unix). Sized to the on-disk ACL layout: the 4-byte ACE header and
/// the 4-byte mask precede the SID's own bytes, so the ACE occupies
/// `size_of::<ACCESS_ALLOWED_ACE>()` minus its `SidStart` member plus
/// the SID length. `Err` carries the token or ACL-construction
/// failure itself — the caller reports it rather than substituting an
/// unrelated error.
#[cfg(windows)]
fn private_dacl_for_current_user() -> std::io::Result<Vec<u32>> {
    use windows::Win32::Foundation::{CloseHandle, GENERIC_ALL, HANDLE};
    use windows::Win32::Security::{
        AddAccessAllowedAce, GetLengthSid, GetTokenInformation, InitializeAcl, TokenUser,
        ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, TOKEN_QUERY, TOKEN_USER,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
            .map_err(|_| std::io::Error::last_os_error())?;
        let read_user = || -> std::io::Result<Vec<u32>> {
            // Two-call GetTokenInformation: query, size, then read the
            // TOKEN_USER (the SID rides behind it in the same buffer).
            let mut len = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
            if len == 0 {
                return Err(std::io::Error::other(
                    "the process token would not size its user information",
                ));
            }
            // The u64 backing keeps the 8-byte alignment TOKEN_USER's
            // pointer member requires.
            let mut buffer = vec![0u64; len.div_ceil(8) as usize];
            GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                len,
                &mut len,
            )
            .map_err(|_| std::io::Error::last_os_error())?;
            let sid = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
            if sid.0.is_null() {
                return Err(std::io::Error::other(
                    "the process token carries no user SID",
                ));
            }
            let ace_size = std::mem::size_of::<ACCESS_ALLOWED_ACE>() as u32
                - std::mem::size_of::<u32>() as u32
                + GetLengthSid(sid);
            let acl_size = std::mem::size_of::<ACL>() as u32 + ace_size;
            // The u32 backing keeps the DWORD alignment the ACL layout
            // requires.
            let mut acl = vec![0u32; acl_size.div_ceil(4) as usize];
            let acl_ptr = acl.as_mut_ptr().cast::<ACL>();
            InitializeAcl(acl_ptr, acl_size, ACL_REVISION)
                .map_err(|_| std::io::Error::last_os_error())?;
            AddAccessAllowedAce(acl_ptr, ACL_REVISION, GENERIC_ALL.0, sid)
                .map_err(|_| std::io::Error::last_os_error())?;
            Ok(acl)
        };
        let result = read_user();
        let _ = CloseHandle(token);
        result
    }
}

#[cfg(all(test, windows))]
mod windows_staging {
    use super::*;

    /// The staging-privacy guarantee AT CREATION (CodeRabbit round on
    /// #662): create_private's file is current-user-only BEFORE any
    /// bytes are written — the private DACL rides CreateFileW's
    /// security attributes, so no later application is load-bearing
    /// for privacy. One allow ACE for the current user, inheritance
    /// cut; the published-file contract has its own CLI-level test
    /// (validate_repair_publishes_the_restricted_dacl_and_stages_
    /// private).
    #[test]
    fn create_private_is_user_only_before_any_bytes() {
        use std::os::windows::ffi::OsStrExt as _;

        use windows::core::PCWSTR;
        use windows::Win32::Foundation::{
            CloseHandle, LocalFree, ERROR_SUCCESS, GENERIC_READ, HANDLE, HLOCAL,
        };
        use windows::Win32::Security::Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT};
        use windows::Win32::Security::{
            EqualSid, GetAce, GetTokenInformation, TokenUser, ACL, DACL_SECURITY_INFORMATION,
            PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY, TOKEN_USER,
        };
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(".dc-repair-test.tmp");
        let staged = create_private(&path).unwrap();
        assert!(
            staged.file.as_ref().unwrap().metadata().unwrap().len() == 0,
            "the observation is pre-write"
        );

        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
            .expect("OpenProcessToken");
        // The buffer backs the token SID and outlives the comparison.
        let mut buffer: Vec<u64> = Vec::new();
        let sid = unsafe {
            let mut len = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
            buffer.resize(len.div_ceil(8) as usize, 0);
            GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                len,
                &mut len,
            )
            .expect("GetTokenInformation");
            (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid
        };
        unsafe { CloseHandle(token).expect("CloseHandle") };

        let name: Vec<u16> = std::path::absolute(&path)
            .unwrap_or_else(|_| path.to_path_buf())
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        let status = unsafe {
            GetNamedSecurityInfoW(
                PCWSTR(name.as_ptr()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(&mut dacl),
                None,
                &mut descriptor,
            )
        };
        assert_eq!(
            status, ERROR_SUCCESS,
            "GetNamedSecurityInfoW reads the staging file"
        );
        let (ace_count, ace_type, ace_mask, ace_sid) = unsafe {
            let acl = dacl.read();
            let mut ace: *mut core::ffi::c_void = std::ptr::null_mut();
            GetAce(dacl, 0, &mut ace).expect("GetAce");
            // ACCESS_ALLOWED_ACE layout: the 4-byte header (first byte
            // is the type), then the 4-byte mask, then the SID.
            let base = ace as *const u8;
            let ace_type = base.read();
            let ace_mask = (base.add(4) as *const u32).read();
            let ace_sid = PSID(base.add(8) as *mut core::ffi::c_void);
            (acl.AceCount, ace_type, ace_mask, ace_sid)
        };
        assert_eq!(ace_count, 1, "exactly the one private rule at creation");
        const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
        const FILE_READ_DATA: u32 = 0x0001;
        assert_eq!(
            ace_type, ACCESS_ALLOWED_ACE_TYPE,
            "the rule is an allow ACE"
        );
        assert!(
            ace_mask & GENERIC_READ.0 != 0 || ace_mask & FILE_READ_DATA != 0,
            "the rule grants reading (mask {ace_mask:#010x})"
        );
        unsafe { EqualSid(ace_sid, sid).expect("the rule is the current user's") };
        let _ = unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
    }

    /// The retained-DELETE mechanism (CodeRabbit round on #662): the
    /// OUT-copy can strip DELETE from the staging file, and the
    /// cleanup handle — opened with DELETE before any rule change —
    /// must still remove it through the delete disposition. The
    /// CLI-level version of this scenario cannot run: a rename or
    /// removal also succeeds through FILE_DELETE_CHILD on the parent
    /// directory, which every temp dir grants, so the failure mode
    /// the mechanism answers is only observable handle-locally.
    #[test]
    fn cleanup_handle_deletes_through_copied_rules() {
        use std::os::windows::io::AsRawHandle as _;

        use windows::Win32::Foundation::{GENERIC_READ, HANDLE};
        use windows::Win32::Security::Authorization::{SetSecurityInfo, SE_FILE_OBJECT};
        use windows::Win32::Security::ACL;
        use windows::Win32::Security::{
            AddAccessAllowedAce, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
        };

        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(".dc-repair-test.tmp");
        let mut staged = create_private(&path).unwrap();
        // Mimic the OUT-copy: a protected, read-only DACL applied
        // through the write handle's WRITE_DAC. The SID's buffer stays
        // bound for the whole block — the SID points into it.
        {
            use windows::Win32::Security::ACL_REVISION;
            let (_buffer, sid) = private_sid_for_test();
            let ace_size = std::mem::size_of::<windows::Win32::Security::ACCESS_ALLOWED_ACE>()
                as u32
                - std::mem::size_of::<u32>() as u32
                + unsafe { windows::Win32::Security::GetLengthSid(sid) };
            let acl_size = std::mem::size_of::<ACL>() as u32 + ace_size;
            let mut acl = vec![0u32; acl_size.div_ceil(4) as usize];
            let acl_ptr = acl.as_mut_ptr().cast::<ACL>();
            unsafe {
                windows::Win32::Security::InitializeAcl(acl_ptr, acl_size, ACL_REVISION)
                    .expect("InitializeAcl");
                windows::Win32::Security::AddAccessAllowedAce(
                    acl_ptr,
                    ACL_REVISION,
                    GENERIC_READ.0,
                    sid,
                )
                .expect("AddAccessAllowedAce");
                let _ = SetSecurityInfo(
                    HANDLE(
                        staged
                            .file
                            .as_ref()
                            .expect("the staging handle")
                            .as_raw_handle(),
                    ),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    None,
                    None,
                    Some(acl.as_ptr().cast()),
                    None,
                );
            }
        }
        // Close the write handle (the publication flow does before the
        // rename), then clean up through the retained handle.
        staged.file.take();
        let cleanup = staged.cleanup.take().expect("the cleanup handle");
        cleanup.delete_now();
        assert!(
            std::fs::metadata(&path).is_err(),
            "the staged file is gone through the retained DELETE handle"
        );
    }

    /// The current user's SID and its backing buffer for the tests
    /// above — the SID points into the buffer; keep both alive
    /// together.
    fn private_sid_for_test() -> (Vec<u64>, windows::Win32::Security::PSID) {
        use windows::Win32::Foundation::{CloseHandle, HANDLE};
        use windows::Win32::Security::{
            GetTokenInformation, TokenUser, PSID, TOKEN_QUERY, TOKEN_USER,
        };
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
            .expect("OpenProcessToken");
        let mut buffer: Vec<u64> = Vec::new();
        let sid = unsafe {
            let mut len = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut len);
            buffer.resize(len.div_ceil(8) as usize, 0);
            GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                len,
                &mut len,
            )
            .expect("GetTokenInformation");
            (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid
        };
        unsafe { CloseHandle(token).expect("CloseHandle") };
        (buffer, sid)
    }
}

/// Escape a string for a JSON string literal (the CLI's `--json`
/// report is emitted without a JSON dependency).
fn json_escape(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// The parsed `dc perf` flags (kept off the argument list — the
/// handler already takes the document path).
#[cfg(not(target_arch = "wasm32"))]
struct PerfArgs<'a> {
    runs: usize,
    load_threshold: f64,
    save_baseline: Option<&'a Path>,
    baseline: Option<&'a Path>,
    strict: bool,
    margin: f64,
    json: bool,
}

/// The #221 wall-clock harness as a CLI: the document pipeline's
/// scenarios timed median-of-K with `/proc/loadavg` noise detection,
/// so the harness runs outside `cargo test` and reuses dc's document
/// loading without the GUI shell. Budgets are RELATIVE (a recorded
/// baseline run × a margin), never absolute — numbers are
/// host-specific by nature.
#[cfg(not(target_arch = "wasm32"))]
fn perf_cmd(path: &Path, args: PerfArgs<'_>) -> Result<()> {
    if args.runs == 0 {
        bail!("--runs must be at least 1, got 0");
    }
    if !args.load_threshold.is_finite() || args.load_threshold < 0.0 {
        bail!(
            "--load-threshold must be a finite non-negative number, got {}",
            args.load_threshold
        );
    }
    if !args.margin.is_finite() || args.margin <= 0.0 {
        bail!(
            "--margin must be a positive finite number, got {}",
            args.margin
        );
    }
    // Parsed once upfront for scenario setup and the report header;
    // the `open` scenario alone re-parses fresh on every run.
    let doc = vsdx::parse::parse(path).with_context(|| format!("opening {}", path.display()))?;
    if doc.pages.is_empty() {
        bail!("document has no pages");
    }
    // Visio page order (#435): foregrounds first, like every surface.
    let order = doc.visio_page_order();
    let shapes = order
        .iter()
        .map(|&i| count_shapes(&doc.pages[i].shapes))
        .sum::<usize>();

    let bench = perf::Bench {
        runs: args.runs,
        load_threshold: args.load_threshold,
    };
    // Exports and saves land in a scratch dir that goes away with the
    // run — the timing is the artifact, not the files.
    let scratch = tempfile::tempdir().context("creating the perf scratch directory")?;
    let out_png = scratch.path().join("perf.png");
    let out_pdf = scratch.path().join("perf.pdf");
    let out_vsdx = scratch.path().join("perf.vsdx");
    let opts = export::Options {
        transparent: false,
        png_dpi: 96.0,
    };
    let indices: Vec<usize> = (0..doc.pages.len()).collect();
    let pages: Vec<&vsdx::Page> = order.iter().map(|&i| &doc.pages[i]).collect();

    let mut samples = Vec::new();
    // Package → model, cold each run (the full `open` a surface pays).
    samples.push(perf::bench("open", &bench, || {
        vsdx::parse::parse(path)?;
        Ok(())
    })?);
    // The renderer's own output, every page (what `dc render` pays).
    samples.push(perf::bench("render-svg", &bench, || {
        for page in &pages {
            svg::render_page(&doc, page)?;
        }
        Ok(())
    })?);
    // The export drivers the GUI's backstage shares (#35): raster at
    // 96 dpi and the merged vector PDF. The PNG driver can reduce the
    // density when a page exceeds the raster memory ceiling and says
    // so in its notes — the last run's notes are kept and reported
    // OUTSIDE the timed window, so a reduced-workload run never
    // advertises itself as the full 96-dpi scenario (#594 review).
    let mut png_notes: Vec<String> = Vec::new();
    samples.push(perf::bench("export-png", &bench, || {
        let (_, notes) =
            export::write_document(&doc, &out_png, &indices, export::Format::Png, &opts)?;
        png_notes = notes;
        Ok(())
    })?);
    samples.push(perf::bench("export-pdf", &bench, || {
        export::write_document(&doc, &out_pdf, &indices, export::Format::Pdf, &opts)?;
        Ok(())
    })?);
    // The v0.2 write path `dc roundtrip` pays.
    samples.push(perf::bench("save", &bench, || {
        vsdx::write::save(&doc, &out_vsdx)?;
        Ok(())
    })?);

    let baseline = match args.baseline {
        Some(p) => Some(perf::load_baseline(p)?),
        None => None,
    };
    let budget_list = baseline
        .as_ref()
        .map(|b| perf::budgets(&samples, b, args.margin));
    let failures = budget_list
        .as_ref()
        .map(|l| perf::strict_failures(l))
        .unwrap_or_default();
    let strict_failed = args.strict && !failures.is_empty();

    if args.json {
        print_perf_json(
            path,
            order.len(),
            shapes,
            args.runs,
            args.load_threshold,
            &samples,
            budget_list.as_deref(),
            args.strict,
            strict_failed,
            &png_notes,
        );
    } else {
        print_perf_report(
            path,
            order.len(),
            shapes,
            args.runs,
            args.load_threshold,
            &samples,
            budget_list.as_deref(),
            args.margin,
            &png_notes,
        );
    }
    if let Some(p) = args.save_baseline {
        perf::save_baseline(p, &samples)?;
        let note = format!(
            "baseline written to {} ({} scenarios)",
            p.display(),
            samples.len()
        );
        if args.json {
            eprintln!("{note}"); // stdout stays ONE JSON document
        } else {
            println!("{note}");
        }
    }
    if args.strict {
        if strict_failed {
            eprintln!(
                "strict budgets FAILED ({} of {} scenarios):",
                failures.len(),
                samples.len()
            );
            for line in &failures {
                eprintln!("  {line}");
            }
            // exit() runs no destructors — drop the scratch dir by
            // hand so a failed run leaves no perf.png/pdf/vsdx behind
            // in /tmp (the Ok path drops it on return).
            drop(scratch);
            std::process::exit(1);
        }
        let note = "strict budgets: all scenarios within the margin on a quiet machine";
        if args.json {
            eprintln!("{note}");
        } else {
            println!("{note}");
        }
    }
    Ok(())
}

/// The text report: a header with the noise observation, one row per
/// scenario, and — against a baseline — the drift and the verdicts.
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
fn print_perf_report(
    path: &Path,
    pages: usize,
    shapes: usize,
    runs: usize,
    load_threshold: f64,
    samples: &[perf::ScenarioResult],
    budget_list: Option<&[perf::Budget]>,
    margin: f64,
    png_notes: &[String],
) {
    println!(
        "dc perf {} — {} page(s), {} shape(s), {} runs/scenario (+1 warm-up, untimed)",
        path.display(),
        pages,
        shapes,
        runs
    );
    let observed = samples.iter().any(|s| s.max_load1.is_some());
    let noise_note = if observed {
        let max_load = samples
            .iter()
            .filter_map(|s| s.max_load1)
            .fold(0.0, f64::max);
        let noisy = samples.iter().filter(|s| s.noisy).count();
        let verdict = if noisy == 0 {
            "quiet".to_string()
        } else {
            format!("{noisy} scenario(s) NOISY — medians suspect")
        };
        format!("max 1-min load {max_load:.2} — {verdict}")
    } else {
        "loadavg unavailable — noise detection off".to_string()
    };
    println!(
        "noise gate: 1-min loadavg / {} cpus above {} flags a scenario — {noise_note}",
        perf::cpus(),
        load_threshold
    );
    if budget_list.is_some() {
        println!("budgets: medians must stay within baseline × {margin}");
    }
    println!();
    let mut header = format!(
        "{:<12}{:>10}{:>10}{:>10}{:>8}",
        "scenario", "median", "min", "max", "noise"
    );
    if budget_list.is_some() {
        header += &format!("{:>16}", "baseline");
        header += &format!("{:>22}", "budget");
    }
    println!("{header}");
    for s in samples {
        let noise = if s.noisy { "NOISY" } else { "" };
        let mut row = format!(
            "{:<12}{:>8.1} ms{:>8.1} ms{:>8.1} ms{:>8}",
            s.name, s.median_ms, s.min_ms, s.max_ms, noise
        );
        if let Some(list) = budget_list {
            let budget = list.iter().find(|b| b.name == s.name);
            match budget.and_then(|b| b.baseline_ms) {
                Some(base) => {
                    let verdict = match budget.and_then(perf::Budget::over_pct) {
                        Some(pct) => format!("{pct:+.1}% over"),
                        None => "within".to_string(),
                    };
                    let verdict = if s.noisy {
                        format!("{verdict} (NOISY)")
                    } else {
                        verdict
                    };
                    row += &format!("{:>12.1} ms{:>22}", base, verdict);
                }
                None => row += &format!("{:>16}{:>22}", "—", "no entry"),
            }
        }
        println!("{row}");
    }
    // A density the memory ceiling reduced is REPORTED, never silently
    // applied (#218's rule; run_export prints the same notes) — the
    // export-png medians measured a smaller workload than advertised.
    for note in png_notes {
        println!("note: export-png {note}");
    }
}

/// The JSON report: one document, mirroring the text report's facts
/// (the `validate --json` contract — machine-readable callers parse
/// stdout without sharing it with chatter).
#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
fn print_perf_json(
    path: &Path,
    pages: usize,
    shapes: usize,
    runs: usize,
    load_threshold: f64,
    samples: &[perf::ScenarioResult],
    budget_list: Option<&[perf::Budget]>,
    strict: bool,
    strict_failed: bool,
    png_notes: &[String],
) {
    let scenarios: Vec<serde_json::Value> = samples
        .iter()
        .map(|s| {
            let budget = budget_list.and_then(|l| l.iter().find(|b| b.name == s.name));
            let mut v = serde_json::json!({
                "name": s.name,
                "median_ms": s.median_ms,
                "min_ms": s.min_ms,
                "max_ms": s.max_ms,
                "runs": s.runs_ms,
                "max_load1": s.max_load1,
                "noisy": s.noisy,
            });
            if let Some(b) = budget {
                v["baseline_ms"] = serde_json::json!(b.baseline_ms);
                v["within_budget"] = serde_json::json!(b.within);
                v["over_pct"] = serde_json::json!(b.over_pct());
            }
            v
        })
        .collect();
    let report = serde_json::json!({
        "file": path.display().to_string(),
        "pages": pages,
        "shapes": shapes,
        "runs": runs,
        "load_threshold": load_threshold,
        "loadavg_available": samples.iter().any(|s| s.max_load1.is_some()),
        "cpus": perf::cpus(),
        "host": perf::hostname(),
        "notes": png_notes,
        "scenarios": scenarios,
        "strict": strict,
        "strict_failed": strict_failed,
    });
    println!("{report}");
}

/// Recursive shape count, the report header's workload size.
fn count_shapes(shapes: &[vsdx::Shape]) -> usize {
    shapes.iter().map(|s| 1 + count_shapes(&s.sub_shapes)).sum()
}

fn print_shape(doc: &vsdx::Document, s: &vsdx::Shape, chain: &[&vsdx::Shape], indent: usize) {
    let pad = " ".repeat(indent);
    let mut chain: Vec<&vsdx::Shape> = chain.to_vec();
    chain.push(s);
    let pin = |n: &str| {
        doc.resolve_cell(s, &chain, n)
            .and_then(|c| c.numeric())
            .map(|v| format!("{v:.3}"))
            .unwrap_or_else(|| "?".into())
    };
    let n_geo = doc
        .effective_sheet(s, &chain)
        .sections_named("Geometry")
        .len();
    println!(
        "{pad}shape {} {:?} type={:?} master={:?} pin=({},{}) size=({},{}) geom={} text={:?}",
        s.id,
        s.name_u.as_deref().unwrap_or("-"),
        s.type_.as_deref().unwrap_or("-"),
        s.master,
        pin("PinX"),
        pin("PinY"),
        pin("Width"),
        pin("Height"),
        n_geo,
        s.sheet
            .text
            .as_deref()
            .map(|t| {
                let t = t.trim();
                if t.len() > 24 {
                    format!("{}…", &t[..24])
                } else {
                    t.to_string()
                }
            })
            .unwrap_or_default()
    );
    for sub in &s.sub_shapes {
        print_shape(doc, sub, &chain, indent + 2);
    }
}

fn render(path: &Path, out: &Path, page_no: Option<usize>, masters: bool) -> Result<()> {
    let doc = vsdx::parse::parse(path).with_context(|| format!("opening {}", path.display()))?;
    if masters {
        if doc.masters.is_empty() {
            bail!("document has no masters");
        }
        let svg = svg::render_masters(&doc)?;
        std::fs::write(out, svg).with_context(|| format!("writing {}", out.display()))?;
        println!("wrote {}", out.display());
        return Ok(());
    }
    if doc.pages.is_empty() {
        bail!("document has no pages");
    }
    // Visio page numbering (#435): foreground pages first, background
    // pages after, whatever the `<Page>` order in `pages.xml` — a
    // background stored ahead of the drawing (Visio itself writes
    // that) must not become page 1. `indices` are file positions;
    // `numbers` the Visio numbers the files are named by.
    let order = doc.visio_page_order();
    let indices: Vec<usize> = match page_no {
        Some(n) if n >= 1 && n <= order.len() => vec![order[n - 1]],
        Some(n) => bail!("page {n} out of range (1..={})", order.len()),
        // No --page: every page (the help text's "page N appends -N for
        // multi-page docs" contract — previously page 1 was rendered
        // and the rest silently dropped).
        None => order.clone(),
    };
    let number_of = |idx: usize| order.iter().position(|&i| i == idx).unwrap_or(idx) + 1;
    let numbered = indices.len() > 1;
    for idx in indices {
        let svg = svg::render_page(&doc, &doc.pages[idx])?;
        let target = if numbered {
            let mut name = out.file_stem().unwrap_or_default().to_os_string();
            name.push(format!("-{}", number_of(idx)));
            if let Some(ext) = out.extension() {
                name.push(".");
                name.push(ext);
            }
            out.with_file_name(name)
        } else {
            out.to_path_buf()
        };
        std::fs::write(&target, svg).with_context(|| format!("writing {}", target.display()))?;
        println!("wrote {}", target.display());
    }
    Ok(())
}

fn roundtrip(path: &Path, out: &Path, verify: bool) -> Result<()> {
    let doc = vsdx::parse::parse(path).with_context(|| format!("opening {}", path.display()))?;
    vsdx::write::save(&doc, out)?;
    println!("wrote {}", out.display());
    if verify {
        roundtrip::verify_roundtrip(&doc, path, out)?;
    }
    Ok(())
}

/// The #35 export subcommand: format from the output extension, page
/// selection as 1-based ranges, transparent background and PNG dpi.
fn run_export(
    path: &Path,
    out: &Path,
    pages: Option<&str>,
    transparent: bool,
    dpi: f32,
) -> Result<()> {
    let Some(format) = out
        .extension()
        .and_then(|e| e.to_str())
        .and_then(export::Format::from_extension)
    else {
        bail!(
            "cannot infer an export format from {} — use .svg, .png or .pdf",
            out.display()
        );
    };
    // #218 review: reject nonsense densities before any rendering —
    // NaN/inf parse fine and a zero/negative dpi asks for nothing (or
    // gigabytes via a negative scale).
    if !dpi.is_finite() || dpi <= 0.0 {
        bail!("--dpi must be a positive finite number, got {dpi}");
    }
    let doc = vsdx::parse::parse(path).with_context(|| format!("opening {}", path.display()))?;
    if doc.pages.is_empty() {
        bail!("document has no pages");
    }
    // Visio page numbering (#435): `--pages` speaks Visio's numbers
    // (foregrounds first); the selection maps to file positions.
    let order = doc.visio_page_order();
    let selection: Vec<usize> = parse_page_ranges(pages, order.len())?
        .into_iter()
        .map(|i| order[i])
        .collect();
    let opts = export::Options {
        transparent,
        png_dpi: dpi,
    };
    let (written, notes) = export::write_document(&doc, out, &selection, format, &opts)?;
    for f in &written {
        println!("wrote {}", f.display());
    }
    // #218 review: a density the memory ceiling reduced is REPORTED,
    // never silently applied.
    for n in &notes {
        println!("note: {n}");
    }
    Ok(())
}

/// "1,3-5" → 0-based indices; None/empty = every page.
fn parse_page_ranges(spec: Option<&str>, total: usize) -> Result<Vec<usize>> {
    let Some(spec) = spec.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok((0..total).collect());
    };
    let mut out = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        let (lo, hi) = match part.split_once('-') {
            Some((a, b)) => (a.trim().parse::<usize>(), Some(b.trim().parse::<usize>())),
            None => (part.trim().parse::<usize>(), None),
        };
        let lo = lo.with_context(|| format!("page range {part:?}"))?;
        let hi = match hi {
            Some(h) => h.with_context(|| format!("page range {part:?}"))?,
            None => lo,
        };
        if lo == 0 || hi < lo || hi > total {
            bail!("page range {part:?} out of range (1..={total})");
        }
        out.extend(lo - 1..hi);
    }
    if out.is_empty() {
        bail!("page range {spec:?} selects no pages");
    }
    Ok(out)
}

/// Round-trip verification per the v0.2 definition of done: identical part
/// inventory; canonical-XML equality for re-serialized parts; byte equality
/// for verbatim parts; equal re-parsed model; identical rendered output.
#[cfg(test)]
mod page_range_tests {
    use super::parse_page_ranges;

    #[test]
    fn selects_comma_and_range_parts() {
        assert_eq!(
            parse_page_ranges(Some("1,3-5"), 6).unwrap(),
            vec![0, 2, 3, 4]
        );
    }

    #[test]
    fn trims_whitespace() {
        assert_eq!(parse_page_ranges(Some(" 2 "), 3).unwrap(), vec![1]);
    }

    #[test]
    fn a_single_page_range_degenerates_to_one_page() {
        assert_eq!(parse_page_ranges(Some("2-2"), 3).unwrap(), vec![1]);
    }

    #[test]
    fn none_or_empty_selects_every_page() {
        assert_eq!(parse_page_ranges(None, 2).unwrap(), vec![0, 1]);
        assert_eq!(parse_page_ranges(Some(""), 2).unwrap(), vec![0, 1]);
        assert_eq!(parse_page_ranges(Some("   "), 2).unwrap(), vec![0, 1]);
    }

    #[test]
    fn rejects_nonsense() {
        for bad in ["0", "3-1", "9", "a", "1-"] {
            assert!(
                parse_page_ranges(Some(bad), 3).is_err(),
                "{bad:?} must not parse against 3 pages"
            );
        }
    }
}
