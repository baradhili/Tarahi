//! canonical_form (#522): the equality behind `dc roundtrip --verify`,
//! the vsdx round-trip suites and the `canondiff` helper. A
//! whitespace-only text node is dropped ONLY when it is adjacent to
//! element markup (indentation); between two character-data events —
//! text, a general reference, CDATA — it is character data itself and
//! must survive. Dropping it unconditionally made different character
//! data compare EQUAL (the false pass: `a&amp; &amp;b` vs
//! `a&amp;&amp;b`) and the same character data compare UNEQUAL when
//! its spelling moved the space out of a whitespace-only node (the
//! false fail: the CDATA/escaped pair).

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
fn markup_flanked_whitespace_still_drops() {
    // Indentation keeps dropping: a whitespace-ONLY node at an element
    // edge — either edge — is not character data, while a MIXED node
    // keeps its own spaces (the predicate is blank-only, never a trim
    // of kept text). A pretty-printed part still canonicalizes to its
    // tight form.
    assert_eq!(canonical_form(b"<T> &amp;</T>"), "<T>&amp;</T>");
    assert_eq!(canonical_form(b"<T> a&amp;</T>"), "<T> a&amp;</T>");
    assert_eq!(canonical_form(b"<T>a&amp; </T>"), "<T>a&amp;</T>");
    assert_eq!(canonical_form(b"<T><![CDATA[ ]]></T>"), "<T></T>");
    assert_eq!(
        canonical_form(b"<R>\n  <T>a</T>\n  <U>b</U>\n</R>"),
        canonical_form(b"<R><T>a</T><U>b</U></R>"),
        "indentation between elements is still ignored"
    );
}
