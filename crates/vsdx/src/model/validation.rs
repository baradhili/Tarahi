//! The diagram-validation part (`visio/validation.xml`, GitHub #470 —
//! Visio's Check Diagram, #33): the document's rule sets with their
//! rules, the issues persisted from the last validation, and the
//! validation properties. Not the package validation of
//! [`crate::validate`] (#361), which is about damaged files.
//!
//! [MS-VSDX] makes every container here a strict sequence — a known
//! child's place among its siblings follows from its type — so each is
//! kept by type. What the schema leaves open is kept too: every element
//! keeps its opening-tag attributes in [`Attrs`], and an element the
//! model does not interpret is kept verbatim ([`RawEl`]) with the count
//! of known children that preceded it in its container, so the writer
//! replays it where it was read.
//!
//! As everywhere in this crate, an element parsed from a package is
//! written back from that stored attribute list — the typed fields are
//! what the reader made of it. The typed fields drive a save only for an
//! element built in code, whose list is empty.
//!
//! `RuleFilter` and `RuleTest` stay raw formula strings. Evaluating them
//! is the validation engine's job, not the model's.

use super::raw::{Attrs, RawEl};

/// The `visio/validation.xml` part.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Validation {
    /// Part name the validation was parsed from (usually
    /// `visio/validation.xml`); "" for one built in code.
    pub part: String,
    /// Opening-tag attributes of `<Validation>` (namespaces,
    /// `xml:space`), in order.
    pub attrs: Attrs,
    /// `<ValidationProperties>`, when present.
    pub properties: Option<ValidationProperties>,
    /// The `<RuleSets>` element and its rule sets in document order:
    /// `None` when the element is absent, `Some` with an empty list for
    /// an empty `<RuleSets/>`.
    pub rule_sets: Option<RuleSets>,
    /// The `<Issues>` element and the issues persisted from the last
    /// validation, in document order: `None` when the element is absent,
    /// `Some` with an empty list for an `<Issues/>` — which is how every
    /// shipped ruleset template carries it.
    pub issues: Option<Issues>,
    /// Unknown children of `<Validation>`, verbatim, each with the
    /// number of known children that preceded it.
    pub raw: Vec<(usize, RawEl)>,
}

impl Validation {
    /// The rule set with this `ID`.
    pub fn rule_set(&self, id: i64) -> Option<&RuleSet> {
        self.rule_sets
            .iter()
            .flat_map(|sets| &sets.rule_sets)
            .find(|set| set.id == id)
    }

    /// The rule `rule_id` of rule set `rule_set_id` — what an issue's
    /// `RuleInfo` names.
    pub fn rule(&self, rule_set_id: i64, rule_id: i64) -> Option<&Rule> {
        self.rule_set(rule_set_id)?.rule(rule_id)
    }
}

/// `<ValidationProperties>` ([MS-Learn]): when the document was last
/// validated, and whether ignored issues are listed. The schema marks
/// both attributes required, but the shipped parts write `ShowIgnored`
/// alone, so each reads optional.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ValidationProperties {
    /// `ShowIgnored` (`xsd:boolean`): whether to show ignored validation
    /// issues in the Issues window.
    pub show_ignored: Option<bool>,
    /// `LastValidated` (`xsd:dateTime`): the date and time the document
    /// was last validated, exactly as stored.
    pub last_validated: Option<String>,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
}

/// `<RuleSets>`: the document's rule sets.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RuleSets {
    /// Full original attribute list, in order.
    pub attrs: Attrs,
    /// The rule sets, in document order.
    pub rule_sets: Vec<RuleSet>,
    /// Unknown children, verbatim, each with the number of known
    /// children (the rule sets) that preceded it.
    pub raw: Vec<(usize, RawEl)>,
}

/// `<RuleSet>`: one named set of validation rules.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RuleSet {
    /// `ID`.
    pub id: i64,
    /// `NameU` — the universal (unlocalized) name.
    pub name_u: Option<String>,
    /// `Name` — the localized name.
    pub name: Option<String>,
    /// `Description`.
    pub description: Option<String>,
    /// `Enabled` (`xsd:boolean`).
    pub enabled: Option<bool>,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
    /// `<RuleSetFlags>` — a child element of `<RuleSet>`, not an
    /// attribute — when present.
    pub flags: Option<RuleSetFlags>,
    /// The rules, in document order.
    pub rules: Vec<Rule>,
    /// Unknown children, verbatim, each with the number of known
    /// children (the flags, then the rules) that preceded it.
    pub raw: Vec<(usize, RawEl)>,
}

impl RuleSet {
    /// The rule with this `ID`.
    pub fn rule(&self, id: i64) -> Option<&Rule> {
        self.rules.iter().find(|rule| rule.id == id)
    }
}

/// `<RuleSetFlags>` ([MS-Learn]): the properties of a rule set.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RuleSetFlags {
    /// `Hidden` (`xsd:boolean`): whether the rule set appears in the
    /// Rules to Check list.
    pub hidden: Option<bool>,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
}

/// `<Rule>` ([MS-Learn]): one validation rule.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rule {
    /// `ID`.
    pub id: i64,
    /// `NameU` — the universal (unlocalized) name.
    pub name_u: Option<String>,
    /// `Category`: the text shown in the Category column of the Issues
    /// window.
    pub category: Option<String>,
    /// `Description`.
    pub description: Option<String>,
    /// `RuleTarget`: the kind of object the rule applies to — 0 the
    /// shape, 1 the page. The shipped sets write it on page-targeted
    /// rules alone, so absent reads as the shape.
    pub rule_target: Option<i64>,
    /// `Ignored` (`xsd:boolean`): the rule is currently ignored.
    pub ignored: Option<bool>,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
    /// `<RuleFilter>` — the logical expression that decides whether the
    /// rule applies to a target, as the raw formula string exactly as
    /// stored. `None` when the element is absent, `Some("")` for an
    /// empty `<RuleFilter/>`.
    pub rule_filter: Option<String>,
    /// `<RuleTest>` — the logical expression that decides whether a
    /// target satisfies the rule, as the raw formula string exactly as
    /// stored. Same presence contract as [`Rule::rule_filter`].
    pub rule_test: Option<String>,
    /// Unknown children, verbatim, each with the number of known
    /// children (the filter, then the test) that preceded it. A
    /// `RuleFilter`/`RuleTest` that carries attributes or child markup
    /// is kept here rather than typed: the typed form holds its text
    /// and nothing else. ([MS-Learn]'s element pages list an optional
    /// `Formula` attribute on both that the schema's complex types do
    /// not declare; no shipped part carries one.)
    pub raw: Vec<(usize, RawEl)>,
}

/// `<Issues>`: what the last validation persisted.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Issues {
    /// Full original attribute list, in order.
    pub attrs: Attrs,
    /// The issues, in document order.
    pub issues: Vec<Issue>,
    /// Unknown children, verbatim, each with the number of known
    /// children (the issues) that preceded it.
    pub raw: Vec<(usize, RawEl)>,
}

/// `<Issue>` ([MS-Learn]): one validation issue in the document.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Issue {
    /// `ID`.
    pub id: i64,
    /// `Ignored` (`xsd:boolean`): the issue is marked ignored.
    pub ignored: Option<bool>,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
    /// `<IssueTarget>`, when present.
    pub target: Option<IssueTarget>,
    /// `<RuleInfo>`, when present: the rule the issue pertains to.
    pub rule_info: Option<RuleInfo>,
    /// Unknown children, verbatim, each with the number of known
    /// children (the target, then the rule info) that preceded it.
    pub raw: Vec<(usize, RawEl)>,
}

/// `<IssueTarget>` ([MS-Learn]): the page, or the page and the shape,
/// an issue is on. Either ID may be `0xFFFFFFFF` when the issue's
/// target does not reach that far — `PageID` for a document-level
/// issue, `ShapeID` for a document- or page-level one.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct IssueTarget {
    /// `PageID`.
    pub page_id: i64,
    /// `ShapeID`.
    pub shape_id: i64,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
}

/// `<RuleInfo>` ([MS-Learn]): the rule the issue pertains to.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RuleInfo {
    /// `RuleSetID`.
    pub rule_set_id: i64,
    /// `RuleID`.
    pub rule_id: i64,
    /// Full original attribute list, in order.
    pub attrs: Attrs,
}
