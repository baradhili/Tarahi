//! canonical_form (#522): the equality behind `dc roundtrip --verify`,
//! the vsdx round-trip suites and the `canondiff` helper. Character
//! data is classified by the WHOLE RUN between markup boundaries:
//! text, decoded references and CDATA sections accumulate into one
//! run — comments and PIs are transparent and split nothing — and the
//! run drops only when it is XML-whitespace-only, the indentation
//! the writer never reproduces. Any run with non-whitespace content
//! is character data and keeps every space, edge spaces included.
//! Both earlier cuts collided with the writer, which merges an
//! element's text into ONE node: dropping every blank node made
//! `a&amp; &amp;b` canonically EQUAL to `a&amp;&amp;b` (a false
//! PASS), and dropping only markup-adjacent blanks made the same
//! character data compare UNEQUAL across spellings (a false FAIL:
//! `<Text>a&#32;</Text>` lost its trailing space while the
//! re-serialized `<Text>a </Text>` kept it) — no rule with
//! node-boundary sensitivity can be invariant to the
//! re-serialization it judges.
//!
//! #649 pins the xml:space stance: the mode is DELIBERATELY never
//! consulted. The stamp rides the ROOT of every shipped part, so
//! honoring it would keep the original's pretty-printed blanks while
//! the tight re-serialization carries none — content equality would
//! become formatting equality against Visio's own pretty-printing,
//! and the corpus fails wholesale. Preserved formatting is the
//! byte-equality leg's job (untouched parts compare byte-for-byte),
//! and the run rule already keeps a blank wherever it is
//! content-anchored, mode or no mode.

use vsdx::canonical_form;

#[test]
fn a_reference_flanked_space_is_character_data() {
    // The false-pass pair: the space between the two references is a
    // whole text node, and dropping it erased a real difference.
    let spaced = canonical_form(b"<T>a&amp; &amp;b</T>");
    let tight = canonical_form(b"<T>a&amp;&amp;b</T>");
    assert_eq!(spaced, "<T>a&amp; &amp;b</T>");
    assert_eq!(tight, "<T>a&amp;&amp;b</T>");
    assert_ne!(
        spaced, tight,
        "the space is character data, not indentation"
    );

    // A character reference spelling the space is the same keep: the
    // decoded run is character data flanked by character data.
    assert_eq!(canonical_form(b"<T>a&#32;b</T>"), "<T>a b</T>");
}

#[test]
fn cdata_and_escaped_spellings_of_one_text_agree() {
    // The false-fail pair: the same character data, spelled with
    // CDATA sections and with references — canonical equality.
    let cdata = canonical_form(b"<T><![CDATA[Width > 1]]> &amp; Height <![CDATA[< 2]]></T>");
    let escaped = canonical_form(b"<T>Width &gt; 1 &amp; Height &lt; 2</T>");
    assert_eq!(cdata, "<T>Width &gt; 1 &amp; Height &lt; 2</T>");
    assert_eq!(
        escaped, cdata,
        "re-spelling moved the spaces; the character data never changed"
    );
}

#[test]
fn whitespace_only_runs_still_drop() {
    // Genuinely removed spaces: a run with NO non-whitespace content —
    // at an element edge, or between elements — is not character
    // data, and the writer never reproduces it. A MIXED node keeps
    // its own spaces (the predicate is blank-only, never a trim of
    // kept text). A pretty-printed part still canonicalizes to its
    // tight form.
    assert_eq!(canonical_form(b"<T> </T>"), "<T></T>");
    assert_eq!(canonical_form(b"<T><![CDATA[ ]]></T>"), "<T></T>");
    assert_eq!(
        canonical_form(b"<R>\n  <T>a</T>\n  <U>b</U>\n</R>"),
        canonical_form(b"<R><T>a</T><U>b</U></R>"),
        "indentation between elements is still ignored"
    );
}

#[test]
fn spaces_inside_nonblank_runs_keep_across_spellings() {
    // The review-round finding, both directions: the writer merges an
    // element's text into ONE node, so every spelling of the same
    // character data must canonicalize alike — per-node adjudication
    // dropped the trailing space of `<Text>a&#32;</Text>` while the
    // re-serialized `<Text>a </Text>` kept it, rejecting a valid
    // round trip; and it collapsed `<T> &amp;</T>` onto
    // `<T>&amp;</T>`, passing different character data as equal.
    // Within a run with non-whitespace content, spaces are character
    // data — leading, internal and trailing alike, whatever event
    // kind spells them.
    let trailing = canonical_form(b"<T>a&#32;</T>");
    assert_eq!(trailing, "<T>a </T>");
    assert_eq!(canonical_form(b"<T>a </T>"), trailing);
    assert_eq!(canonical_form(b"<T>a<![CDATA[ ]]></T>"), trailing);
    assert_eq!(canonical_form(b"<T>a&amp; </T>"), "<T>a&amp; </T>");
    // Leading, the same story.
    assert_eq!(canonical_form(b"<T>&#32;a</T>"), "<T> a</T>");
    assert_eq!(canonical_form(b"<T> a</T>"), "<T> a</T>");
    assert_eq!(canonical_form(b"<T> &amp;</T>"), "<T> &amp;</T>");
    // A kept space is data: these pairs stay different.
    assert_ne!(trailing, canonical_form(b"<T>a</T>"));
    assert_ne!(
        canonical_form(b"<T> &amp;</T>"),
        canonical_form(b"<T>&amp;</T>")
    );
}

#[test]
fn comments_and_pis_are_transparent_to_the_run() {
    // The canonical form drops comments and PIs, so a document that
    // differs only in them must canonicalize IDENTICALLY — they are
    // not run boundaries; the character data they sit inside is one
    // run, mid-content or at either edge.
    let plain = canonical_form(b"<T>a &amp; b</T>");
    assert_eq!(canonical_form(b"<T>a &amp;<!--c--> b</T>"), plain);
    assert_eq!(canonical_form(b"<T>a &amp;<?p x?> b</T>"), plain);
    assert_eq!(
        canonical_form(b"<T>a&amp; <!--c-->&amp;b</T>"),
        canonical_form(b"<T>a&amp; &amp;b</T>")
    );
    // Trailing, either splitter (the PR review's false-fail case):
    // the comment is not in the canonical stream, so it splits
    // nothing — one space on each side of it is ONE two-space run,
    // kept exactly like the comment-free spelling `read_raw_inner`
    // produces when it strips the comment, and like the
    // re-serialization of either.
    assert_eq!(
        canonical_form(b"<T>a&amp; <!--c--> </T>"),
        "<T>a&amp;  </T>"
    );
    assert_eq!(canonical_form(b"<T>a&amp; <?p x?> </T>"), "<T>a&amp;  </T>");
    assert_eq!(canonical_form(b"<T>a&amp;  </T>"), "<T>a&amp;  </T>");
    assert_eq!(canonical_form(b"<T>a&amp; </T>"), "<T>a&amp; </T>");
    // A space before a closing comment is still in the run — the
    // comment is not a boundary, so the pair matches the
    // comment-free spelling of the same data.
    assert_eq!(canonical_form(b"<T>a&amp; <!--c--></T>"), "<T>a&amp; </T>");
    // A blank run split by a comment is still ONE blank run: the
    // comment splits nothing here either — both drop as indentation.
    assert_eq!(
        canonical_form(b"<T> <!--c--> </T>"),
        canonical_form(b"<T> </T>")
    );
}

#[test]
fn nbsp_is_character_data_not_xml_whitespace() {
    // #522 review round: the blank-only predicate is XML 1.0
    // whitespace (space, tab, CR, LF), never Rust's Unicode trim —
    // U+00A0 is character data to XML and survives anywhere,
    // including alone at an element edge.
    let nbsp = "\u{a0}";
    assert_eq!(
        canonical_form(format!("<T><![CDATA[{nbsp}]]></T>").as_bytes()),
        format!("<T>{nbsp}</T>")
    );
    assert_eq!(
        canonical_form(format!("<T>{nbsp}</T>").as_bytes()),
        format!("<T>{nbsp}</T>")
    );
    assert_ne!(
        canonical_form(format!("<T><![CDATA[{nbsp}]]></T>").as_bytes()),
        canonical_form(b"<T></T>"),
        "a non-breaking space never drops as indentation"
    );
}

#[test]
fn xml_space_preserve_does_not_rescue_a_blank_run() {
    // #649, the stance pinned as deliberate: the canonical walk
    // never consults xml:space. The stamp rides the ROOT of every
    // shipped part, so honoring it would keep the original's
    // pretty-printed blanks while the tight re-serialization carries
    // none — content equality would become formatting equality
    // against Visio's own pretty-printing, and the corpus fails
    // wholesale. Preserved formatting is the byte-equality leg's
    // job (untouched parts compare byte-for-byte).
    //
    // The issue's symptom pair, pinned as the DECISION: a preserve
    // scope does not rescue a whitespace-only run at markup edges.
    assert_eq!(
        canonical_form(b"<T xml:space=\"preserve\"><![CDATA[ ]]></T>"),
        "<T xml:space=\"preserve\"></T>"
    );
    assert_eq!(
        canonical_form(b"<T xml:space=\"preserve\"> </T>"),
        "<T xml:space=\"preserve\"></T>"
    );
    // The corpus reality: preserve on the ROOT, pretty-printed
    // children — the whole part is nominally one preserve scope,
    // and its indentation still drops (the tight form is what the
    // writer re-serializes).
    assert_eq!(
        canonical_form(
            b"<VisioDocument xml:space=\"preserve\">\n  <T>a</T>\n  <U>b</U>\n</VisioDocument>"
        ),
        canonical_form(b"<VisioDocument xml:space=\"preserve\"><T>a</T><U>b</U></VisioDocument>"),
        "root-stamped preserve keeps the comparison content-only"
    );
    // An inner override is equally out of scope — no mode tracking
    // exists, on either value.
    assert_eq!(
        canonical_form(b"<R xml:space=\"preserve\"><T xml:space=\"default\"> </T></R>"),
        "<R xml:space=\"preserve\"><T xml:space=\"default\"></T></R>"
    );
    // The contrast: the #522 content anchor operates mode or no
    // mode — a blank flanked by character data is real data inside
    // a preserve scope too.
    assert_ne!(
        canonical_form(b"<T xml:space=\"preserve\">a&amp; &amp;b</T>"),
        canonical_form(b"<T xml:space=\"preserve\">a&amp;&amp;b</T>"),
        "the run rule, not the mode, keeps content-anchored blanks"
    );
    assert_eq!(
        canonical_form(b"<T xml:space=\"preserve\">a&amp; &amp;b</T>"),
        "<T xml:space=\"preserve\">a&amp; &amp;b</T>"
    );
}
