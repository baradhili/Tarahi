//! The find-in-drawing search engine (GitHub #115, phase 1): one test
//! per target class × scope × option, over in-code documents — the
//! `dc-core` harness pattern (`tests/spell.rs`). The contract under
//! test is the issue's phase-1 spec: matches in each target class
//! (shape text, shape data, shape name, user-defined cell), honoring
//! scope (Selection / Current page / All pages) and options (match
//! case, whole words only), with nested `sub_shapes` traversed and
//! the deterministic Find-Next order (page order, shape-tree order,
//! target class).

use dc_core::find::{
    find_first_object_hits, find_matches, match_snippet, FindOptions, FindScope, FindTarget,
    FindTargetClass, FindTargets,
};
use dc_core::{Command as _, ReplaceTextRange, Scope};
use vsdx::model::{
    Cell, Document, IndexChild, Master, Page, Row, Section, Shape, Sheet, SheetChild,
};

// -- fixtures ---------------------------------------------------------

fn page(id: i64, shapes: Vec<Shape>) -> Page {
    Page {
        id,
        name: format!("P{id}"),
        attrs: vec![
            ("ID".into(), id.to_string()),
            ("NameU".into(), format!("P{id}")),
        ],
        children: vec![IndexChild::Sheet {
            tag: "PageSheet".into(),
            sheet: Sheet::default(),
        }],
        shapes,
        ..Page::default()
    }
}

fn doc(pages: Vec<Page>) -> Document {
    Document {
        pages,
        ..Document::default()
    }
}

/// A shape with plain text (`text_raw` seed, the package-parsed form).
fn text_shape(id: i64, name_u: Option<&str>, raw: &str) -> Shape {
    Shape {
        id,
        name_u: name_u.map(str::to_string),
        type_: Some("Shape".into()),
        sheet: Sheet {
            text_raw: Some(raw.to_string()),
            text: Some(raw.to_string()),
            ..Sheet::default()
        },
        ..Shape::default()
    }
}

fn group(id: i64, name_u: Option<&str>, sub_shapes: Vec<Shape>) -> Shape {
    Shape {
        id,
        name_u: name_u.map(str::to_string),
        type_: Some("Group".into()),
        sub_shapes,
        ..Shape::default()
    }
}

fn value_row(name: &str, value: &str) -> Row {
    Row {
        n: Some(name.to_string()),
        cells: vec![("Value".into(), Cell::value(value))],
        ..Row::default()
    }
}

fn deleted_value_row(name: &str, value: &str) -> Row {
    Row {
        attrs: vec![("Del".into(), "1".into())],
        ..value_row(name, value)
    }
}

fn section(name: &str, rows: Vec<Row>) -> SheetChild {
    SheetChild::Section(Section {
        name: name.to_string(),
        rows,
        ..Section::default()
    })
}

/// A shape carrying text plus `Prop`/`User` rows.
fn rich_shape(
    id: i64,
    name_u: Option<&str>,
    raw: Option<&str>,
    prop: Vec<Row>,
    user: Vec<Row>,
) -> Shape {
    let mut children = Vec::new();
    if !prop.is_empty() {
        children.push(section("Prop", prop));
    }
    if !user.is_empty() {
        children.push(section("User", user));
    }
    Shape {
        id,
        name_u: name_u.map(str::to_string),
        type_: Some("Shape".into()),
        sheet: Sheet {
            text_raw: raw.map(str::to_string),
            text: raw.map(str::to_string),
            children,
            ..Sheet::default()
        },
        ..Shape::default()
    }
}

/// A page instance of master `mid` (no local sheet content).
fn instance(id: i64, mid: i64) -> Shape {
    Shape {
        id,
        master: Some(mid),
        type_: Some("Shape".into()),
        ..Shape::default()
    }
}

fn all_targets() -> FindOptions {
    FindOptions {
        targets: FindTargets::all(),
        ..FindOptions::default()
    }
}

/// Every match as `(page, shape, class, row-or-None)` — compact to
/// assert whole ordering vectors at once.
fn brief(ms: &[dc_core::FindMatch]) -> Vec<(i64, i64, FindTargetClass, Option<&str>)> {
    ms.iter()
        .map(|m| {
            let row = match &m.target {
                FindTarget::ShapeData { row, .. } | FindTarget::UserCell { row, .. } => {
                    Some(row.as_str())
                }
                _ => None,
            };
            (m.page, m.shape, m.target.class(), row)
        })
        .collect()
}

// -- scope × text ------------------------------------------------------

#[test]
fn text_all_pages_in_page_and_tree_order() {
    let d = doc(vec![
        page(
            0,
            vec![
                text_shape(1, None, "hit one"),
                group(
                    2,
                    None,
                    vec![
                        text_shape(3, None, "hit two"),
                        text_shape(4, None, "hit three"),
                    ],
                ),
                text_shape(5, None, "miss"),
            ],
        ),
        page(7, vec![text_shape(6, None, "hit four")]),
    ]);
    let got = find_matches(&d, "hit", FindScope::AllPages, &FindOptions::default());
    // Page order (0 before 7), shape-tree pre-order (1, then the
    // group's members 3 and 4), miss excluded.
    assert_eq!(
        brief(&got),
        vec![
            (0, 1, FindTargetClass::Text, None),
            (0, 3, FindTargetClass::Text, None),
            (0, 4, FindTargetClass::Text, None),
            (7, 6, FindTargetClass::Text, None),
        ]
    );
}

#[test]
fn text_scope_current_page_only() {
    let d = doc(vec![
        page(0, vec![text_shape(1, None, "hit here")]),
        page(7, vec![text_shape(2, None, "hit there")]),
    ]);
    let got = find_matches(
        &d,
        "hit",
        FindScope::CurrentPage(7),
        &FindOptions::default(),
    );
    assert_eq!(brief(&got), vec![(7, 2, FindTargetClass::Text, None)]);
    // A page id nothing owns matches nothing.
    assert!(find_matches(
        &d,
        "hit",
        FindScope::CurrentPage(9),
        &FindOptions::default()
    )
    .is_empty());
}

#[test]
fn text_scope_selection_includes_the_group_subtree() {
    let d = doc(vec![page(
        0,
        vec![
            text_shape(1, None, "hit one"),
            group(
                2,
                None,
                vec![
                    text_shape(3, None, "hit two"),
                    text_shape(4, None, "hit three"),
                ],
            ),
            text_shape(5, None, "hit four"),
        ],
    )]);
    // Selecting the group searches its members; the rest of the page
    // stays out.
    let got = find_matches(
        &d,
        "hit",
        FindScope::Selection(&[(0, 2)]),
        &FindOptions::default(),
    );
    assert_eq!(
        brief(&got),
        vec![
            (0, 3, FindTargetClass::Text, None),
            (0, 4, FindTargetClass::Text, None),
        ]
    );
    // Selecting one sub-shape (group-edit style) searches only it.
    let got = find_matches(
        &d,
        "hit",
        FindScope::Selection(&[(0, 4)]),
        &FindOptions::default(),
    );
    assert_eq!(brief(&got), vec![(0, 4, FindTargetClass::Text, None)]);
    // A multi-selection keeps tree order.
    let got = find_matches(
        &d,
        "hit",
        FindScope::Selection(&[(0, 5), (0, 1)]),
        &FindOptions::default(),
    );
    assert_eq!(
        brief(&got),
        vec![
            (0, 1, FindTargetClass::Text, None),
            (0, 5, FindTargetClass::Text, None),
        ]
    );
    // Selection on another page leaves this page alone.
    let got = find_matches(
        &d,
        "hit",
        FindScope::Selection(&[(3, 1)]),
        &FindOptions::default(),
    );
    assert!(got.is_empty());
}

// -- target classes ----------------------------------------------------

#[test]
fn default_targets_are_shape_text_only() {
    let d = doc(vec![page(
        0,
        vec![rich_shape(
            1,
            Some("alpha"),
            Some("alpha text"),
            vec![value_row("k", "alpha")],
            vec![value_row("u", "alpha")],
        )],
    )]);
    let got = find_matches(&d, "alpha", FindScope::AllPages, &FindOptions::default());
    assert_eq!(brief(&got), vec![(0, 1, FindTargetClass::Text, None)]);
}

#[test]
fn target_class_order_within_a_shape_is_text_data_name_user() {
    let d = doc(vec![page(
        0,
        vec![rich_shape(
            1,
            Some("alpha"),
            Some("alpha beta alpha"),
            vec![value_row("k", "alpha")],
            vec![value_row("u", "alpha")],
        )],
    )]);
    let got = find_matches(&d, "alpha", FindScope::AllPages, &all_targets());
    // Spec 2's checkbox order inside one shape: text spans ascending,
    // then shape data, then shape name, then user-defined cell.
    assert_eq!(
        brief(&got),
        vec![
            (0, 1, FindTargetClass::Text, None),
            (0, 1, FindTargetClass::Text, None),
            (0, 1, FindTargetClass::ShapeData, Some("k")),
            (0, 1, FindTargetClass::ShapeName, None),
            (0, 1, FindTargetClass::UserCell, Some("u")),
        ]
    );
    // The two text matches are the plain spans, in order.
    assert_eq!(got[0].target, FindTarget::Text { start: 0, len: 5 });
    assert_eq!(got[1].target, FindTarget::Text { start: 11, len: 5 });
}

#[test]
fn shape_data_matches_prop_values_with_row_name_and_span() {
    let d = doc(vec![page(
        0,
        vec![rich_shape(
            1,
            None,
            None,
            vec![
                value_row("Owner", "Ada hit"),
                value_row("Note", "hit and hit again"),
            ],
            vec![],
        )],
    )]);
    let opts = FindOptions {
        targets: FindTargets {
            shape_data: true,
            ..FindTargets::default()
        },
        ..FindOptions::default()
    };
    let got = find_matches(&d, "hit", FindScope::AllPages, &opts);
    assert_eq!(
        got.iter().map(|m| m.target.clone()).collect::<Vec<_>>(),
        vec![
            FindTarget::ShapeData {
                section: 0,
                row: "Owner".into(),
                start: 4,
                len: 3
            },
            FindTarget::ShapeData {
                section: 0,
                row: "Note".into(),
                start: 0,
                len: 3
            },
            FindTarget::ShapeData {
                section: 0,
                row: "Note".into(),
                start: 8,
                len: 3
            },
        ]
    );
}

#[test]
fn user_cell_matches_user_values() {
    let d = doc(vec![page(
        0,
        vec![rich_shape(
            1,
            None,
            None,
            vec![],
            vec![value_row("Status", "hit ready")],
        )],
    )]);
    let opts = FindOptions {
        targets: FindTargets {
            user_cell: true,
            ..FindTargets::default()
        },
        ..FindOptions::default()
    };
    let got = find_matches(&d, "hit", FindScope::AllPages, &opts);
    assert_eq!(
        got.iter().map(|m| m.target.clone()).collect::<Vec<_>>(),
        vec![FindTarget::UserCell {
            section: 0,
            row: "Status".into(),
            start: 0,
            len: 3
        }]
    );
}

#[test]
fn shape_name_matches_name_u() {
    let d = doc(vec![page(
        0,
        vec![text_shape(1, Some("hit box"), "unrelated text")],
    )]);
    let opts = FindOptions {
        targets: FindTargets {
            shape_name: true,
            ..FindTargets::default()
        },
        ..FindOptions::default()
    };
    let got = find_matches(&d, "hit", FindScope::AllPages, &opts);
    assert_eq!(
        got.iter().map(|m| m.target.clone()).collect::<Vec<_>>(),
        vec![FindTarget::ShapeName { start: 0, len: 3 }]
    );
}

// -- options -----------------------------------------------------------

#[test]
fn match_case_option_distinguishes() {
    let d = doc(vec![page(
        0,
        vec![text_shape(1, None, "Draft draft DRAFT")],
    )]);
    // Default: case-insensitive — all three.
    let got = find_matches(&d, "draft", FindScope::AllPages, &FindOptions::default());
    assert_eq!(got.len(), 3);
    // Match case: only the lowercase one.
    let opts = FindOptions {
        match_case: true,
        ..FindOptions::default()
    };
    let got = find_matches(&d, "draft", FindScope::AllPages, &opts);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].target, FindTarget::Text { start: 6, len: 5 });
    // Case-insensitivity folds per character: "GROSS" finds "gross",
    // while "ß" never folds to "SS" under the simple fold (a full
    // string fold would change the char count and shift every span).
    let d = doc(vec![page(0, vec![text_shape(1, None, "Größe gross")])]);
    let got = find_matches(&d, "GROSS", FindScope::AllPages, &FindOptions::default());
    assert_eq!(got.len(), 1);
}

#[test]
fn whole_words_option_requires_word_edges() {
    let d = doc(vec![page(
        0,
        vec![text_shape(
            1,
            None,
            "connect. connector connects connect_size reconnect connect",
        )],
    )]);
    let opts = FindOptions {
        whole_words: true,
        ..FindOptions::default()
    };
    let got = find_matches(&d, "connect", FindScope::AllPages, &opts);
    // Only the punctuation-bounded and edge occurrences: the
    // underscore neighbor and every suffix/prefix derivation stay
    // out.
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].target, FindTarget::Text { start: 0, len: 7 });
    assert_eq!(got[1].target, FindTarget::Text { start: 51, len: 7 });
    // Without the option, everything matches.
    let got = find_matches(&d, "connect", FindScope::AllPages, &FindOptions::default());
    assert_eq!(got.len(), 6);
}

// -- text projection ---------------------------------------------------

#[test]
fn field_cached_display_is_searched_and_spans_feed_replace_text_range() {
    // The plain projection includes the field's cached display; the
    // span coordinates are the ones ReplaceTextRange splices — the
    // marker survives byte-identical (never SetText's flattening
    // store).
    let raw = "Draft <fld IX='0'>1.5m</fld> tail";
    let mut d = doc(vec![page(0, vec![text_shape(1, None, raw)])]);
    let got = find_matches(&d, "tail", FindScope::AllPages, &FindOptions::default());
    assert_eq!(got.len(), 1);
    // "Draft " (6) + "1.5m" (4) + " " (1) = 11 plain chars first.
    assert_eq!(got[0].target, FindTarget::Text { start: 11, len: 4 });
    // The field's cached display itself is searchable.
    let got = find_matches(&d, "1.5m", FindScope::AllPages, &FindOptions::default());
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].target, FindTarget::Text { start: 6, len: 4 });
    // Phase 3's write path consumes the coordinates today: splice the
    // "tail" match and the marker survives.
    let m = find_matches(&d, "tail", FindScope::AllPages, &FindOptions::default())
        .pop()
        .expect("tail match");
    let FindTarget::Text { start, len } = m.target else {
        panic!("text match");
    };
    let mut cmd = ReplaceTextRange::new(Scope::Shape { page: 0, shape: 1 }, start, len, "end");
    cmd.apply(&mut d).expect("splice");
    let sh = vsdx::model::find_shape_by_id(&d.pages[0].shapes, 1).unwrap();
    assert_eq!(
        sh.sheet.text_raw.as_deref(),
        Some("Draft <fld IX='0'>1.5m</fld> end")
    );
}

#[test]
fn master_inherited_text_and_rows_match_against_the_instance() {
    // The spell check's effective text: an instance with no local text
    // carries its master's. Cell rows inherit the same way (the Shape
    // Data dialog's effective view) and match against the INSTANCE —
    // the scope phase 3's SetRowCell edit targets.
    let master_shape = rich_shape(
        1,
        Some("M root"),
        Some("master hit text"),
        vec![value_row("Owner", "hit owner")],
        vec![value_row("Status", "hit status")],
    );
    let d = Document {
        pages: vec![page(0, vec![instance(9, 5), text_shape(2, None, "miss")])],
        masters: vec![Master {
            id: 5,
            name_u: Some("M".into()),
            shapes: vec![master_shape],
            ..Master::default()
        }],
        ..Document::default()
    };
    let got = find_matches(&d, "hit", FindScope::AllPages, &all_targets());
    assert_eq!(
        brief(&got),
        vec![
            (0, 9, FindTargetClass::Text, None),
            (0, 9, FindTargetClass::ShapeData, Some("Owner")),
            (0, 9, FindTargetClass::UserCell, Some("Status")),
        ],
        "the master's name_u never matches — NameU targets the shape itself"
    );
}

#[test]
fn local_value_row_shadows_same_named_master_row() {
    let master_shape = rich_shape(
        1,
        None,
        None,
        vec![value_row("Owner", "beta"), value_row("Note", "gamma")],
        vec![],
    );
    let mut inst = rich_shape(9, None, None, vec![value_row("Owner", "alpha")], vec![]);
    inst.master = Some(5);
    let d = Document {
        pages: vec![page(0, vec![inst])],
        masters: vec![Master {
            id: 5,
            name_u: Some("M".into()),
            shapes: vec![master_shape],
            ..Master::default()
        }],
        ..Document::default()
    };
    // The instance's row shadows the master's same-named row…
    assert!(find_matches(&d, "beta", FindScope::AllPages, &all_targets()).is_empty());
    let got = find_matches(&d, "alpha", FindScope::AllPages, &all_targets());
    assert_eq!(
        brief(&got),
        vec![(0, 9, FindTargetClass::ShapeData, Some("Owner"))]
    );
    // …while a master-only row stays visible.
    let got = find_matches(&d, "gamma", FindScope::AllPages, &all_targets());
    assert_eq!(
        brief(&got),
        vec![(0, 9, FindTargetClass::ShapeData, Some("Note"))]
    );
}

#[test]
fn inh_local_row_does_not_shadow_the_master_value() {
    // A local `F='Inh'` row carries no value of its own — the master's
    // value is what shows, so it is what matches.
    let master_shape = rich_shape(1, None, None, vec![value_row("Owner", "beta")], vec![]);
    let inh_row = Row {
        n: Some("Owner".into()),
        cells: vec![(
            "Value".into(),
            Cell {
                f: Some("Inh".into()),
                ..Cell::default()
            },
        )],
        ..Row::default()
    };
    let mut inst = rich_shape(9, None, None, vec![inh_row], vec![]);
    inst.master = Some(5);
    let d = Document {
        pages: vec![page(0, vec![inst])],
        masters: vec![Master {
            id: 5,
            name_u: Some("M".into()),
            shapes: vec![master_shape],
            ..Master::default()
        }],
        ..Document::default()
    };
    let got = find_matches(&d, "beta", FindScope::AllPages, &all_targets());
    assert_eq!(
        brief(&got),
        vec![(0, 9, FindTargetClass::ShapeData, Some("Owner"))]
    );
}

#[test]
fn deleted_rows_are_not_searched() {
    let d = doc(vec![page(
        0,
        vec![rich_shape(
            1,
            None,
            None,
            vec![deleted_value_row("Gone", "hit"), value_row("Here", "hit")],
            vec![],
        )],
    )]);
    let got = find_matches(&d, "hit", FindScope::AllPages, &all_targets());
    assert_eq!(
        brief(&got),
        vec![(0, 1, FindTargetClass::ShapeData, Some("Here"))]
    );
}

#[test]
fn local_tombstone_deletes_the_master_row_too() {
    // A local `Del='1'` row hides the master's same-named row (#293:
    // Visio honors the tombstone on open) — the inherited pass must
    // not resurrect it (CodeRabbit round on phase 1).
    let master_shape = rich_shape(
        1,
        None,
        None,
        vec![value_row("Owner", "beta"), value_row("Note", "gamma")],
        vec![],
    );
    let tombstone = Row {
        n: Some("Owner".into()),
        attrs: vec![("Del".into(), "1".into())],
        ..Row::default()
    };
    let mut inst = rich_shape(9, None, None, vec![tombstone], vec![]);
    inst.master = Some(5);
    let d = Document {
        pages: vec![page(0, vec![inst])],
        masters: vec![Master {
            id: 5,
            name_u: Some("M".into()),
            shapes: vec![master_shape],
            ..Master::default()
        }],
        ..Document::default()
    };
    assert!(find_matches(&d, "beta", FindScope::AllPages, &all_targets()).is_empty());
    // A master row the tombstone does not name still shows.
    let got = find_matches(&d, "gamma", FindScope::AllPages, &all_targets());
    assert_eq!(
        brief(&got),
        vec![(0, 9, FindTargetClass::ShapeData, Some("Note"))]
    );
}

// -- matcher shape -----------------------------------------------------

#[test]
fn empty_needle_matches_nothing() {
    let d = doc(vec![page(0, vec![text_shape(1, Some("hit"), "hit")])]);
    assert!(find_matches(&d, "", FindScope::AllPages, &all_targets()).is_empty());
}

#[test]
fn unicode_offsets_count_characters_not_bytes() {
    let d = doc(vec![page(
        0,
        vec![text_shape(1, None, "Größe und Maßstab")],
    )]);
    let got = find_matches(&d, "und", FindScope::AllPages, &FindOptions::default());
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].target, FindTarget::Text { start: 6, len: 3 });
    let plain: String = vsdx::text::text_pieces("Größe und Maßstab")
        .iter()
        .map(|p| p.plain())
        .collect();
    let sliced: String = plain.chars().skip(6).take(3).collect();
    assert_eq!(sliced, "und");
}

#[test]
fn matches_are_leftmost_and_non_overlapping() {
    let d = doc(vec![page(0, vec![text_shape(1, None, "aaaa")])]);
    let got = find_matches(&d, "aa", FindScope::AllPages, &FindOptions::default());
    assert_eq!(
        got.iter().map(|m| m.target.clone()).collect::<Vec<_>>(),
        vec![
            FindTarget::Text { start: 0, len: 2 },
            FindTarget::Text { start: 2, len: 2 }
        ]
    );
    // A needle longer than the text never matches.
    assert!(find_matches(&d, "aaaaaa", FindScope::AllPages, &FindOptions::default()).is_empty());
}

// -- caret codes and width folding (phase 2) --------------------------

#[test]
fn caret_codes_search_the_special_characters() {
    // a, TAB, b, LF, c, soft hyphen, d, ^, e — one of each Special
    // entry's literal.
    let raw = "a\tb\nc\u{AD}d^e";
    let d = doc(vec![page(0, vec![text_shape(1, None, raw)])]);
    let find = |needle: &str| {
        find_matches(&d, needle, FindScope::AllPages, &FindOptions::default())
            .into_iter()
            .map(|m| m.target)
            .collect::<Vec<_>>()
    };
    assert_eq!(find("^t"), vec![FindTarget::Text { start: 1, len: 1 }]);
    assert_eq!(find("^p"), vec![FindTarget::Text { start: 3, len: 1 }]);
    assert_eq!(find("^-"), vec![FindTarget::Text { start: 5, len: 1 }]);
    assert_eq!(find("^^"), vec![FindTarget::Text { start: 7, len: 1 }]);
    // Codes combine with literals.
    assert_eq!(find("b^pc"), vec![FindTarget::Text { start: 2, len: 3 }]);
}

#[test]
fn unrecognized_or_trailing_caret_stays_literal() {
    let d = doc(vec![page(0, vec![text_shape(1, None, "a^x b^")])]);
    let got = find_matches(&d, "^x", FindScope::AllPages, &FindOptions::default());
    assert_eq!(
        got.iter().map(|m| m.target.clone()).collect::<Vec<_>>(),
        vec![FindTarget::Text { start: 1, len: 2 }]
    );
    let got = find_matches(&d, "b^", FindScope::AllPages, &FindOptions::default());
    assert_eq!(
        got.iter().map(|m| m.target.clone()).collect::<Vec<_>>(),
        vec![FindTarget::Text { start: 4, len: 2 }]
    );
}

#[test]
fn any_character_wildcard_matches_exactly_one_char() {
    let d = doc(vec![page(0, vec![text_shape(1, None, "hot hat ht ho")])]);
    let got = find_matches(&d, "h^?t", FindScope::AllPages, &FindOptions::default());
    let spans: Vec<FindTarget> = got.iter().map(|m| m.target.clone()).collect();
    assert_eq!(
        spans,
        vec![
            FindTarget::Text { start: 0, len: 3 }, // hot
            FindTarget::Text { start: 4, len: 3 }, // hat
        ],
        "the two-letter `ht` never matches; each wildcard eats one char"
    );
}

#[test]
fn match_width_folds_fullwidth_forms() {
    // ＡＢＣ is fullwidth; 　(U+3000) is the ideographic space.
    let d = doc(vec![page(0, vec![text_shape(1, None, "ＡＢＣ　Ｄ")])]);
    let plain_opts = FindOptions::default();
    assert!(
        find_matches(&d, "abc", FindScope::AllPages, &plain_opts).is_empty(),
        "without the fold the widths differ"
    );
    let opts = FindOptions {
        match_width: true,
        ..FindOptions::default()
    };
    assert_eq!(find_matches(&d, "abc", FindScope::AllPages, &opts).len(), 1);
    assert_eq!(find_matches(&d, "c d", FindScope::AllPages, &opts).len(), 1);
    // The fold is symmetric: a fullwidth NEEDLE finds halfwidth text.
    let d = doc(vec![page(0, vec![text_shape(1, None, "width fold")])]);
    assert_eq!(
        find_matches(&d, "ＷＩＤＴＨ", FindScope::AllPages, &opts).len(),
        1
    );
}

// -- replace (phase 3) -------------------------------------------------

use dc_core::find::{decode_replacement, replace_all_command, replace_command};
use dc_core::Editor;
use dc_core::FindMatch;

fn ed_with_shapes(shapes: Vec<Shape>) -> Editor {
    Editor::new(doc(vec![page(0, shapes)]))
}

#[test]
fn decode_replacement_expands_caret_codes() {
    assert_eq!(decode_replacement("a^tb^pc^-d^^e"), "a\tb\nc\u{AD}d^e");
    // `^?` is a search wildcard and stays literal; stray carets too.
    assert_eq!(decode_replacement("^?x^"), "^?x^");
}

#[test]
fn replace_command_splices_text_and_preserves_field_markers() {
    // Field safety (#115 acceptance): replacing on a field-bearing
    // shape goes through ReplaceTextRange — the `<fld>` marker
    // survives byte-identical, never SetText's flattening store.
    let raw = "Draft <fld IX='0'>1.5m</fld> tail";
    let mut ed = ed_with_shapes(vec![text_shape(1, None, raw)]);
    let m = find_matches(
        &ed.doc,
        "tail",
        FindScope::AllPages,
        &FindOptions::default(),
    )
    .pop()
    .unwrap();
    let cmd = replace_command(&ed.doc, &m, "end").expect("text command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(
        sh.sheet.text_raw.as_deref(),
        Some("Draft <fld IX='0'>1.5m</fld> end")
    );
    // Replacing INSIDE the field's cached display splices the display
    // with the markers intact.
    let m = find_matches(
        &ed.doc,
        "1.5m",
        FindScope::AllPages,
        &FindOptions::default(),
    )
    .pop()
    .unwrap();
    let cmd = replace_command(&ed.doc, &m, "2.0m").expect("text command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(
        sh.sheet.text_raw.as_deref(),
        Some("Draft <fld IX='0'>2.0m</fld> end")
    );
    // Undo restores the exact prior state each step.
    ed.history.undo(&mut ed.doc).unwrap();
    ed.history.undo(&mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(sh.sheet.text_raw.as_deref(), Some(raw));
}

#[test]
fn replace_command_writes_cell_values_through_set_row_cell() {
    let mut ed = ed_with_shapes(vec![rich_shape(
        1,
        None,
        None,
        vec![value_row("Owner", "Ada hit")],
        vec![value_row("Status", "hit ready")],
    )]);
    let opts = FindOptions {
        targets: FindTargets::all(),
        ..FindOptions::default()
    };
    let m = find_matches(&ed.doc, "hit", FindScope::AllPages, &opts)
        .first()
        .cloned()
        .unwrap();
    assert_eq!(m.target.class(), FindTargetClass::ShapeData);
    let cmd = replace_command(&ed.doc, &m, "miss").expect("cell command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(
        sh.sheet.sections_named("Prop")[0]
            .named_row("Owner")
            .unwrap()
            .cell("Value")
            .unwrap()
            .v,
        Some("Ada miss".to_string())
    );
    ed.history.undo(&mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(
        sh.sheet.sections_named("Prop")[0]
            .named_row("Owner")
            .unwrap()
            .cell("Value")
            .unwrap()
            .v,
        Some("Ada hit".to_string())
    );
}

/// #433 CodeRabbit round: a LOCAL legacy `Prop` row shadows the
/// master's canonical `Property` row of the same name in the matches
/// AND in the replace's resolution — the splice must edit the value
/// that matched, and the write lands in the local row's own section.
#[test]
fn local_legacy_row_shadows_master_property_in_match_and_replace() {
    let mut ed = ed_with_shapes(vec![
        rich_shape(1, None, None, vec![value_row("Owner", "Ada hit")], vec![]),
        instance(2, 7),
    ]);
    // The master's row is canonical-spelled and would be found if the
    // resolver preferred the inherited canonical section over the
    // local legacy one.
    let mut master_row = rich_shape(
        5,
        None,
        None,
        vec![value_row("Owner", "master hit value")],
        vec![],
    );
    for child in master_row.sheet.children.iter_mut() {
        if let vsdx::model::SheetChild::Section(sec) = child {
            if sec.name == "Prop" {
                sec.name = "Property".into();
            }
        }
    }
    ed.doc.masters.push(vsdx::model::Master {
        id: 7,
        shapes: vec![master_row],
        ..vsdx::model::Master::default()
    });
    let matches = find_matches(&ed.doc, "hit", FindScope::AllPages, &all_targets());
    let shape_data: Vec<_> = matches
        .iter()
        .filter(|m| m.target.class() == FindTargetClass::ShapeData)
        .collect();
    assert_eq!(shape_data.len(), 2, "one row per shape: {matches:?}");
    // Shape 1's match is its LOCAL legacy row; shape 2's is the
    // master's inherited canonical row.
    let cmd = replace_command(&ed.doc, &matches[0], "miss").expect("cell command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(
        sh.sheet.sections_named("Prop")[0]
            .named_row("Owner")
            .unwrap()
            .cell("Value")
            .unwrap()
            .v,
        Some("Ada miss".to_string()),
        "the LOCAL legacy row is spliced"
    );
    assert!(
        sh.sheet.sections_named("Property").is_empty(),
        "no canonical fork materializes"
    );
}

/// A shape carrying one Owner row under EACH spelling, in separate
/// sections at the same IX — the real #433 sheet shape (local review
/// round 3: the old fixture renamed the section and pushed both rows
/// into ONE section, so spelling precedence was never exercised).
fn both_spelled_shape(canonical: Row, legacy: Row) -> Shape {
    let mut sheet = Sheet::default();
    sheet.children.push(section("Property", vec![canonical]));
    sheet.children.push(section("Prop", vec![legacy]));
    Shape {
        id: 1,
        type_: Some("Shape".into()),
        sheet,
        ..Shape::default()
    }
}

/// #433 CodeRabbit round 2: a tombstone decides only when the FIRST
/// spelling carrying the row is the deleted one — a live canonical
/// row renders a legacy tombstone moot (and vice versa), exactly the
/// matcher's claim order.
#[test]
fn tombstone_precedence_follows_the_spelling_claim_order() {
    // Live canonical row beside a legacy tombstone: the LIVE value
    // matches (local review round 3: the assertion used to search the
    // tombstone's cached value, which stays empty even if the live
    // row were wrongly suppressed too).
    let shape = both_spelled_shape(
        value_row("Owner", "Ada hit"),
        deleted_value_row("Owner", "gone"),
    );
    let ed = ed_with_shapes(vec![shape]);
    let matches = find_matches(&ed.doc, "hit", FindScope::AllPages, &all_targets());
    assert_eq!(matches.len(), 1, "the live canonical row matches");
    assert!(
        find_matches(&ed.doc, "gone", FindScope::AllPages, &all_targets()).is_empty(),
        "the moot legacy tombstone never matches"
    );
    // A canonical TOMBSTONE with a legacy live row is terminal: the
    // live legacy value is gone from the effective view.
    let shape = both_spelled_shape(
        deleted_value_row("Owner", "gone"),
        value_row("Owner", "Zoe hit"),
    );
    let ed = ed_with_shapes(vec![shape]);
    assert!(
        find_matches(&ed.doc, "hit", FindScope::AllPages, &all_targets()).is_empty(),
        "the canonical tombstone deletes the row in the effective view"
    );
}

/// #433 CodeRabbit round: one row name under BOTH spellings on one
/// sheet matches ONCE — the canonical row — and Replace All splices
/// one bucket once.
#[test]
fn both_spellings_of_one_row_match_once() {
    // One row name under BOTH spellings — separate sections, same IX
    // (local review round 3: the twin used to live in the renamed
    // canonical section itself).
    let shape = both_spelled_shape(value_row("Owner", "Ada hit"), value_row("Owner", "Zoe hit"));
    let mut ed = ed_with_shapes(vec![shape]);
    let matches = find_matches(&ed.doc, "hit", FindScope::AllPages, &all_targets());
    assert_eq!(
        matches.len(),
        1,
        "the canonical row claims the name: {matches:?}"
    );
    let (mac, count) = replace_all_command(&ed.doc, &matches, "HIT");
    assert_eq!(count, 1, "one span, spliced once");
    ed.history
        .apply(Box::new(mac.unwrap()), &mut ed.doc)
        .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(
        sh.sheet.sections_named("Property")[0]
            .named_row("Owner")
            .unwrap()
            .cell("Value")
            .unwrap()
            .v,
        Some("Ada HIT".to_string()),
        "the canonical row is the one spliced"
    );
}

/// #433 CodeRabbit round: a legacy row edited beside canonical
/// sections stays in its own section — its Type/Format cells ride
/// along, and no bare Value-only fork appears under `Property`.
#[test]
fn replace_edits_a_legacy_row_in_place_beside_canonical_sections() {
    let mut sheet = vsdx::model::Sheet::default();
    // Canonical section at a NONZERO IX (a sheet can carry Property
    // at IX 0 and IX 2) with an unrelated row.
    sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Property".into(),
            ix: 2,
            rows: vec![value_row("Other", "unrelated")],
            ..vsdx::model::Section::default()
        }));
    // The legacy row carries metadata a fork would strand.
    let mut state = value_row("State", "A hit");
    state
        .cells
        .push(("Type".into(), vsdx::model::Cell::value("4")));
    state
        .cells
        .push(("Format".into(), vsdx::model::Cell::value("A;B")));
    sheet
        .children
        .push(vsdx::model::SheetChild::Section(vsdx::model::Section {
            name: "Prop".into(),
            ix: 0,
            rows: vec![state],
            ..vsdx::model::Section::default()
        }));
    let mut ed = ed_with_shapes(vec![vsdx::model::Shape {
        id: 1,
        type_: Some("Shape".into()),
        sheet,
        ..vsdx::model::Shape::default()
    }]);
    let matches = find_matches(&ed.doc, "hit", FindScope::AllPages, &all_targets());
    assert_eq!(matches.len(), 1);
    let cmd = replace_command(&ed.doc, &matches[0], "X").expect("cell command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    let prop = &sh.sheet.sections_named("Prop")[0];
    let row = prop.named_row("State").unwrap();
    assert_eq!(
        row.cell("Value").unwrap().v,
        Some("A X".to_string()),
        "the legacy row is spliced in place"
    );
    assert_eq!(
        row.cell("Type").and_then(|c| c.v.clone()),
        Some("4".to_string()),
        "the row's metadata rides along"
    );
    assert!(
        sh.sheet
            .sections_named("Property")
            .iter()
            .all(|sec| sec.named_row("State").is_none()),
        "no Value-only Property.State fork"
    );
}

/// #433: the corpus spelling `Property` finds and replaces exactly
/// like the legacy `Prop` the older fixtures carry — and both the
/// single replace and the Replace All sweep write back into the
/// canonical section.
#[test]
fn find_and_replace_reads_the_corpus_property_spelling() {
    let mut shape = rich_shape(1, None, None, vec![value_row("Owner", "Ada hit")], vec![]);
    for child in shape.sheet.children.iter_mut() {
        if let vsdx::model::SheetChild::Section(sec) = child {
            if sec.name == "Prop" {
                sec.name = "Property".into();
            }
        }
    }
    let mut ed = ed_with_shapes(vec![shape]);
    let opts = FindOptions {
        targets: FindTargets::all(),
        ..FindOptions::default()
    };
    let matches = find_matches(&ed.doc, "hit", FindScope::AllPages, &opts);
    assert_eq!(matches.len(), 1, "the Property spelling is searched");
    let cmd = replace_command(&ed.doc, &matches[0], "miss").expect("cell command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(
        sh.sheet.sections_named("Property")[0]
            .named_row("Owner")
            .unwrap()
            .cell("Value")
            .unwrap()
            .v,
        Some("Ada miss".to_string()),
        "the single replace writes the canonical section"
    );
    // The Replace All sweep resolves and writes the same way.
    let matches = find_matches(&ed.doc, "miss", FindScope::AllPages, &opts);
    assert_eq!(matches.len(), 1);
    let (mac, count) = replace_all_command(&ed.doc, &matches, "HIT");
    assert_eq!(count, 1);
    ed.history
        .apply(Box::new(mac.unwrap()), &mut ed.doc)
        .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(
        sh.sheet.sections_named("Property")[0]
            .named_row("Owner")
            .unwrap()
            .cell("Value")
            .unwrap()
            .v,
        Some("Ada HIT".to_string()),
        "the sweep writes the canonical section"
    );
}

#[test]
fn replace_all_is_one_undo_across_shapes_and_spans() {
    let mut ed = ed_with_shapes(vec![
        text_shape(1, None, "hit one hit two"),
        text_shape(2, None, "no match"),
        text_shape(3, None, "hit three"),
    ]);
    let opts = FindOptions::default();
    let matches = find_matches(&ed.doc, "hit", FindScope::AllPages, &opts);
    assert_eq!(matches.len(), 3);
    let (mac, count) = replace_all_command(&ed.doc, &matches, "HIT");
    assert_eq!(count, 3);
    ed.history
        .apply(Box::new(mac.unwrap()), &mut ed.doc)
        .unwrap();
    let text = |ed: &Editor, id: i64| {
        vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, id)
            .unwrap()
            .sheet
            .text
            .clone()
            .unwrap()
    };
    assert_eq!(text(&ed, 1), "HIT one HIT two");
    assert_eq!(text(&ed, 2), "no match");
    assert_eq!(text(&ed, 3), "HIT three");
    // ONE undo restores the exact prior state of every shape.
    ed.history.undo(&mut ed.doc).unwrap();
    assert_eq!(text(&ed, 1), "hit one hit two");
    assert_eq!(text(&ed, 3), "hit three");
    assert!(ed.history.undo(&mut ed.doc).unwrap().is_none());
}

#[test]
fn replace_all_skips_name_matches_and_splices_cell_rows_once() {
    // A row with several matches becomes ONE full-value write; name
    // matches are not replaceable and are skipped.
    let mut ed = ed_with_shapes(vec![rich_shape(
        1,
        Some("hit name"),
        None,
        vec![value_row("Note", "hit and hit again")],
        vec![],
    )]);
    let opts = FindOptions {
        targets: FindTargets::all(),
        ..FindOptions::default()
    };
    let matches = find_matches(&ed.doc, "hit", FindScope::AllPages, &opts);
    assert_eq!(matches.len(), 3, "name + two cell spans: {matches:?}");
    let (mac, count) = replace_all_command(&ed.doc, &matches, "HIT");
    assert_eq!(count, 2, "only the cell spans replace");
    ed.history
        .apply(Box::new(mac.unwrap()), &mut ed.doc)
        .unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1).unwrap();
    assert_eq!(
        sh.sheet.sections_named("Prop")[0]
            .named_row("Note")
            .unwrap()
            .cell("Value")
            .unwrap()
            .v,
        Some("HIT and HIT again".to_string())
    );
    assert_eq!(sh.name_u.as_deref(), Some("hit name"), "NameU untouched");
}

#[test]
fn replace_command_refuses_a_tombstoned_row() {
    // The resolver's contract (CodeRabbit round on phase 3): a local
    // Del='1' row is TERMINAL — even a hand-fed stale match must not
    // resurrect the master's value through a replace write.
    let master_shape = rich_shape(1, None, None, vec![value_row("Owner", "beta")], vec![]);
    let tombstone = Row {
        n: Some("Owner".into()),
        attrs: vec![("Del".into(), "1".into())],
        ..Row::default()
    };
    let mut inst = rich_shape(9, None, None, vec![tombstone], vec![]);
    inst.master = Some(5);
    let d = Document {
        pages: vec![page(0, vec![inst])],
        masters: vec![Master {
            id: 5,
            name_u: Some("M".into()),
            shapes: vec![master_shape],
            ..Master::default()
        }],
        ..Document::default()
    };
    let m = FindMatch {
        page: 0,
        shape: 9,
        target: FindTarget::ShapeData {
            section: 0,
            row: "Owner".into(),
            start: 0,
            len: 4,
        },
    };
    assert!(replace_command(&d, &m, "gamma").is_none());
}

/// CodeRabbit round 4: a row with no effective value does not CLAIM a
/// name (the matcher's rule), so a placeholder must not stop the
/// resolver's tombstone walk either. A local canonical `F='Inh'`
/// placeholder used to decide the walk "live" before the legacy
/// tombstone of the same name was ever seen; the value lookup then
/// skipped both local rows and returned the master's, and a stale
/// hand-fed match wrote the master's value into the locally deleted
/// field. Fresh searches never produce that match — the tombstone
/// claims the key first — so only a stale one reaches the resolver.
#[test]
fn placeholder_row_does_not_bypass_a_tombstone_in_the_resolver() {
    let master_shape = rich_shape(1, None, None, vec![value_row("Owner", "beta")], vec![]);
    let placeholder = Row {
        n: Some("Owner".into()),
        cells: vec![(
            "Value".into(),
            Cell {
                v: Some("old".into()),
                f: Some("Inh".into()),
                ..Cell::default()
            },
        )],
        ..Row::default()
    };
    // The instance: the canonical placeholder beside a legacy tombstone.
    let mut inst = both_spelled_shape(placeholder, deleted_value_row("Owner", "gone"));
    inst.id = 9;
    inst.master = Some(5);
    let d = Document {
        pages: vec![page(0, vec![inst])],
        masters: vec![Master {
            id: 5,
            name_u: Some("M".into()),
            shapes: vec![master_shape],
            ..Master::default()
        }],
        ..Document::default()
    };
    // The matcher's view: the tombstone claims the key, so neither the
    // placeholder's stale cache nor the master's value is searchable.
    assert!(
        find_matches(&d, "beta", FindScope::AllPages, &all_targets()).is_empty(),
        "the tombstone deletes the row in the matcher's effective view"
    );
    assert!(
        find_matches(&d, "old", FindScope::AllPages, &all_targets()).is_empty(),
        "the placeholder's stale cache never matches"
    );
    let m = FindMatch {
        page: 0,
        shape: 9,
        target: FindTarget::ShapeData {
            section: 0,
            row: "Owner".into(),
            start: 0,
            len: 4,
        },
    };
    assert!(
        replace_command(&d, &m, "gamma").is_none(),
        "the placeholder does not shield the tombstone from a stale match"
    );
}

// -- PR review round: section IX, Inh caches, cell fidelity, seed --
// -------------------------------------------------------------------

fn prop_section(ix: i64, rows: Vec<Row>) -> SheetChild {
    SheetChild::Section(Section {
        name: "Prop".into(),
        ix,
        rows,
        ..Section::default()
    })
}

#[test]
fn cell_matches_carry_their_section_ix_and_replace_writes_that_section() {
    // Two same-named rows in two Prop sections: the match carries
    // its IX, and Replace writes the section that matched (the
    // resolver used to return the first section regardless).
    let mut sheet = Sheet::default();
    sheet
        .children
        .push(prop_section(0, vec![value_row("Note", "cat")]));
    sheet
        .children
        .push(prop_section(1, vec![value_row("Note", "hit hit")]));
    let mut ed = ed_with_shapes(vec![Shape {
        id: 1,
        sheet,
        ..Shape::default()
    }]);
    let opts = FindOptions {
        targets: FindTargets::all(),
        ..FindOptions::default()
    };
    let matches = find_matches(&ed.doc, "hit", FindScope::AllPages, &opts);
    assert_eq!(matches.len(), 2, "both spans of the IX 1 row");
    assert!(
        matches
            .iter()
            .all(|m| matches!(&m.target, FindTarget::ShapeData { section: 1, .. })),
        "the matches carry the section they live in: {:?}",
        matches
    );
    // Replacing the first hit touches ONLY IX 1.
    let cmd = replace_command(&ed.doc, &matches[0], "new").expect("command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let v = |ix: i64, ed: &Editor| {
        vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1)
            .unwrap()
            .sheet
            .section("Prop", ix)
            .unwrap()
            .named_row("Note")
            .unwrap()
            .cell("Value")
            .unwrap()
            .v
            .clone()
    };
    assert_eq!(v(0, &ed).as_deref(), Some("cat"), "IX 0 untouched");
    assert_eq!(v(1, &ed).as_deref(), Some("new hit"));
    // Replace All on the same shape: the other IX 1 span goes too,
    // still never touching IX 0.
    let matches = find_matches(&ed.doc, "hit", FindScope::AllPages, &opts);
    let (mac, count) = replace_all_command(&ed.doc, &matches, "new");
    assert_eq!(count, 1);
    ed.history
        .apply(Box::new(mac.unwrap()), &mut ed.doc)
        .unwrap();
    assert_eq!(v(0, &ed).as_deref(), Some("cat"));
    assert_eq!(v(1, &ed).as_deref(), Some("new new"));
}

#[test]
fn inh_cached_value_falls_through_to_the_master() {
    // An F='Inh' local row's cached V is a stale snapshot, not the
    // effective value: the master's value matches, the cache does
    // not, and the replace splices the MASTER's value into the
    // materialized local row.
    let master_shape = rich_shape(1, None, None, vec![value_row("Owner", "current")], vec![]);
    let inh_row = Row {
        n: Some("Owner".into()),
        cells: vec![(
            "Value".into(),
            Cell {
                v: Some("old".into()),
                f: Some("Inh".into()),
                ..Cell::default()
            },
        )],
        ..Row::default()
    };
    let mut inst = rich_shape(9, None, None, vec![inh_row], vec![]);
    inst.master = Some(5);
    let mut ed = Editor::new(Document {
        pages: vec![page(0, vec![inst])],
        masters: vec![Master {
            id: 5,
            name_u: Some("M".into()),
            shapes: vec![master_shape],
            ..Master::default()
        }],
        ..Document::default()
    });
    let opts = FindOptions {
        targets: FindTargets::all(),
        ..FindOptions::default()
    };
    assert!(
        find_matches(&ed.doc, "old", FindScope::AllPages, &opts).is_empty(),
        "the stale Inh cache never matches"
    );
    let m = find_matches(&ed.doc, "current", FindScope::AllPages, &opts)
        .pop()
        .unwrap();
    let cmd = replace_command(&ed.doc, &m, "fresh").expect("command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 9).unwrap();
    assert_eq!(
        sh.sheet
            .section("Prop", 0)
            .unwrap()
            .named_row("Owner")
            .unwrap()
            .cell("Value")
            .unwrap()
            .v
            .as_deref(),
        Some("fresh")
    );
}

#[test]
fn cell_replacement_preserves_unit_and_formula() {
    // The write copies the owning cell with only V changed: U and F
    // survive (a bare Cell::value dropped them).
    let unit_row = Row {
        n: Some("Cost".into()),
        cells: vec![(
            "Value".into(),
            Cell {
                v: Some("12 hit".into()),
                u: Some("PT".into()),
                f: Some("Length.1".into()),
                ..Cell::default()
            },
        )],
        ..Row::default()
    };
    let mut ed = ed_with_shapes(vec![Shape {
        id: 1,
        sheet: {
            let mut sh = Sheet::default();
            sh.children.push(prop_section(0, vec![unit_row]));
            sh
        },
        ..Shape::default()
    }]);
    let opts = FindOptions {
        targets: FindTargets::all(),
        ..FindOptions::default()
    };
    let m = find_matches(&ed.doc, "hit", FindScope::AllPages, &opts)[0].clone();
    let cmd = replace_command(&ed.doc, &m, "miss").expect("command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let c = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 1)
        .unwrap()
        .sheet
        .section("Prop", 0)
        .unwrap()
        .named_row("Cost")
        .unwrap()
        .cell("Value")
        .unwrap();
    assert_eq!(c.v.as_deref(), Some("12 miss"));
    assert_eq!(c.u.as_deref(), Some("PT"), "the unit survives the write");
    assert_eq!(c.f.as_deref(), Some("Length.1"), "the formula survives");
}

#[test]
fn marker_crossing_spans_stay_searchable_but_are_not_replaced() {
    // `h<cp IX='1'/>it` matches `hit` in the plain projection, but
    // the span crosses the marker and cannot splice: Replace
    // declines (advances), Replace All leaves it out of the macro
    // AND the count — the sweep never claims or rolls back a
    // replacement it could not make.
    let mut ed = ed_with_shapes(vec![
        text_shape(1, None, "plain hit"),
        text_shape(2, None, "h<cp IX='1'/>it"),
    ]);
    let matches = find_matches(&ed.doc, "hit", FindScope::AllPages, &FindOptions::default());
    assert_eq!(matches.len(), 2, "the crossing span still matches");
    assert!(
        matches.iter().any(|m| m.shape == 2),
        "the marker-crossing match is searchable"
    );
    let crossing = matches.iter().find(|m| m.shape == 2).unwrap().clone();
    assert!(replace_command(&ed.doc, &crossing, "NEW").is_none());
    let (mac, count) = replace_all_command(&ed.doc, &matches, "NEW");
    assert_eq!(count, 1, "only the splicable match counts");
    ed.history
        .apply(Box::new(mac.unwrap()), &mut ed.doc)
        .unwrap();
    let raw = |id: i64| {
        vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, id)
            .unwrap()
            .sheet
            .text_raw
            .clone()
            .unwrap()
    };
    assert_eq!(raw(1), "plain NEW");
    assert_eq!(
        raw(2),
        "h<cp IX='1'/>it",
        "the marker-crossing text is untouched"
    );
}

#[test]
fn replace_seeds_from_the_master_s_escaped_plain_text() {
    // A master with PLAIN text only (no raw): find matches on the
    // escaped-plain projection, and the splice materializes the
    // instance's local copy from that same seed (the command used
    // to reject the span as out of bounds).
    let master_shape = Shape {
        id: 1,
        sheet: Sheet {
            text: Some("keep hit tail".into()),
            ..Sheet::default()
        },
        ..Shape::default()
    };
    let mut ed = Editor::new(Document {
        pages: vec![page(0, vec![instance(9, 5)])],
        masters: vec![Master {
            id: 5,
            name_u: Some("M".into()),
            shapes: vec![master_shape],
            ..Master::default()
        }],
        ..Document::default()
    });
    let m = find_matches(&ed.doc, "hit", FindScope::AllPages, &FindOptions::default())
        .pop()
        .unwrap();
    let cmd = replace_command(&ed.doc, &m, "new").expect("command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 9).unwrap();
    assert_eq!(sh.sheet.text.as_deref(), Some("keep new tail"));
    // The master is unchanged; undo restores inheritance.
    let m_sh = ed.doc.master(5).unwrap().shapes[0].sheet.text.clone();
    assert_eq!(m_sh.as_deref(), Some("keep hit tail"));
    ed.history.undo(&mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 9).unwrap();
    assert!(sh.sheet.text_raw.is_none() && sh.sheet.text.is_none());
}

/// Round 2 review (F4): an INHERITED match writes the section it
/// resolved in — the master's canonical-first row the user SAW — not
/// the sheet's own legacy section; the materialized row keeps the
/// displayed row's metadata (Type/Format), and the cross-spelling
/// merge keeps the instance's unrelated legacy row effective.
#[test]
fn inherited_replacement_materializes_in_the_displayed_row_s_section() {
    let owner_row = |canonical: bool| Row {
        n: Some("Owner".into()),
        cells: vec![
            (
                "Value".into(),
                Cell::value(if canonical { "hit alpha" } else { "hit beta" }),
            ),
            (
                "Type".into(),
                Cell::value(if canonical { "4" } else { "1" }),
            ),
        ],
        ..Row::default()
    };
    let mut inst = rich_shape(9, None, None, vec![value_row("Other", "unrelated")], vec![]);
    inst.master = Some(5);
    let mut msheet = Sheet::default();
    msheet.children.push(SheetChild::Section(Section {
        name: "Property".into(),
        rows: vec![owner_row(true)],
        ..Section::default()
    }));
    msheet.children.push(SheetChild::Section(Section {
        name: "Prop".into(),
        rows: vec![owner_row(false)],
        ..Section::default()
    }));
    let d = Document {
        pages: vec![page(0, vec![inst])],
        masters: vec![Master {
            id: 5,
            name_u: Some("M".into()),
            shapes: vec![Shape {
                id: 1,
                sheet: msheet,
                ..Shape::default()
            }],
            ..Master::default()
        }],
        ..Document::default()
    };
    let mut ed = Editor::new(d);
    let opts = FindOptions {
        targets: FindTargets::all(),
        ..FindOptions::default()
    };
    let matches = find_matches(&ed.doc, "hit", FindScope::AllPages, &opts);
    assert_eq!(
        matches.len(),
        1,
        "the canonical row displays once — the legacy twin is shadowed"
    );
    let cmd = replace_command(&ed.doc, &matches[0], "new").expect("command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let sh = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 9).unwrap();
    let sec = sh
        .sheet
        .section("Property", 0)
        .expect("the row materialized in the DISPLAYED (canonical) section");
    let row = sec.named_row("Owner").unwrap();
    assert_eq!(row.cell("Value").unwrap().v.as_deref(), Some("new alpha"));
    assert_eq!(
        row.cell("Type").unwrap().v.as_deref(),
        Some("4"),
        "the displayed row's metadata seeds the materialization"
    );
    // The instance's unrelated legacy row stays where it lived.
    assert_eq!(
        sh.sheet
            .section("Prop", 0)
            .and_then(|s| s.named_row("Other"))
            .and_then(|r| r.cell("Value"))
            .and_then(|c| c.v.clone()),
        Some("unrelated".into())
    );
}

/// CodeRabbit round 4: a match whose row resolves in the master's
/// LEGACY section materializes that section — and used to surface the
/// legacy twins the canonical spelling had shadowed. The master carries
/// `Property@0: Y=42` beside `Prop@0: X="hit", Y=7`, so the effective Y
/// is 42 (canonical first). Replacing X writes `Prop` (the section the
/// row resolved in); a blank instance has no local row for the merge to
/// keep, so the materialized section must carry the INHERITED row that
/// was effective for Y — the canonical one, metadata included — not the
/// legacy twin the edit never touched. Both the single replace and
/// Replace All.
#[test]
fn inherited_replacement_keeps_the_effective_inherited_siblings() {
    let canonical_y = Row {
        n: Some("Y".into()),
        cells: vec![
            ("Value".into(), Cell::value("42")),
            ("Type".into(), Cell::value("4")),
        ],
        ..Row::default()
    };
    let mut msheet = Sheet::default();
    msheet.children.push(section("Property", vec![canonical_y]));
    msheet.children.push(section(
        "Prop",
        vec![value_row("X", "hit"), value_row("Y", "7")],
    ));
    let mut ed = Editor::new(Document {
        // Two blank instances: the single replace edits the first,
        // Replace All the second.
        pages: vec![page(0, vec![instance(9, 5), instance(10, 5)])],
        masters: vec![Master {
            id: 5,
            name_u: Some("M".into()),
            shapes: vec![Shape {
                id: 1,
                sheet: msheet,
                ..Shape::default()
            }],
            ..Master::default()
        }],
        ..Document::default()
    });
    let opts = FindOptions {
        targets: FindTargets {
            shape_data: true,
            ..FindTargets::default()
        },
        ..FindOptions::default()
    };
    // The effective view: the shapes a value shows on.
    let showing = |ed: &Editor, needle: &str| -> Vec<i64> {
        find_matches(&ed.doc, needle, FindScope::AllPages, &opts)
            .iter()
            .map(|m| m.shape)
            .collect()
    };
    // What one edited instance carries after its X was replaced.
    let assert_kept = |ed: &Editor, id: i64| {
        let sec = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, id)
            .unwrap()
            .sheet
            .section("Prop", 0)
            .expect("the row materialized in the section it resolved in");
        assert_eq!(
            sec.named_row("X")
                .unwrap()
                .cell("Value")
                .unwrap()
                .v
                .as_deref(),
            Some("new"),
            "the edit itself wrote"
        );
        let y = sec.named_row("Y").expect("Y materialized with the section");
        assert_eq!(
            y.cell("Value").unwrap().v.as_deref(),
            Some("42"),
            "the EFFECTIVE inherited row seeds the sibling — the shadowed legacy twin stays shadowed"
        );
        assert_eq!(
            y.cell("Type").unwrap().v.as_deref(),
            Some("4"),
            "the sibling is the whole effective row, metadata included"
        );
    };
    assert_eq!(
        showing(&ed, "42"),
        vec![9, 10],
        "the canonical Y is effective on both instances"
    );
    assert_eq!(
        showing(&ed, "7"),
        Vec::<i64>::new(),
        "the legacy twin is shadowed"
    );
    assert_eq!(showing(&ed, "hit"), vec![9, 10]);

    // The single replace: X resolves in the master's legacy section.
    let hits = find_matches(&ed.doc, "hit", FindScope::AllPages, &opts);
    let cmd = replace_command(&ed.doc, &hits[0], "new").expect("command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    assert_kept(&ed, 9);
    assert_eq!(showing(&ed, "42"), vec![9, 10], "Y still reads 42 on both");
    assert_eq!(
        showing(&ed, "7"),
        Vec::<i64>::new(),
        "the legacy twin stays shadowed"
    );
    assert_eq!(
        showing(&ed, "hit"),
        vec![10],
        "only the second instance still carries the needle"
    );

    // Replace All: the same selection rule on the second instance.
    let hits = find_matches(&ed.doc, "hit", FindScope::AllPages, &opts);
    let (mac, count) = replace_all_command(&ed.doc, &hits, "new");
    assert_eq!(count, 1);
    ed.history
        .apply(Box::new(mac.unwrap()), &mut ed.doc)
        .unwrap();
    assert_kept(&ed, 10);
    assert_eq!(showing(&ed, "42"), vec![9, 10]);
    assert_eq!(showing(&ed, "7"), Vec::<i64>::new());
    assert!(showing(&ed, "hit").is_empty());
}

/// CodeRabbit round 5: the materialization merge copies the row every
/// reader DISPLAYS — and a reader claims a name with a tombstone or an
/// effective value, never with a placeholder. A canonical `F='Inh'`
/// `Property.X` (no effective value) beside a live legacy `Prop.X`
/// with Type and Format: Find matches the LEGACY row, and its Replace
/// materializes `Prop` — the merge used to copy the canonical
/// placeholder over X, so the write of `Value` alone left the matched
/// row's Type and Format behind.
#[test]
fn a_placeholder_sibling_never_seeds_the_materialized_row() {
    let placeholder = Row {
        n: Some("X".into()),
        cells: vec![(
            "Value".into(),
            Cell {
                v: Some("old".into()),
                f: Some("Inh".into()),
                ..Cell::default()
            },
        )],
        ..Row::default()
    };
    let legacy = Row {
        n: Some("X".into()),
        cells: vec![
            ("Value".into(), Cell::value("hit")),
            ("Type".into(), Cell::value("4")),
            ("Format".into(), Cell::value("A;B")),
        ],
        ..Row::default()
    };
    let mut msheet = Sheet::default();
    msheet.children.push(SheetChild::Section(Section {
        name: "Property".into(),
        rows: vec![placeholder],
        ..Section::default()
    }));
    msheet.children.push(SheetChild::Section(Section {
        name: "Prop".into(),
        rows: vec![legacy],
        ..Section::default()
    }));
    let mut ed = Editor::new(Document {
        pages: vec![page(0, vec![instance(9, 6)])],
        masters: vec![Master {
            id: 6,
            name_u: Some("M".into()),
            shapes: vec![Shape {
                id: 1,
                sheet: msheet,
                ..Shape::default()
            }],
            ..Master::default()
        }],
        ..Document::default()
    });
    let opts = FindOptions {
        targets: FindTargets {
            shape_data: true,
            ..FindTargets::default()
        },
        ..FindOptions::default()
    };
    // The effective view: the legacy row claims X; the placeholder's
    // stale cache never matches.
    assert_eq!(
        find_matches(&ed.doc, "hit", FindScope::AllPages, &opts).len(),
        1
    );
    assert!(
        find_matches(&ed.doc, "old", FindScope::AllPages, &opts).is_empty(),
        "the placeholder's stale cache never matches"
    );
    let m = find_matches(&ed.doc, "hit", FindScope::AllPages, &opts)[0].clone();
    let cmd = replace_command(&ed.doc, &m, "new").expect("command");
    ed.history.apply(cmd, &mut ed.doc).unwrap();
    let row = vsdx::model::find_shape_by_id(&ed.doc.pages[0].shapes, 9)
        .unwrap()
        .sheet
        .section("Prop", 0)
        .and_then(|s| s.named_row("X"))
        .expect("the row materialized where it resolved");
    assert_eq!(row.cell("Value").unwrap().v.as_deref(), Some("new"));
    assert_eq!(
        row.cell("Type").and_then(|c| c.v.clone()).as_deref(),
        Some("4"),
        "the MATCHED row's metadata survives the replace"
    );
    assert_eq!(
        row.cell("Format").and_then(|c| c.v.clone()).as_deref(),
        Some("A;B"),
        "the matched row's Format survives too"
    );
}

/// #416's Tell Me document rows: `match_snippet` windows the matched
/// span with flanking context — ellipses at truncated edges, runs of
/// whitespace collapsed — over every target class, including a
/// sub-shape of a group.
#[test]
fn match_snippet_windows_every_target_class() {
    let d = doc(vec![page(
        1,
        vec![
            text_shape(1, None, "the quick brown fox jumps over the lazy dog"),
            rich_shape(
                2,
                Some("Widget"),
                None,
                vec![value_row("Cost", "paid in full")],
                vec![],
            ),
            group(3, None, vec![text_shape(4, None, "deep roun hit")]),
            text_shape(5, None, "one  two   three lazy four"),
        ],
    )]);
    let all = FindOptions {
        targets: FindTargets::all(),
        ..FindOptions::default()
    };
    // Text: the span centers the window; both edges truncate.
    let m = find_matches(&d, "fox", FindScope::AllPages, &all)[0].clone();
    assert_eq!(match_snippet(&d, &m, 6), "…brown fox jumps…");
    // Whitespace runs (spaces, newlines) collapse to one space; both
    // edges truncate.
    let m = find_matches(&d, "three", FindScope::AllPages, &all)[0].clone();
    assert_eq!(match_snippet(&d, &m, 6), "…two three lazy…");
    // Shape name: the NameU is the haystack.
    let m = find_matches(&d, "idge", FindScope::AllPages, &all)[0].clone();
    assert_eq!(match_snippet(&d, &m, 3), "Widget");
    // Shape data: the row's effective Value; a wide-enough radius
    // carries the whole string with no ellipses.
    let m = find_matches(&d, "full", FindScope::AllPages, &all)[0].clone();
    assert_eq!(match_snippet(&d, &m, 8), "paid in full");
    // A sub-shape's text resolves through the group walk.
    let m = find_matches(&d, "roun", FindScope::AllPages, &all)[0].clone();
    assert_eq!(m.shape, 4);
    assert_eq!(match_snippet(&d, &m, 5), "deep roun hit");
}

/// #552 Greptile round: a document that re-uses a shape ID across
/// groups (IDs are sibling-scoped) makes `match_snippet` resolve a
/// hit against the FIRST same-ID shape's shorter string — the span
/// sits past its end, which must yield the empty string, never a
/// `lo > hi` slice panic.
#[test]
fn match_snippet_survives_sibling_id_collision() {
    let long = format!("{}roun tail", "x".repeat(30)); // "roun" at offset 30
    let d = doc(vec![page(
        1,
        vec![
            group(3, None, vec![text_shape(5, None, "ab")]),
            group(4, None, vec![text_shape(5, None, &long)]),
        ],
    )]);
    let all = FindOptions {
        targets: FindTargets::all(),
        ..FindOptions::default()
    };
    // Both id-5 shapes match; every hit resolves against the first
    // one's two-character text — no panic, empty snippets past it.
    let hits = find_matches(&d, "roun", FindScope::AllPages, &all);
    assert_eq!(hits.len(), 1, "only the long-text shape matches");
    assert_eq!(match_snippet(&d, &hits[0], 24), "");
    // A span INSIDE the resolved string still windows fine.
    let hits = find_matches(&d, "ab", FindScope::AllPages, &all);
    assert_eq!(match_snippet(&d, &hits[0], 4), "ab");
}

/// #552 Greptile round: `find_first_object_hits` is the exact
/// first-per-shape prefix of `find_matches`, stops after its shape
/// budget, and its rows are one-per-shape in Find-Next order.
#[test]
fn find_first_object_hits_prefix_and_budget() {
    let d = doc(vec![page(
        1,
        vec![
            text_shape(1, None, "roun one roun"), // two occurrences, one object
            text_shape(2, Some("roun name"), "no"),
            group(3, None, vec![text_shape(4, None, "deep roun")]),
            text_shape(5, None, "tail roun"),
            text_shape(6, None, "miss"),
        ],
    )]);
    let opts = FindOptions {
        targets: FindTargets::all(),
        ..FindOptions::default()
    };
    // The full sweep's first hit per shape, for reference.
    let full = find_matches(&d, "roun", FindScope::AllPages, &opts);
    let mut firsts: Vec<(i64, i64)> = Vec::new();
    for m in &full {
        if !firsts.contains(&(m.page, m.shape)) {
            firsts.push((m.page, m.shape));
        }
    }
    // Budget covers every object: identical prefix, first hit per
    // shape (shape 1's second occurrence is not re-listed).
    let all_hits = find_first_object_hits(&d, "roun", FindScope::AllPages, &opts, 9);
    assert_eq!(
        all_hits
            .iter()
            .map(|m| (m.page, m.shape))
            .collect::<Vec<_>>(),
        firsts
    );
    assert_eq!(
        all_hits.iter().map(|m| m.shape).collect::<Vec<_>>(),
        [1, 2, 4, 5]
    );
    // A smaller budget stops mid-tree: the first two objects only.
    let capped = find_first_object_hits(&d, "roun", FindScope::AllPages, &opts, 2);
    assert_eq!(capped.iter().map(|m| m.shape).collect::<Vec<_>>(), [1, 2]);
    // Zero budget and empty needle match nothing.
    assert!(find_first_object_hits(&d, "roun", FindScope::AllPages, &opts, 0).is_empty());
    assert!(find_first_object_hits(&d, "", FindScope::AllPages, &opts, 3).is_empty());
}
