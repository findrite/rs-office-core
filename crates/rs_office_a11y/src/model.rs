// SPDX-License-Identifier: MIT OR Apache-2.0
//! The versioned JSON contracts of the accessibility workflow.
//!
//! Five things are kept apart on purpose:
//!
//! * [`DocumentSnapshot`] — what the package natively says, read from its XML.
//! * [`Proposal`] — what an analysis suggests; a suggestion is never a fact
//!   about the file.
//! * [`ChangeSet`] — typed operations a person or tool asks to be written.
//! * [`PatchResult`] — what was written, what was refused and why, and what a
//!   fresh read of the result shows.
//! * [`Finding`] — the outcome of one rule on one target, tied to a revision.
//!
//! Field names are camelCase on the wire. Every top-level document carries
//! `schemaVersion`.
#![allow(missing_docs)]

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Version of every contract in this module.
pub const SCHEMA_VERSION: u32 = 1;

/// Version string of the extraction, checking and patching code. Part of
/// every report so a result can be traced to the code that produced it.
pub const ENGINE_VERSION: &str = "office-a11y/1.0";

fn is_false(b: &bool) -> bool {
    !*b
}

/// The three supported package formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Docx,
    Pptx,
    Xlsx,
}

impl Format {
    /// File extension without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Format::Docx => "docx",
            Format::Pptx => "pptx",
            Format::Xlsx => "xlsx",
        }
    }

    /// Media type of a file in this format.
    pub fn media_type(self) -> &'static str {
        match self {
            Format::Docx => {
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
            },
            Format::Pptx => {
                "application/vnd.openxmlformats-officedocument.presentationml.presentation"
            },
            Format::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        }
    }
}

/// Where a node lives in the package, for one revision.
///
/// `nativeId` is an identifier the file itself carries, scoped to `part`.
/// `locator` is a structural path that holds only for the revision it was
/// read from. `fingerprint` hashes the element's name, identifying
/// attributes and text, and is how a locator is checked before use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRef {
    pub part: String,
    pub locator: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_id_kind: Option<String>,
    /// False when the file uses the same native id for several objects of
    /// the part, which makes the id useless as an identity.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub native_id_unique: bool,
    pub fingerprint: String,
}

fn yes() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

/// What a node is in its format's own terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NodeKind {
    Document,
    Story,
    Paragraph,
    Table,
    TableRow,
    TableCell,
    Image,
    Shape,
    Group,
    Connector,
    GraphicFrame,
    Chart,
    Hyperlink,
    Slide,
    Notes,
    Sheet,
    Cell,
    SheetTable,
    MergedRange,
    DefinedName,
}

/// Where a node sits for navigation: which story, slide or sheet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Context {
    /// DOCX story: `body`, `header`, `footer`, `footnotes`, `endnotes`, `comments`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub story: Option<String>,
    /// Zero-based position of a paragraph among all paragraphs of its part,
    /// in document order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paragraph_ordinal: Option<u32>,
    /// Zero-based position of a drawing among the drawings of its paragraph.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index_in_paragraph: Option<u32>,
    /// Zero-based slide index in presentation order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide: Option<u32>,
    /// Dotted child indices from the slide's shape tree to the shape.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape_path: Option<String>,
    /// Zero-based sheet index in workbook order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet_name: Option<String>,
    /// A1 reference of a cell, or the range of a table or merge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<String>,
    /// Zero-based position of a drawing anchor in its drawing part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_index: Option<u32>,
    /// Anchor of a sheet drawing: `[fromCol, fromRow, toCol, toRow]`, zero-based.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_cells: Option<[u32; 4]>,
    /// Position and size in EMU within the slide or group: `[x, y, cx, cy]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_emu: Option<[i64; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_deg: Option<f64>,
}

/// The accessibility semantics the package natively holds for a node. Every
/// field is read from the file; none is inferred.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Semantics {
    /// `heading`, `title`, `listItem`, `tableHeaderRow`, `slideTitle` and so
    /// on, when the file states it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Heading or outline level, 1 to 9.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    /// How the level is stated: `style`, `styleOutlineLevel` or `outlineLevel`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decorative: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style_name: Option<String>,
    /// Numbering of a list paragraph: `[numId, level]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<[u32; 2]>,
    /// Whether a table row repeats as a header, or a table marks its first
    /// row as a header.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header_row: Option<bool>,
    /// Placeholder type of a slide shape: `title`, `ctrTitle`, `body`, …
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
}

/// One native object of the document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub source: SourceRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<String>,
    #[serde(default)]
    pub context: Context,
    /// Text of the node. Long text is cut; `textLength` is the full length
    /// in UTF-16 code units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_length: Option<u32>,
    #[serde(default)]
    pub semantics: Semantics,
    /// Resolved properties used as evidence: font size, weight, colours,
    /// formula, cell type and the like.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub props: Map<String, Value>,
    /// Edits the engine can write for this node, and for each one that it
    /// cannot, why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<Capability>,
}

/// Whether one operation kind can be written for a node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capability {
    pub kind: String,
    pub supported: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Package-level metadata from `docProps/core.xml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Metadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Default language of the text, from the format's own defaults.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_text_language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// One part of the package and whether this engine reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartInfo {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    pub bytes: u64,
    pub sha256: String,
    /// True when nodes were read from the part. A part that is not
    /// interpreted is still preserved on save.
    pub interpreted: bool,
}

/// Something the extraction did not read, said out loud.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageGap {
    pub area: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
}

/// The working accessibility model of one revision of a document. It is a
/// view for inspection and checking, not a complete interpretation: whatever
/// it leaves out stays in the package untouched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentSnapshot {
    pub schema_version: u32,
    pub engine_version: String,
    pub document_id: String,
    pub format: Format,
    pub package_hash: String,
    pub revision: u64,
    /// Set by the host that lays the revision out; the engine leaves it null.
    pub layout_revision: Option<u64>,
    pub metadata: Metadata,
    pub parts: Vec<PartInfo>,
    pub roots: Vec<String>,
    pub nodes: Vec<Node>,
    pub coverage: Vec<CoverageGap>,
}

impl DocumentSnapshot {
    /// Find a node by id.
    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
}

/// One piece of evidence behind a finding or proposal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub rule: String,
    pub value: String,
    pub weight: f32,
}

impl Evidence {
    pub fn new(rule: &str, value: impl Into<String>, weight: f32) -> Self {
        Evidence {
            rule: rule.to_string(),
            value: value.into(),
            weight,
        }
    }
}

/// How bad a failure is for a reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Advisory,
    Warning,
    Error,
    Critical,
}

/// What a rule concluded about a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    Fail,
    /// A person has to decide; the rule can only point.
    NeedsReview,
    /// The rule has no way to judge this representation.
    Unsupported,
    /// The rule did not run on this target, with the reason in the finding.
    NotEvaluated,
}

/// A clause of a published standard a rule relates to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StandardRef {
    pub standard: String,
    pub clause: String,
    /// `requirement` when the rule tests the clause, `impact` when it only
    /// bears on it, `export` when the clause is one of a standard for
    /// exported PDF files (PDF/UA) and the property the rule tests is what
    /// an export builds the required structure from.
    pub relation: String,
}

/// How a failure can be put right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fixability {
    /// The operations in the finding can be applied as they are.
    Automatic,
    /// A native writer exists but needs a value from a person.
    NeedsInput,
    /// No native writer; a person fixes it in the authoring application.
    Manual,
    /// A writer exists but applying it here would be unsafe.
    Blocked,
    NotApplicable,
}

/// A value a person must supply before an operation can be applied.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixInput {
    /// Path of the value inside the operation, for example `value.description`.
    pub path: String,
    pub label: String,
    /// `text`, `multiline`, `boolean`, `language`, `level`.
    pub input: String,
}

/// The fix a finding offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FixInfo {
    pub fixability: Fixability,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<Operation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<FixInput>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Whether applying the fix changes how the document looks.
    #[serde(default, skip_serializing_if = "is_false")]
    pub changes_rendering: bool,
}

impl FixInfo {
    pub fn manual(note: &str) -> Self {
        FixInfo {
            fixability: Fixability::Manual,
            operations: Vec::new(),
            inputs: Vec::new(),
            note: Some(note.to_string()),
            changes_rendering: false,
        }
    }

    pub fn none() -> Self {
        FixInfo {
            fixability: Fixability::NotApplicable,
            operations: Vec::new(),
            inputs: Vec::new(),
            note: None,
            changes_rendering: false,
        }
    }
}

/// Whether a finding has been checked against a later revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationStatus {
    /// The finding is from the first check of this revision.
    Unverified,
    /// A fix was committed, the package was read again and the rule no
    /// longer fails on the target.
    VerifiedFixed,
    /// A fix was committed and the rule still fails.
    StillFailing,
}

/// Where a person would look for the target.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub story: Option<String>,
}

/// The outcome of one rule on one target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    /// Stable for a rule and target, so a finding can be followed across
    /// revisions.
    pub id: String,
    pub rule_id: String,
    pub rule_version: u32,
    pub format: Format,
    pub severity: Severity,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
    pub location: Location,
    pub title: String,
    pub explanation: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<Evidence>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub standards: Vec<StandardRef>,
    pub fix: FixInfo,
    pub requires_review: bool,
    pub verification: VerificationStatus,
}

/// Whether and how one rule ran.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCoverage {
    pub rule_id: String,
    pub rule_version: u32,
    pub title: String,
    pub description: String,
    pub standards: Vec<StandardRef>,
    /// `evaluated`, `partially_evaluated` or `not_evaluated`.
    pub status: String,
    /// What the rule could not judge, when it could not judge everything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limitation: Option<String>,
    pub targets: u32,
    pub pass: u32,
    pub fail: u32,
    pub needs_review: u32,
    pub unsupported: u32,
    /// Operation kinds a fix for this rule uses; empty when there is no
    /// native writer.
    pub fix_operations: Vec<String>,
}

/// The report of one checker run on one revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckReport {
    pub schema_version: u32,
    pub engine_version: String,
    pub profile: String,
    pub document_id: String,
    pub format: Format,
    pub revision: u64,
    pub package_hash: String,
    pub rules: Vec<RuleCoverage>,
    pub findings: Vec<Finding>,
    /// What the report does not establish.
    pub conformance: String,
}

/// Where a proposal's evidence comes from, strongest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    /// The file already states it; the proposal only restates it.
    Native,
    /// Resolved from styles and inherited properties.
    Style,
    /// Derived from where things sit on the page, slide or sheet.
    Layout,
    /// A rule of thumb over text and formatting.
    Heuristic,
}

/// One region a layout model found in a picture of a page, slide or sheet,
/// with the native nodes that sit inside it. Made by whoever rendered the
/// picture and ran the model; the engine does neither.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutRegion {
    /// The model's class for the region, for example `Title`, `Text`,
    /// `List-item`, `Table`, `Picture`.
    pub label: String,
    /// The model's confidence, 0 to 1.
    pub score: f32,
    /// Native nodes at least half inside the region, in layout order.
    #[serde(default)]
    pub node_ids: Vec<String>,
}

/// Layout regions for one revision of a document, given to auto tag as
/// evidence beside what the file states and how it is formatted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutHints {
    pub schema_version: u32,
    pub document_id: String,
    pub revision: u64,
    /// The model that produced the regions.
    #[serde(default)]
    pub model: String,
    pub regions: Vec<LayoutRegion>,
}

/// Whether a person has looked at a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    Proposed,
    Accepted,
    Rejected,
}

/// Whether the format has a native place to store what is proposed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Persistence {
    pub supported: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A suggested role or property for a target. It says nothing about the file
/// until its operations are applied and read back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub id: String,
    pub target: String,
    /// The proposed role: `heading`, `listItem`, `tableHeaderRow`,
    /// `decorative`, `slideTitle`, `figure`, …
    pub role: String,
    /// The proposed property values, for example `{"level": 2}`.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub properties: Map<String, Value>,
    /// What the file natively says today for the same property.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub current: Map<String, Value>,
    pub evidence: Vec<Evidence>,
    pub provenance: Provenance,
    pub confidence: f32,
    pub review_state: ReviewState,
    pub persistence: Persistence,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<Operation>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub changes_rendering: bool,
}

/// The proposals of one analysis of one revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalSet {
    pub schema_version: u32,
    pub engine_version: String,
    pub document_id: String,
    pub format: Format,
    pub revision: u64,
    pub package_hash: String,
    /// Hash of the revision and the proposals: the id an accept refers to.
    pub analysis_id: String,
    pub proposals: Vec<Proposal>,
    /// What the analysis looked at and what it left alone.
    pub notes: Vec<String>,
}

/// One requested native change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    pub operation_id: String,
    /// Operation kind, for example `set_alt_text`. An unknown kind is
    /// rejected, not ignored.
    pub kind: String,
    /// Node id from a snapshot of the base revision. Absent for
    /// document-level operations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
    /// The state the requester saw. When present, the operation is refused
    /// if the file no longer matches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<Value>,
    /// The fingerprint the requester recorded for the target
    /// (`SourceRef::fingerprint`). When present and different from the
    /// target's fingerprint now, the operation is refused as stale: the id
    /// still resolves, but to content the requester never saw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_fingerprint: Option<String>,
    #[serde(default)]
    pub value: Value,
}

/// Where a source reference recorded earlier, or by another reader of the
/// same document, is in this revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Relocation {
    /// `exact`: same place, same content. `moved`: one object with this
    /// identity or content, at another place. `changed`: the object is
    /// there by its unique native id but its content differs. `ambiguous`:
    /// several objects answer and nothing tells them apart. `missing`: none.
    pub status: String,
    /// The node, for `exact`, `moved` and `changed` only. A write may be
    /// aimed at it for `exact` and `moved`; never for the other three.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    /// Every node that answered, for `ambiguous`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
    /// What decided it: `nativeId`, `locator+fingerprint` or `fingerprint`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched_by: Option<String>,
}

impl Operation {
    pub fn new(kind: &str, target: Option<&str>, expected: Option<Value>, value: Value) -> Self {
        let id = format!("{kind}:{}", target.unwrap_or("document"));
        Operation {
            operation_id: id,
            kind: kind.to_string(),
            target_id: target.map(str::to_string),
            expected,
            expected_fingerprint: None,
            value,
        }
    }
}

/// What happens to a change set when one of its operations is refused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionPolicy {
    /// Nothing is committed unless every operation applies.
    #[default]
    Atomic,
    /// Operations that apply are committed; the rest are reported.
    Independent,
}

/// A set of operations against one revision of one document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSet {
    pub schema_version: u32,
    pub document_id: String,
    pub base_revision: u64,
    pub base_package_hash: String,
    #[serde(default)]
    pub transaction: TransactionPolicy,
    pub operations: Vec<Operation>,
    /// A label for the undo history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// What became of one operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationResult {
    pub operation_id: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
    /// `applied`, `rejected`, or `not_committed` for an operation that would
    /// have applied in a transaction another operation aborted.
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<super::error::Code>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub changes_rendering: bool,
    /// The value before the change, in the shape of the operation's `value`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    /// What a fresh read of the committed package shows for the property.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub observed: Option<Value>,
    /// True when `observed` matches what was requested.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verified: Option<bool>,
}

/// What a consumer must throw away after a commit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invalidation {
    /// True when the change can move or repaint content.
    pub layout: bool,
    pub snapshot: bool,
    pub findings: bool,
    pub proposals: bool,
    pub parts: Vec<String>,
    pub nodes: Vec<String>,
}

/// The result of applying a change set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchResult {
    pub schema_version: u32,
    pub engine_version: String,
    pub document_id: String,
    pub committed: bool,
    pub base_revision: u64,
    pub revision: u64,
    pub base_package_hash: String,
    pub package_hash: String,
    pub operations: Vec<OperationResult>,
    pub invalidation: Invalidation,
    /// Parts whose bytes differ from the base revision.
    pub changed_parts: Vec<String>,
    /// Number of parts whose uncompressed bytes are identical to the base
    /// revision.
    pub unchanged_parts: u32,
}

/// One entry of the revision history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerEntry {
    pub seq: u64,
    pub revision: u64,
    pub label: String,
    /// `applied` or `undone`.
    pub state: String,
    pub operations: Vec<String>,
    pub targets: Vec<String>,
    pub parts: Vec<String>,
    pub changes_rendering: bool,
}

/// The state of a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    pub schema_version: u32,
    pub document_id: String,
    pub format: Format,
    pub revision: u64,
    pub package_hash: String,
    pub original_package_hash: String,
    pub can_undo: bool,
    pub can_redo: bool,
    pub ledger: Vec<LedgerEntry>,
}

/// What the renderer drew for one native object or text range, as supplied
/// by the layout adapter. Coordinates are CSS pixels at zoom 1, origin at the
/// top-left of the page, slide or sheet viewport named by `context`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutFragment {
    /// The renderer's own identity for what it drew: for example
    /// `{"type":"paragraph","part":"word/document.xml","ordinal":12}`,
    /// `{"type":"shape","slide":0,"path":"2.0","objectId":7}` or
    /// `{"type":"cell","sheet":0,"row":3,"col":1}`.
    pub key: Value,
    /// One rectangle per line or piece: `[x, y, width, height]`.
    pub rects: Vec<[f64; 4]>,
    /// Zero-based page of each rectangle, for a paginated document.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_deg: Option<f64>,
    /// Text range in UTF-16 code units within the target's own text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_range: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Renderer output for one page, slide or sheet viewport of one revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutEvidence {
    pub schema_version: u32,
    /// Renderer name and version.
    pub renderer: String,
    pub document_id: String,
    pub revision: u64,
    pub package_hash: String,
    pub layout_revision: u64,
    /// `{"kind":"page"|"slide"|"sheet","index":n}`.
    pub context: Value,
    /// Always `css-px`.
    pub units: String,
    /// Always `top-left`.
    pub origin: String,
    /// Always `utf16`.
    pub text_offset_encoding: String,
    /// False when the renderer could not give geometry for some content.
    pub geometry_complete: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_fonts: Vec<String>,
    pub fragments: Vec<LayoutFragment>,
}

/// Whether a drawn fragment was tied to a native node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MappingStatus {
    Mapped,
    /// Several nodes fit; none is chosen and none may be written to.
    Ambiguous,
    Unmapped,
    /// The evidence is for another revision.
    Stale,
}

/// A fragment with the node it maps to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MappedFragment {
    pub index: u32,
    pub status: MappingStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
    /// How the match was made: `nativeId`, `ordinal`, `shapePath`, `cell`,
    /// `anchor`, and whether the text agreed.
    pub evidence: Vec<Evidence>,
}

/// The source map of one layout: every fragment and its node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceMap {
    pub schema_version: u32,
    pub document_id: String,
    pub revision: u64,
    pub layout_revision: u64,
    pub fragments: Vec<MappedFragment>,
    pub mapped: u32,
    pub ambiguous: u32,
    pub unmapped: u32,
}
