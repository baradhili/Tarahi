//! Dev helper: generate a starter `.vstx` template (#111 — the
//! generator that authors the offline starter set). Starts from the
//! same embedded blank document File → New uses, imports the needed
//! masters from a vendored built-in stencil (the 2026-10-25
//! stencil-master exception, cleared for authored starters
//! 2026-12-13), lays out the shapes and glued connectors, and writes
//! the file through the app's crash-safe save path — so a committed
//! starter asset is always reproducible from source. Pages, text,
//! and arrangement are ours (cleanroom policy); only the already
//! vendored master bytes are re-used.
//!
//! Step S2 scope: the Basic Flowchart starter — Start/End, Process,
//! Decision, and Document masters from `basflo.vssx`, joined by
//! dynamic-glue right-angle connectors with Yes/No branch labels.
//!
//! Usage: `cargo run -p dc --example gen-starter -- [out.vstx]`
//! (default `starter.vstx` in the working directory). Verify the
//! emitted file with `dc roundtrip <it> -o out.vsdx --verify`,
//! `dc inspect <it>`, and `dc render <it> -o out.svg`.

use anyhow::{Context, Result};
use dc_core::commands::{next_shape_id, AddConnect, AddShape};
use dc_core::{Editor, Macro, Scope};
use vsdx::model::{Cell, Master, Row, Section, Shape, SheetChild};

/// The vendored basic-flowchart stencil (US-unit twin — the blank
/// document's page is US Letter).
const BASFLO: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../dc-ui/assets/stencils/basflo.vssx"
);

/// `<Connect>` part codes (corpus): the connector's BeginX/EndX ends,
/// and whole-shape walkglue.
const PART_BEGIN_X: i64 = 9;
const PART_END_X: i64 = 12;
const PART_WALKGLUE: i64 = 3;

/// One starter node: the stencil master's NameU, its label, and the
/// page position (inches, y-up) the instance centers on.
struct Node {
    master: &'static str,
    label: &'static str,
    at: (f64, f64),
}

/// One starter edge: node indices plus an optional branch label.
struct Edge {
    from: usize,
    to: usize,
    label: Option<&'static str>,
}

/// The Basic Flowchart starter's layout on the 8.5 × 11 in page: a
/// vertical spine with the decision's Yes branch stepping right
/// through a Document shape before rejoining at the End.
const NODES: &[Node] = &[
    Node {
        master: "Start/End",
        label: "Start",
        at: (4.25, 9.4),
    },
    Node {
        master: "Process",
        label: "Process step",
        at: (4.25, 8.0),
    },
    Node {
        master: "Decision",
        label: "Decision?",
        at: (4.25, 6.2),
    },
    Node {
        master: "Document",
        label: "Output",
        at: (6.9, 6.2),
    },
    Node {
        master: "Start/End",
        label: "End",
        at: (4.25, 4.0),
    },
];

const EDGES: &[Edge] = &[
    Edge {
        from: 0,
        to: 1,
        label: None,
    },
    Edge {
        from: 1,
        to: 2,
        label: None,
    },
    Edge {
        from: 2,
        to: 3,
        label: Some("Yes"),
    },
    Edge {
        from: 2,
        to: 4,
        label: Some("No"),
    },
    Edge {
        from: 3,
        to: 4,
        label: None,
    },
];

fn main() -> Result<()> {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "starter.vstx".to_string());
    let out = std::path::Path::new(&out);

    let mut ed = Editor::new_blank();
    let page = ed
        .doc
        .pages
        .first()
        .map(|p| p.id)
        .context("the blank document carries no page")?;

    // The stencil parses like any VSDX-family package; masters are
    // resolved by NameU so the stencil's own ids stay its business.
    let stencil_bytes =
        std::fs::read(BASFLO).with_context(|| format!("reading built-in stencil {BASFLO}"))?;
    let stencil = vsdx::parse::parse_bytes(&stencil_bytes)
        .with_context(|| format!("parsing built-in stencil {BASFLO}"))?;

    // Place each node: import the master on first use (Visio's
    // first-use copy, one undo step) at the layout position. The
    // instance id is precomputed the pointer.rs way — deterministic
    // against the state `apply` runs on.
    let mut ids = Vec::with_capacity(NODES.len());
    let mut rects = Vec::with_capacity(NODES.len());
    for node in NODES {
        let src = master_by_name(&stencil, node.master)?;
        let id = next_shape_id(&ed.doc, page);
        ed.apply(dc_core::place_master_from_stencil(
            &ed.doc, page, src, node.at,
        ))?;
        ids.push(id);
        // The placed frame from the master's own dims (the instance
        // inherits them): top-left rect for attach-point math.
        let root = src.shapes.first().context("master without a root shape")?;
        let num = |n: &str| {
            root.sheet
                .cell(n)
                .and_then(|c| c.numeric())
                .filter(|v| v.is_finite() && *v > 0.0)
        };
        let (w, h) = (num("Width").unwrap_or(1.5), num("Height").unwrap_or(0.75));
        let (lpx, lpy) = (
            num("LocPinX").unwrap_or(w / 2.0),
            num("LocPinY").unwrap_or(h / 2.0),
        );
        rects.push((node.at.0 - lpx, node.at.1 - lpy, w, h));
        // The label: one text edit per shape, the UI's own macro
        // (SetText plus its derived text-block cells).
        ed.apply(dc::textfunc::text_edit_macro(
            &ed.doc,
            &Scope::Shape { page, shape: id },
            node.label,
        ))?;
    }

    // Join the nodes with glued connectors — the autoconnect recipe:
    // a synthetic dynamic connector (clean-room cells) with walkglue
    // formulas and reroute triggers baked per corpus, plus the two
    // `<Connect>` records, all as one Macro per connection.
    for edge in EDGES {
        let (from, to) = (&rects[edge.from], &rects[edge.to]);
        let (fc, tc) = (
            (from.0 + from.2 / 2.0, from.1 + from.3 / 2.0),
            (to.0 + to.2 / 2.0, to.1 + to.3 / 2.0),
        );
        let begin = attach_point(*from, tc);
        let end = attach_point(*to, fc);
        let conn = next_shape_id(&ed.doc, page);
        let mut shape = connector(conn, begin, end);
        bake_glue(&mut shape, true, ids[edge.from], begin);
        bake_glue(&mut shape, false, ids[edge.to], end);
        if let Some(label) = edge.label {
            // A branch label needs an explicit text block: the
            // derived default is the connector's frame, and a
            // straight connector's is zero-wide — the label would
            // wrap per character. The block centers at the
            // connector's midpoint, nudged perpendicular off the
            // line; TxtPin cells are LOCAL to the shape (origin at
            // its Begin), like every XForm cell.
            seed_text(&mut shape, label);
            let (dx, dy) = (end.0 - begin.0, end.1 - begin.1);
            let (off_x, off_y) = if dx.abs() >= dy.abs() {
                (0.0, 0.18)
            } else {
                (0.18, 0.0)
            };
            for (n, v) in [
                ("TxtPinX", dx / 2.0 + off_x),
                ("TxtPinY", dy / 2.0 + off_y),
                ("TxtWidth", 0.6),
                ("TxtHeight", 0.25),
                ("TxtLocPinX", 0.3),
                ("TxtLocPinY", 0.125),
            ] {
                shape.sheet.set_cell(n, Cell::value(format!("{v:.6}")));
            }
        }
        ed.apply(Macro::new(
            format!("connect {} → {}", ids[edge.from], ids[edge.to]),
            vec![
                Box::new(AddShape {
                    page,
                    parent: None,
                    shape,
                }),
                Box::new(AddConnect {
                    owner: dc_core::ConnectsOwner::Page(page),
                    connect: glue_connect(conn, true, ids[edge.from]),
                }),
                Box::new(AddConnect {
                    owner: dc_core::ConnectsOwner::Page(page),
                    connect: glue_connect(conn, false, ids[edge.to]),
                }),
            ],
        ))?;
    }

    ed.save_as(out)
        .with_context(|| format!("saving starter template to {}", out.display()))?;
    println!(
        "wrote {} — {} masters, {} shapes on page {page}",
        out.display(),
        ed.doc.masters.len(),
        ed.doc.page_by_id(page).map(|p| p.shapes.len()).unwrap_or(0)
    );
    Ok(())
}

/// The stencil master with this NameU.
fn master_by_name<'a>(stencil: &'a vsdx::Document, name: &str) -> Result<&'a Master> {
    stencil
        .masters
        .iter()
        .find(|m| m.name_u.as_deref() == Some(name))
        .with_context(|| format!("the basflo stencil carries no {name:?} master"))
}

/// Seed a shape's text both ways — the model text and the raw
/// escaped form the writer emits (the `SetText` convention).
fn seed_text(shape: &mut Shape, text: &str) {
    shape.sheet.text = Some(text.to_string());
    shape.sheet.text_raw = Some(
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;"),
    );
}

/// Where a rect's border faces a point: scale the center→toward
/// vector to the first axis that clips (the connectors.rs geometry).
fn attach_point(rect: (f64, f64, f64, f64), toward: (f64, f64)) -> (f64, f64) {
    let (x, y, w, h) = rect;
    let c = (x + w / 2.0, y + h / 2.0);
    let (dx, dy) = (toward.0 - c.0, toward.1 - c.1);
    let sx = if dx.abs() > 1e-9 {
        (w / 2.0) / dx.abs()
    } else {
        f64::INFINITY
    };
    let sy = if dy.abs() > 1e-9 {
        (h / 2.0) / dy.abs()
    } else {
        f64::INFINITY
    };
    let t = sx.min(sy);
    (c.0 + dx * t, c.1 + dy * t)
}

/// A synthetic dynamic connector (clean-room cells, no Microsoft
/// content) from `begin` to `end`, page inches y-up: the corpus
/// model — signed Width/Height derived from the endpoints, pin at
/// the midpoint, an end arrowhead, and right-angle routing.
fn connector(id: i64, begin: (f64, f64), end: (f64, f64)) -> Shape {
    let (dx, dy) = (end.0 - begin.0, end.1 - begin.1);
    let mut s = Shape {
        id,
        type_: Some("Shape".into()),
        name_u: Some(format!("Dynamic connector.{id}")),
        ..Shape::default()
    };
    for (n, v) in [
        ("ObjType", 2.0),
        ("GlueType", 2.0),
        ("BeginX", begin.0),
        ("BeginY", begin.1),
        ("EndX", end.0),
        ("EndY", end.1),
        ("PinX", begin.0 + dx / 2.0),
        ("PinY", begin.1 + dy / 2.0),
        ("Width", dx),
        ("Height", dy),
        ("LocPinX", dx / 2.0),
        ("LocPinY", dy / 2.0),
        ("Angle", 0.0),
        ("FlipX", 0.0),
        ("FlipY", 0.0),
        ("ResizeMode", 0.0),
        ("EndArrow", 4.0),
        ("ShapeRouteStyle", 1.0), // right-angle, Visio's default look
    ] {
        s.sheet.set_cell(n, Cell::value(format!("{v:.6}")));
    }
    // The elbow runs along the dominant axis first: horizontal runs
    // leave at (dx, 0), vertical runs at (0, dy) — local frame,
    // origin at the connector's Begin. The walk is MINIMAL — one row
    // per route point, no padding: a trailing duplicate LineTo
    // leaves the last walk segment zero-length, and the SVG
    // renderer's head frames then find no end tangent and skip the
    // arrowhead (GitHub #555). Straight runs are MoveTo + LineTo
    // (the corpus arrows.vsdx shape); elbow runs add the corner row.
    let elbow = if dx.abs() >= dy.abs() {
        (dx, 0.0)
    } else {
        (0.0, dy)
    };
    let straight = elbow == (dx, dy);
    let row = |ix: i64, t: &str, (x, y): (f64, f64)| Row {
        ix,
        t: Some(t.to_string()),
        cells: vec![
            ("X".to_string(), Cell::value(format!("{x:.6}"))),
            ("Y".to_string(), Cell::value(format!("{y:.6}"))),
        ],
        ..Row::default()
    };
    let mut geo = Section {
        name: "Geometry".to_string(),
        ix: 0,
        ..Section::default()
    };
    for (n, v) in [
        ("NoFill", "1"),
        ("NoLine", "0"),
        ("NoShow", "0"),
        ("NoSnap", "0"),
    ] {
        geo.cells.push((n.to_string(), Cell::value(v.to_string())));
    }
    geo.rows.push(row(1, "MoveTo", (0.0, 0.0)));
    if straight {
        geo.rows.push(row(2, "LineTo", (dx, dy)));
    } else {
        geo.rows.push(row(2, "LineTo", elbow));
        geo.rows.push(row(3, "LineTo", (dx, dy)));
    }
    s.sheet.children.push(SheetChild::Section(geo));
    s
}

/// Bake dynamic glue onto one end of a connector (corpus): the
/// walkglue formula on both endpoint cells with the attach position
/// as the cached value, and the reroute trigger that re-plans the
/// route when the target shape moves.
fn bake_glue(shape: &mut Shape, begin: bool, target: i64, attach: (f64, f64)) {
    let (cells, trigger, own, other) = if begin {
        (
            ["BeginX", "BeginY"],
            "BegTrigger",
            "BegTrigger",
            "EndTrigger",
        )
    } else {
        (["EndX", "EndY"], "EndTrigger", "EndTrigger", "BegTrigger")
    };
    for (cell, v) in cells.into_iter().zip([attach.0, attach.1]) {
        shape.sheet.set_cell(
            cell,
            Cell {
                v: Some(format!("{v:.6}")),
                f: Some(format!("GUARD(_WALKGLUE({own},{other},WalkPreference))")),
                ..Cell::default()
            },
        );
    }
    shape.sheet.set_cell(
        trigger,
        Cell {
            v: Some("2".into()),
            f: Some(format!("GUARD(_XFTRIGGER(Sheet.{target}!EventXFMod))")),
            ..Cell::default()
        },
    );
}

/// The `<Connect>` record for one glued end of connector `conn`:
/// dynamic glue to the target shape's pin (whole-shape walkglue).
fn glue_connect(conn: i64, begin: bool, target: i64) -> dc_core::Connect {
    let (from_cell, from_part) = if begin {
        ("BeginX", PART_BEGIN_X)
    } else {
        ("EndX", PART_END_X)
    };
    dc_core::Connect::new(conn, from_cell, from_part, target, "PinX", PART_WALKGLUE)
}
