//! Dev helper: generate the offline starter `.vstx` templates (#111
//! — the authoring generator for the committed starter set). Each
//! starter starts from the same embedded blank document File → New
//! uses, sets an A4 page, imports the masters it needs from the
//! vendored built-in stencils (the 2026-10-25 stencil-master
//! exception, cleared for authored starters 2026-12-13), lays out
//! shapes and glued connectors, and writes the file through the
//! app's crash-safe save path — the committed assets are
//! reproducible from this source, like goldens. Pages, text, and
//! arrangement are ours (cleanroom policy); only the already
//! vendored master bytes are re-used.
//!
//! Usage: `cargo run -p dc --example gen-starter -- [out-dir]`
//! (default: the dc-ui template assets directory). Verify the
//! emitted files with `dc roundtrip <it> -o out.vsdx --verify` and
//! `dc render <it> -o out.svg`; the dc-ui registry test guards the
//! committed set.

use anyhow::{Context, Result};
use dc_core::commands::{next_shape_id, AddConnect, AddShape, SetCell};
use dc_core::{Editor, Macro, Scope};
use std::collections::HashMap;
use vsdx::model::{Cell, Document, Master, Row, Section, Shape, SheetChild};

/// The vendored built-in stencils (`crates/dc-ui/assets/stencils/`).
const STENCILS_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../dc-ui/assets/stencils");

/// Default output: the committed template assets.
const ASSETS_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../dc-ui/assets/templates");

/// A4 portrait, inches (the starters ship metric-first per the #111
/// plan; US twins can follow the #156 twin pattern later).
const A4: (f64, f64) = (8.2677, 11.6929);

/// `<Connect>` part codes (corpus): the connector's BeginX/EndX ends,
/// and whole-shape walkglue.
const PART_BEGIN_X: i64 = 9;
const PART_END_X: i64 = 12;
const PART_WALKGLUE: i64 = 3;

/// One starter node: what to place and how to label it.
enum Kind {
    /// A master instance from a vendored stencil (file stem),
    /// placed at its native size.
    Master {
        stencil: &'static str,
        master: &'static str,
    },
    /// A plain-geometry rectangle (Tarahi-authored art — lanes,
    /// panels) at an explicit size.
    Rect { size: (f64, f64) },
}

struct Node {
    kind: Kind,
    label: &'static str,
    at: (f64, f64),
}

/// One starter edge: node indices, an optional branch label, and
/// the route variant — the org-chart drop-across-drop shape (down to
/// mid-gap, across, down into the target's top) or the decision
/// loop-back (out the right sides, around, back in the right).
struct Edge {
    from: usize,
    to: usize,
    label: Option<&'static str>,
    drop_across: bool,
    /// A loop-back that leaves the FROM shape's right side and enters
    /// the TO shape's right side — the decision No branch: a straight
    /// return between vertically aligned shapes overlaps the forward
    /// edge exactly (CodeRabbit round on the S4 asset).
    side_loop: bool,
}

struct Starter {
    file: &'static str,
    nodes: &'static [Node],
    edges: &'static [Edge],
    /// Visio's network-symbol convention: the label sits BELOW the
    /// art, not inside it.
    label_below: bool,
    /// An authored fill for every node — a concrete color instead of
    /// the master's theme-dependent gradient (#392: themed gradients
    /// collapse to black in dc render).
    fill: Option<&'static str>,
}

/// Page center (x) for balanced layouts.
const CX: f64 = A4.0 / 2.0;

/// One authored text-block cell value: a live formula (no cached `V`,
/// so the V-first renderer evaluates against the shape's current
/// `Width`/`Height` on every resize) or a fixed literal offset/strip
/// height that stays constant across resizes.
enum TxtVal {
    Formula(&'static str),
    Fixed(f64),
}

/// The six authored text-block cells, in the order the block array
/// lists them.
const TXT_CELLS: [&str; 6] = [
    "TxtPinX",
    "TxtPinY",
    "TxtWidth",
    "TxtHeight",
    "TxtLocPinX",
    "TxtLocPinY",
];

/// The flagship offline starter set (#111 S3) — the categories the
/// 2026-11-10 research proposed, mirroring the CDN catalog's spread.
static STARTERS: &[Starter] = &[
    // Flowcharts — the S2 basic flowchart on the A4/metric page.
    Starter {
        file: "basic-flowchart.vstx",
        label_below: false,
        fill: None,
        nodes: &[
            Node {
                kind: Kind::Master {
                    stencil: "basflo-m",
                    master: "Start/End",
                },
                label: "Start",
                at: (CX, 9.4),
            },
            Node {
                kind: Kind::Master {
                    stencil: "basflo-m",
                    master: "Process",
                },
                label: "Process step",
                at: (CX, 8.0),
            },
            Node {
                kind: Kind::Master {
                    stencil: "basflo-m",
                    master: "Decision",
                },
                label: "Decision?",
                at: (CX, 6.2),
            },
            Node {
                kind: Kind::Master {
                    stencil: "basflo-m",
                    master: "Document",
                },
                label: "Output",
                at: (6.7, 6.2),
            },
            Node {
                kind: Kind::Master {
                    stencil: "basflo-m",
                    master: "Start/End",
                },
                label: "End",
                at: (CX, 4.0),
            },
        ],
        edges: &[
            Edge {
                from: 0,
                to: 1,
                label: None,
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 1,
                to: 2,
                label: None,
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 2,
                to: 3,
                label: Some("Yes"),
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 2,
                to: 4,
                label: Some("No"),
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 3,
                to: 4,
                label: None,
                drop_across: false,
                side_loop: false,
            },
        ],
    },
    // General — a basic-diagram sample of plain block shapes.
    Starter {
        file: "basic-diagram.vstx",
        label_below: false,
        fill: None,
        nodes: &[
            Node {
                kind: Kind::Master {
                    stencil: "block-m",
                    master: "Box",
                },
                label: "Main idea",
                at: (CX, 7.6),
            },
            Node {
                kind: Kind::Master {
                    stencil: "block-m",
                    master: "Circle",
                },
                label: "Supporting detail",
                at: (2.6, 5.6),
            },
            Node {
                kind: Kind::Master {
                    stencil: "block-m",
                    master: "Diamond",
                },
                label: "Open question",
                at: (5.7, 5.6),
            },
        ],
        edges: &[],
    },
    // Flowcharts — cross-functional: two plain lane bands with the
    // flow crossing between them.
    Starter {
        file: "cross-functional-flowchart.vstx",
        label_below: false,
        fill: None,
        nodes: &[
            Node {
                kind: Kind::Rect { size: (3.3, 6.6) },
                label: "Customer",
                at: (2.5, 7.3),
            },
            Node {
                kind: Kind::Rect { size: (3.3, 6.6) },
                label: "Our team",
                at: (5.9, 7.3),
            },
            Node {
                kind: Kind::Master {
                    stencil: "basflo-m",
                    master: "Start/End",
                },
                label: "Start",
                at: (2.5, 9.9),
            },
            Node {
                kind: Kind::Master {
                    stencil: "basflo-m",
                    master: "Process",
                },
                label: "Handle request",
                at: (5.9, 8.6),
            },
            Node {
                kind: Kind::Master {
                    stencil: "basflo-m",
                    master: "Decision",
                },
                label: "Done?",
                at: (5.9, 6.9),
            },
            Node {
                kind: Kind::Master {
                    stencil: "basflo-m",
                    master: "Process",
                },
                label: "Deliver result",
                at: (2.5, 5.4),
            },
            Node {
                kind: Kind::Master {
                    stencil: "basflo-m",
                    master: "Start/End",
                },
                label: "End",
                at: (2.5, 4.1),
            },
        ],
        edges: &[
            Edge {
                from: 2,
                to: 3,
                label: None,
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 3,
                to: 4,
                label: None,
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 4,
                to: 5,
                label: Some("Yes"),
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 4,
                to: 3,
                label: Some("No"),
                drop_across: false,
                side_loop: true,
            },
            Edge {
                from: 5,
                to: 6,
                label: None,
                drop_across: false,
                side_loop: false,
            },
        ],
    },
    // Business — a manager and three reports.
    Starter {
        file: "org-chart.vstx",
        label_below: false,
        fill: None,
        nodes: &[
            Node {
                kind: Kind::Master {
                    stencil: "orgch-m",
                    master: "Manager",
                },
                label: "Manager",
                at: (CX, 8.4),
            },
            Node {
                kind: Kind::Master {
                    stencil: "orgch-m",
                    master: "Position",
                },
                label: "Team member",
                at: (2.3, 6.4),
            },
            Node {
                kind: Kind::Master {
                    stencil: "orgch-m",
                    master: "Position",
                },
                label: "Team member",
                at: (CX, 6.4),
            },
            Node {
                kind: Kind::Master {
                    stencil: "orgch-m",
                    master: "Position",
                },
                label: "Team member",
                at: (6.0, 6.4),
            },
        ],
        edges: &[
            Edge {
                from: 0,
                to: 1,
                label: None,
                drop_across: true,
                side_loop: false,
            },
            Edge {
                from: 0,
                to: 2,
                label: None,
                drop_across: true,
                side_loop: false,
            },
            Edge {
                from: 0,
                to: 3,
                label: None,
                drop_across: true,
                side_loop: false,
            },
        ],
    },
    // General — a block-diagram input/system/output sample.
    Starter {
        file: "block-diagram.vstx",
        label_below: false,
        fill: None,
        nodes: &[
            Node {
                kind: Kind::Master {
                    stencil: "block-m",
                    master: "Circle",
                },
                label: "Input",
                at: (2.3, 7.4),
            },
            Node {
                kind: Kind::Master {
                    stencil: "block-m",
                    master: "Box",
                },
                label: "System",
                at: (CX, 7.4),
            },
            Node {
                kind: Kind::Master {
                    stencil: "block-m",
                    master: "Circle",
                },
                label: "Output",
                at: (6.0, 7.4),
            },
            Node {
                kind: Kind::Master {
                    stencil: "block-m",
                    master: "Box",
                },
                label: "Storage",
                at: (CX, 5.4),
            },
        ],
        edges: &[
            Edge {
                from: 0,
                to: 1,
                label: None,
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 1,
                to: 2,
                label: None,
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 1,
                to: 3,
                label: None,
                drop_across: false,
                side_loop: false,
            },
        ],
    },
    // Networks — internet / router / switch / servers.
    Starter {
        file: "basic-network.vstx",
        label_below: true,
        fill: Some("#DEEBF7"),
        nodes: &[
            Node {
                kind: Kind::Master {
                    stencil: "netloc-m",
                    master: "Cloud",
                },
                label: "Internet",
                at: (CX, 9.3),
            },
            Node {
                kind: Kind::Master {
                    stencil: "periph-m",
                    master: "Router",
                },
                label: "Router",
                at: (CX, 7.8),
            },
            Node {
                kind: Kind::Master {
                    stencil: "periph-m",
                    master: "Switch",
                },
                label: "Switch",
                at: (CX, 6.3),
            },
            Node {
                kind: Kind::Master {
                    stencil: "periph-m",
                    master: "Server",
                },
                label: "File server",
                at: (2.6, 4.8),
            },
            Node {
                kind: Kind::Master {
                    stencil: "periph-m",
                    master: "Server",
                },
                label: "Web server",
                at: (5.7, 4.8),
            },
        ],
        edges: &[
            Edge {
                from: 0,
                to: 1,
                label: None,
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 1,
                to: 2,
                label: None,
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 2,
                to: 3,
                label: None,
                drop_across: false,
                side_loop: false,
            },
            Edge {
                from: 2,
                to: 4,
                label: None,
                drop_across: false,
                side_loop: false,
            },
        ],
    },
];

fn main() -> Result<()> {
    let dir = std::env::args()
        .nth(1)
        .unwrap_or_else(|| ASSETS_DIR.to_string());
    let dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;

    let mut stencils: HashMap<&'static str, Document> = HashMap::new();
    for starter in STARTERS {
        let out = dir.join(starter.file);
        build_starter(starter, &mut stencils, &out)
            .with_context(|| format!("building {}", out.display()))?;
        println!("wrote {}", out.display());
    }
    Ok(())
}

/// Author one starter: A4 blank → nodes → labels → glued connectors
/// → crash-safe save.
fn build_starter(
    starter: &Starter,
    stencils: &mut HashMap<&'static str, Document>,
    out: &std::path::Path,
) -> Result<()> {
    let mut ed = Editor::new_blank();
    let page = ed
        .doc
        .pages
        .first()
        .map(|p| p.id)
        .context("the blank document carries no page")?;
    // A4 portrait (metric-first per the plan).
    for (n, v) in [("PageWidth", A4.0), ("PageHeight", A4.1)] {
        ed.apply(SetCell::new(
            Scope::PageSheet { page },
            n,
            Cell::value(format!("{v:.6}")),
        ))?;
    }

    let mut ids = Vec::with_capacity(starter.nodes.len());
    let mut rects = Vec::with_capacity(starter.nodes.len());
    for (ix, node) in starter.nodes.iter().enumerate() {
        let (id, rect) = match &node.kind {
            Kind::Master { stencil, master } => {
                // The stencil parses like any VSDX-family package;
                // masters resolve by NameU so the stencil's own ids
                // stay its business. Import on first use (Visio's
                // first-use copy, one undo step) at the layout
                // position; the instance id is precomputed the
                // pointer.rs way — deterministic against the state
                // `apply` runs on.
                let doc = stencil_by_name(stencils, stencil)?;
                let src = master_by_name(doc, master, stencil)?;
                let id = next_shape_id(&ed.doc, page);
                let fresh_import = dc_core::commands::find_imported(&ed.doc, src).is_none();
                let master_id = dc_core::commands::next_master_id(&ed.doc);
                ed.apply(dc_core::place_master_from_stencil(
                    &ed.doc, page, src, node.at,
                ))?;
                if let Some(fill) = starter.fill {
                    // When the starter picks a fill, it edits the
                    // IMPORTED master's whole shape tree (Visio's
                    // edit-master equivalent — the instance-only
                    // override does not defeat the master's gradient,
                    // and group masters carry their themed fills on
                    // the SUB-shapes, #392): a literal FillForegnd
                    // with the gradient disabled on every shape of
                    // the copy. The imported copy lives in this
                    // document, so the stencil asset itself is
                    // untouched.
                    if fresh_import {
                        let mut tree = Vec::new();
                        fn walk(shapes: &[vsdx::model::Shape], out: &mut Vec<i64>) {
                            for s in shapes {
                                out.push(s.id);
                                walk(&s.sub_shapes, out);
                            }
                        }
                        walk(&src.shapes, &mut tree);
                        for sid in tree {
                            for (n, v) in [
                                ("FillForegnd", fill),
                                ("FillBkgnd", fill),
                                ("FillGradientEnabled", "0"),
                            ] {
                                ed.apply(SetCell::new(
                                    Scope::Master {
                                        master: master_id,
                                        shape: Some(sid),
                                    },
                                    n,
                                    Cell::value(v.to_string()),
                                ))?;
                            }
                        }
                    }
                }
                // The placed frame from the master's own dims (the
                // instance inherits them).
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
                (id, (node.at.0 - lpx, node.at.1 - lpy, w, h))
            }
            Kind::Rect { size } => {
                let id = next_shape_id(&ed.doc, page);
                ed.apply(AddShape {
                    page,
                    parent: None,
                    shape: rectangle(id, node.at, *size),
                })?;
                (
                    id,
                    (
                        node.at.0 - size.0 / 2.0,
                        node.at.1 - size.1 / 2.0,
                        size.0,
                        size.1,
                    ),
                )
            }
        };
        ids.push(id);
        rects.push(rect);
        // The label: one text edit per shape, the UI's own macro
        // (SetText plus its derived text-block cells).
        ed.apply(dc::textfunc::text_edit_macro(
            &ed.doc,
            &Scope::Shape { page, shape: id },
            node.label,
        ))?;
        // An explicit local text block so the label renders whatever
        // the master's own block says — growing blocks (TxtWidth =
        // TEXTWIDTH(TheText), GitHub #556) carry a cached 0 that dc
        // render resolves per-character. Master instances take the
        // Visio-default frame block; lane rectangles take a title
        // strip at the band's top, the swimlane reading order.
        //
        // Size-dependent cells are FORMULA-authored with no cached `V`
        // (the `dc-core` container-band and `rectangle` convention):
        // `dc`'s renderer is V-first (a cached `V` shadows `F`), and
        // resize refreshes `F="Inh"` master caches rather than local
        // literals — uncached formulas re-evaluate live against the
        // shape's current `Width`/`Height` on every resize, so labels
        // stay centered and lane headings hug the top edge (greptile
        // round). Fixed offsets (the below-art hang, strip heights)
        // stay literal — they do not scale with the shape.
        let lane = matches!(node.kind, Kind::Rect { .. });
        // A below-art label whose node also drops a connector straight
        // down its center column (the network's Internet and Router)
        // moves right of the drop line so the connector never crosses
        // the label text.
        let drops_down = starter.label_below
            && starter.edges.iter().any(|e| {
                let other = if e.from == ix {
                    starter.nodes[e.to].at
                } else if e.to == ix {
                    starter.nodes[e.from].at
                } else {
                    return false;
                };
                (other.0 - node.at.0).abs() < 0.3 && other.1 < node.at.1 - 0.5
            });
        use TxtVal::{Fixed, Formula};
        let block: [TxtVal; 6] = if lane {
            [
                Formula("Width*0.5"),
                // The strip hugs the band's top however tall the lane.
                Formula("Height-0.19"),
                Formula("Width*1"),
                Fixed(0.25),
                Formula("Width*0.5"),
                Fixed(0.125),
            ]
        } else if starter.label_below {
            // Network symbols: the label block hangs below the art,
            // wide enough that narrow masters do not break mid-word
            // ("Rout/er").
            [
                if drops_down {
                    // Clear of the center-column drop (CodeRabbit
                    // round): `(Width+0.205) - (Width*0.5+0.125)` puts
                    // the block's left edge 0.08" right of the drop
                    // line (`Width*0.5`) at every width.
                    Formula("Width+0.205")
                } else {
                    Formula("Width*0.5")
                },
                Fixed(-0.13),
                Formula("Width+0.25"),
                Fixed(0.24),
                Formula("Width*0.5+0.125"),
                Fixed(0.12),
            ]
        } else {
            // Master instances: the frame block with growing room.
            [
                Formula("Width*0.5"),
                Formula("Height*0.5"),
                Formula("Width+0.25"),
                Formula("Height*1"),
                Formula("Width*0.5+0.125"),
                Formula("Height*0.5"),
            ]
        };
        for (name, val) in std::iter::zip(TXT_CELLS, block) {
            let cell = match val {
                Fixed(v) => Cell::value(format!("{v:.6}")),
                Formula(f) => Cell {
                    v: None,
                    f: Some(f.to_string()),
                    ..Cell::default()
                },
            };
            ed.apply(SetCell::new(Scope::Shape { page, shape: id }, name, cell))?;
        }
    }

    // Join the nodes with glued connectors — the autoconnect recipe:
    // a synthetic dynamic connector (clean-room cells) with walkglue
    // formulas and reroute triggers baked per corpus, plus the two
    // `<Connect>` records, all as one Macro per connection.
    for edge in starter.edges {
        let (from, to) = (&rects[edge.from], &rects[edge.to]);
        let (fc, tc) = (
            (from.0 + from.2 / 2.0, from.1 + from.3 / 2.0),
            (to.0 + to.2 / 2.0, to.1 + to.3 / 2.0),
        );
        // The loop-back leaves and enters on the shapes' RIGHT-edge
        // midpoints — pinned via STATIC connection-point glue
        // (`ToPart = 100 + ix`, `PAR(PNT(...))`) rather than walkglue,
        // so moving either shape keeps both ends on the right faces
        // and the obstacle router preserves the right-side detour
        // instead of flipping onto the center column (CodeRabbit
        // round).
        let (begin, from_static) = if edge.side_loop {
            let (ix, pt) = right_connection_row(&ed.doc, page, ids[edge.from], *from)
                .with_context(|| {
                    format!(
                        "side_loop source {} lacks a right connection point",
                        ids[edge.from]
                    )
                })?;
            (pt, Some(ix))
        } else {
            (attach_point(*from, tc), None)
        };
        let (end, to_static) = if edge.side_loop {
            let (ix, pt) =
                right_connection_row(&ed.doc, page, ids[edge.to], *to).with_context(|| {
                    format!(
                        "side_loop target {} lacks a right connection point",
                        ids[edge.to]
                    )
                })?;
            (pt, Some(ix))
        } else {
            (attach_point(*to, fc), None)
        };
        let loop_x = if edge.side_loop {
            (begin.0.max(end.0) + 0.55).min(A4.0 - 0.6)
        } else {
            0.0
        };
        let route = if edge.side_loop {
            Route::SideLoop(loop_x)
        } else if edge.drop_across {
            Route::DropAcross
        } else {
            Route::Auto
        };
        let conn = next_shape_id(&ed.doc, page);
        let mut shape = connector(conn, begin, end, route);
        match from_static {
            Some(ix) => bake_static_glue(&mut shape, true, ids[edge.from], ix, begin),
            None => bake_glue(&mut shape, true, ids[edge.from], begin),
        }
        match to_static {
            Some(ix) => bake_static_glue(&mut shape, false, ids[edge.to], ix, end),
            None => bake_glue(&mut shape, false, ids[edge.to], end),
        }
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
            // A loop-back's label rides its vertical run, right of
            // the turn column (the midpoint nudge would drop it on
            // the shapes' column, under the forward edge); its Y
            // uses a live formula (`Height*0.5`) so vertical moves
            // keep it centered on the loop.
            let (pin_x, pin_y_cell) = if edge.side_loop {
                (
                    loop_x - begin.0 + 0.3,
                    Cell {
                        v: None,
                        f: Some("Height*0.5".into()),
                        ..Cell::default()
                    },
                )
            } else {
                let (off_x, off_y) = if dx.abs() >= dy.abs() {
                    (0.0, 0.18)
                } else {
                    (0.18, 0.0)
                };
                (
                    dx / 2.0 + off_x,
                    Cell::value(format!("{:.6}", dy / 2.0 + off_y)),
                )
            };
            shape
                .sheet
                .set_cell("TxtPinX", Cell::value(format!("{pin_x:.6}")));
            shape.sheet.set_cell("TxtPinY", pin_y_cell);
            for (n, v) in [
                ("TxtWidth", 0.6),
                ("TxtHeight", 0.25),
                ("TxtLocPinX", 0.3),
                ("TxtLocPinY", 0.125),
            ] {
                shape.sheet.set_cell(n, Cell::value(format!("{v:.6}")));
            }
        }
        let from_conn = match from_static {
            Some(ix) => static_glue_connect(conn, true, ids[edge.from], ix),
            None => glue_connect(conn, true, ids[edge.from]),
        };
        let to_conn = match to_static {
            Some(ix) => static_glue_connect(conn, false, ids[edge.to], ix),
            None => glue_connect(conn, false, ids[edge.to]),
        };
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
                    connect: from_conn,
                }),
                Box::new(AddConnect {
                    owner: dc_core::ConnectsOwner::Page(page),
                    connect: to_conn,
                }),
            ],
        ))?;
    }

    // The package kind: a `.vstx` is a TEMPLATE — the main part's
    // content type must say so, like every shipped Visio template
    // (CodeRabbit round; the writer preserves a parsed kind, and this
    // model is blank-derived — drawing — so the kind is authored).
    ed.doc.main_content_type = Some(vsdx::opc::CT_TEMPLATE_MAIN.into());
    ed.save_as(out)
        .with_context(|| format!("saving starter template to {}", out.display()))
}

/// The parsed stencil, read and parsed once per run.
fn stencil_by_name<'a>(
    stencils: &'a mut HashMap<&'static str, Document>,
    stem: &'static str,
) -> Result<&'a Document> {
    if !stencils.contains_key(stem) {
        let path = format!("{STENCILS_DIR}/{stem}.vssx");
        let bytes = std::fs::read(&path).with_context(|| format!("reading stencil {path}"))?;
        let doc =
            vsdx::parse::parse_bytes(&bytes).with_context(|| format!("parsing stencil {path}"))?;
        stencils.insert(stem, doc);
    }
    Ok(stencils.get(stem).expect("just inserted"))
}

/// The stencil master with this NameU.
fn master_by_name<'a>(stencil: &'a Document, name: &str, stem: &str) -> Result<&'a Master> {
    stencil
        .masters
        .iter()
        .find(|m| m.name_u.as_deref() == Some(name))
        .with_context(|| format!("the {stem} stencil carries no {name:?} master"))
}

/// One plain-geometry labeled rectangle — Tarahi-authored art for
/// lanes and panels. Geometry rows are formula-authored (`Width*1`,
/// `Height*1`) so the outline tracks a later resize; the pin sits at
/// the shape's center the Visio way.
fn rectangle(id: i64, at: (f64, f64), size: (f64, f64)) -> Shape {
    let mut s = Shape {
        id,
        type_: Some("Shape".into()),
        name_u: Some(format!("Rectangle.{id}")),
        ..Shape::default()
    };
    for (n, v) in [
        ("PinX", at.0),
        ("PinY", at.1),
        ("Width", size.0),
        ("Height", size.1),
        ("LocPinX", size.0 / 2.0),
        ("LocPinY", size.1 / 2.0),
    ] {
        s.sheet.set_cell(n, Cell::value(format!("{v:.6}")));
    }
    let formula = |f: &str| Cell {
        v: None,
        f: Some(f.to_string()),
        ..Cell::default()
    };
    let corner = |ix: i64, t: &str, x: &str, y: &str| Row {
        ix,
        t: Some(t.to_string()),
        cells: vec![("X".to_string(), formula(x)), ("Y".to_string(), formula(y))],
        ..Row::default()
    };
    let mut geo = Section {
        name: "Geometry".to_string(),
        ix: 0,
        ..Section::default()
    };
    geo.rows.push(corner(1, "MoveTo", "0", "0"));
    geo.rows.push(corner(2, "LineTo", "Width*1", "0"));
    geo.rows.push(corner(3, "LineTo", "Width*1", "Height*1"));
    geo.rows.push(corner(4, "LineTo", "0", "Height*1"));
    geo.rows.push(corner(5, "LineTo", "0", "0"));
    s.sheet.children.push(SheetChild::Section(geo));
    s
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

/// The authored route shape of one starter edge.
enum Route {
    /// Straight when aligned, else the dominant-axis elbow — the
    /// default.
    Auto,
    /// The org-chart walk: down to the mid-gap, across, then down
    /// into the target's top.
    DropAcross,
    /// The decision loop-back: out the right sides to `x`, around,
    /// and back in — a straight return would overlap the forward
    /// edge between vertically aligned shapes.
    SideLoop(f64),
}

/// A synthetic dynamic connector (clean-room cells, no Microsoft
/// content) from `begin` to `end`, page inches y-up: the corpus
/// model — signed Width/Height derived from the endpoints, pin at
/// the midpoint, an end arrowhead, and right-angle routing.
fn connector(id: i64, begin: (f64, f64), end: (f64, f64), route: Route) -> Shape {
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
    // per route point, no padding: the renderer now tolerates
    // repeated endpoint rows (#555 fixed the head frames), but the
    // minimal walk stays this generator's convention. Straight runs
    // are MoveTo + LineTo (the corpus arrows.vsdx shape); elbow runs
    // add the corner row. Straight wins for an axis-aligned pair
    // whatever the route flavor — a vertical drop-across would
    // degenerate to repeated rows — except the loop-back, whose
    // point is the detour.
    let straight = !matches!(route, Route::SideLoop(_)) && (dx.abs() < 1e-9 || dy.abs() < 1e-9);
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
    if let Route::SideLoop(loop_x) = route {
        // Out the right side, up (or down) the turn column, back in —
        // every segment non-degenerate (the generator's minimal-walk
        // convention): the turn column sits strictly right of both
        // attach points.
        let lx = loop_x - begin.0;
        geo.rows.push(row(2, "LineTo", (lx, 0.0)));
        geo.rows.push(row(3, "LineTo", (lx, dy)));
        geo.rows.push(row(4, "LineTo", (dx, dy)));
    } else if straight {
        geo.rows.push(row(2, "LineTo", (dx, dy)));
    } else if matches!(route, Route::DropAcross) {
        // The org-chart walk: drop to the mid-gap, across, then down
        // into the target's top — three interior points, all
        // non-degenerate (the generator's minimal-walk convention).
        geo.rows.push(row(2, "LineTo", (0.0, dy / 2.0)));
        geo.rows.push(row(3, "LineTo", (dx, dy / 2.0)));
        geo.rows.push(row(4, "LineTo", (dx, dy)));
    } else {
        // The elbow runs along the dominant axis first: horizontal
        // runs leave at (dx, 0), vertical runs at (0, dy).
        let elbow = if dx.abs() >= dy.abs() {
            (dx, 0.0)
        } else {
            (0.0, dy)
        };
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

/// Locate the connection-point row on `shape_id` (own sheet first,
/// else its master root — matching `RerouteConnectors`) closest to
/// the right-edge midpoint `(w, h / 2)`.
fn right_connection_row(
    doc: &Document,
    page: i64,
    shape_id: i64,
    rect: (f64, f64, f64, f64),
) -> Option<(i64, (f64, f64))> {
    let p = doc.pages.iter().find(|p| p.id == page)?;
    let sh = vsdx::model::find_shape_by_id(&p.shapes, shape_id)?;
    let want = (rect.2, rect.3 / 2.0);
    let pick = |sheet: &vsdx::model::Sheet| -> Option<(i64, (f64, f64))> {
        let mut best: Option<(f64, i64, (f64, f64))> = None;
        for sec in sheet.sections_named("Connection") {
            for row in &sec.rows {
                let (Some(x), Some(y)) = (
                    row.cell("X").and_then(|c| c.numeric()),
                    row.cell("Y").and_then(|c| c.numeric()),
                ) else {
                    continue;
                };
                let d = (x - want.0).hypot(y - want.1);
                if d < 0.05 && best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, row.ix, (rect.0 + x, rect.1 + y)));
                }
            }
        }
        best.map(|(_, ix, pt)| (ix, pt))
    };
    pick(&sh.sheet).or_else(|| {
        sh.master
            .and_then(|mid| doc.master(mid))
            .and_then(|m| m.shapes.first())
            .and_then(|root| pick(&root.sheet))
    })
}

/// Bake static connection-point glue (`PAR(PNT(Sheet.N!Connections.X…))`)
/// onto one end of a connector (corpus static glue — no walkglue
/// trigger).
fn bake_static_glue(shape: &mut Shape, begin: bool, target: i64, row_ix: i64, attach: (f64, f64)) {
    let cells = if begin {
        ["BeginX", "BeginY"]
    } else {
        ["EndX", "EndY"]
    };
    let f = format!(
        "PAR(PNT(Sheet.{target}!Connections.X{row_ix},Sheet.{target}!Connections.Y{row_ix}))"
    );
    for (cell, v) in cells.into_iter().zip([attach.0, attach.1]) {
        shape.sheet.set_cell(
            cell,
            Cell {
                v: Some(format!("{v:.6}")),
                f: Some(f.clone()),
                ..Cell::default()
            },
        );
    }
}

/// The `<Connect>` record for static connection-point glue
/// (`ToCell="Connections.X{ix}"`, `ToPart = 100 + ix`).
fn static_glue_connect(conn: i64, begin: bool, target: i64, row_ix: i64) -> dc_core::Connect {
    let (from_cell, from_part) = if begin {
        ("BeginX", PART_BEGIN_X)
    } else {
        ("EndX", PART_END_X)
    };
    dc_core::Connect::new(
        conn,
        from_cell,
        from_part,
        target,
        format!("Connections.X{row_ix}"),
        100 + row_ix,
    )
}
