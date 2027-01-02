// SPDX-License-Identifier: MIT OR Apache-2.0
//! Checks on the structure a live editor reports about its open document.
//!
//! ```text
//! Word / PowerPoint / Excel (Office.js)  ─┐
//! Docs / Slides / Sheets (Apps Script)   ─┼─► StructureDoc (JSON) ─► check ─► CheckResult (JSON)
//! a package read by `extract`            ─┘
//! ```
//!
//! The editor's adapter, not this crate, reads the document and performs any
//! write; credentials and host objects never reach Rust. A `StructureDoc`
//! says what the host could tell and, property by property, what it could
//! not: a value the host could not read is `unreadable` and leads to a
//! review finding, never to a pass or a fail.
//!
//! The rules of [`rules`] were first written in TypeScript
//! (`prep-accessibility-engine`), which remains the fallback where
//! WebAssembly cannot run. Both engines read the same JSON and must return
//! the same JSON; `tests/host_parity.rs` holds them to it.

pub mod coverage;
pub mod js;
pub mod rules;
pub mod sheets;

use serde::Deserialize;
use serde_json::{Map, Value, json};

/// Version of the `StructureDoc` schema this build reads.
pub const SCHEMA_VERSION: u32 = 1;

/// A property as a host reported it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum State<T> {
    /// The host gave a value.
    Value {
        /// The value.
        value: T,
    },
    /// The host says there is none.
    Missing,
    /// The host could not tell.
    Unreadable,
    /// An image the author marked decorative.
    Decorative,
}

impl<T> State<T> {
    /// The value, when there is one.
    pub fn value(&self) -> Option<&T> {
        match self {
            State::Value { value } => Some(value),
            _ => None,
        }
    }

    /// Whether the host could not tell.
    pub fn unreadable(&self) -> bool {
        matches!(self, State::Unreadable)
    }

    /// Whether the host gave a value.
    pub fn known(&self) -> bool {
        matches!(self, State::Value { .. })
    }
}

/// Points, from the top left of the slide.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct BoxPt {
    /// Left edge.
    pub left: f64,
    /// Top edge.
    pub top: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
}

impl BoxPt {
    /// Whether two boxes share any area.
    pub fn overlaps(&self, other: &BoxPt) -> bool {
        self.left < other.left + other.width
            && other.left < self.left + self.width
            && self.top < other.top + other.height
            && other.top < self.top + self.height
    }
}

/// A run of text with one formatting.
#[derive(Debug, Clone, Deserialize)]
pub struct TextRun {
    /// The text.
    pub text: String,
    /// Text colour, `#rrggbb`.
    pub color: State<String>,
    /// Colour behind the text.
    pub background: State<String>,
    /// Size in points.
    pub size: State<f64>,
    /// Bold.
    pub bold: State<bool>,
    /// Present when the run can be recoloured on its own.
    #[serde(default)]
    pub anchor: Option<Value>,
}

/// What every node carries.
#[derive(Debug, Clone, Deserialize)]
pub struct Base {
    /// Node id.
    pub id: String,
    /// Where the node is, for its adapter. Returned as it came.
    pub anchor: Value,
    /// Slide number, from 1.
    #[serde(default)]
    pub slide: Option<f64>,
    /// Place on the slide.
    #[serde(default, rename = "box")]
    pub bounds: Option<Value>,
    /// Story the node is in when not the main text: `header`, `footer`,
    /// `footnote` or `endnote`. Absent, empty or `body` for the main text.
    #[serde(default)]
    pub story: Option<String>,
    /// Document tab the node is in: the host's tab id.
    #[serde(default)]
    pub tab: Option<String>,
    /// Properties this client cannot write on this node.
    #[serde(default)]
    pub locked: Vec<String>,
}

impl Base {
    /// Whether the node is in the main text, whose paragraphs alone make up
    /// the document's outline.
    pub fn in_main_text(&self) -> bool {
        self.story
            .as_deref()
            .is_none_or(|s| s.is_empty() || s == "body")
    }
}

/// One element of the open document.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Node {
    /// A paragraph of a text document.
    #[serde(rename_all = "camelCase")]
    Paragraph {
        /// Common fields.
        #[serde(flatten)]
        base: Base,
        /// The text.
        text: String,
        /// `body`, `heading`, `title`, `subtitle`, `caption` or `other`.
        role: String,
        /// 1 to 9 for a heading, otherwise 0.
        level: f64,
        /// Style name, the value a heading fix expects to find.
        style: String,
        /// In a native list.
        in_list: bool,
        /// In a table.
        in_table: bool,
        /// Formatting runs.
        runs: Vec<TextRun>,
    },
    /// A text box or placeholder on a slide.
    Shape {
        /// Common fields.
        #[serde(flatten)]
        base: Base,
        /// `title`, `body` or `other`.
        role: String,
        /// The text.
        text: String,
        /// Formatting runs.
        runs: Vec<TextRun>,
    },
    /// A picture.
    Image {
        /// Common fields.
        #[serde(flatten)]
        base: Base,
        /// Alternative text.
        alt: State<String>,
        /// Object name.
        #[serde(default)]
        name: Option<String>,
    },
    /// A table.
    #[serde(rename_all = "camelCase")]
    Table {
        /// Common fields.
        #[serde(flatten)]
        base: Base,
        /// Rows.
        rows: f64,
        /// Columns.
        columns: f64,
        /// Rows marked as header rows.
        header_rows: State<f64>,
        /// Whether any cells are merged.
        merged: State<bool>,
        /// Cell text, by row.
        cells: Vec<Vec<String>>,
    },
    /// A hyperlink.
    Link {
        /// Common fields.
        #[serde(flatten)]
        base: Base,
        /// The words of the link.
        text: String,
        /// Where it leads.
        url: String,
        /// The link's ScreenTip, where the host gives it. Named in the finding; never counts as link text.
        #[serde(default, rename = "screenTip")]
        screen_tip: Option<String>,
    },
    /// A worksheet.
    #[serde(rename_all = "camelCase")]
    Sheet {
        /// Common fields.
        #[serde(flatten)]
        base: Base,
        /// Tab name.
        name: String,
        /// Whether the sheet is hidden.
        #[serde(default)]
        hidden: bool,
        /// Cells with content in the range that was read.
        used_cells: State<f64>,
        /// The range that was read, in A1 notation; absent for a whole sheet.
        #[serde(default)]
        read_range: Option<String>,
        /// Whether the read covered the whole used range.
        #[serde(default = "yes")]
        complete: bool,
        /// Merged areas in the range that was read.
        merged_areas: State<Vec<String>>,
        /// Rows with no content between rows that have some.
        blank_rows: State<f64>,
        /// Columns with no content between columns that have some.
        blank_columns: State<f64>,
        /// Cells with a hyperlink, each a link node; unreadable when the
        /// client could not list them. Absent when the adapter does not look.
        #[serde(default)]
        links: Option<State<f64>>,
        /// The range looked through for hyperlinks, when that is less than
        /// the range that was read.
        #[serde(default)]
        link_range: Option<String>,
        /// Comment threads. Counted; their words are not checked.
        #[serde(default)]
        comments: Option<State<f64>>,
        /// Notes on cells. Counted, not checked.
        #[serde(default)]
        notes: Option<State<f64>>,
        /// Conditional formats. Counted, not evaluated.
        #[serde(default)]
        conditional_formats: Option<State<f64>>,
        /// The adapter's guess that a row holds column headers which nothing
        /// marks as such.
        #[serde(default)]
        header_guess: Option<HeaderGuess>,
    },
    /// A chart.
    Chart {
        /// Common fields.
        #[serde(flatten)]
        base: Base,
        /// Alternative text.
        alt: State<String>,
        /// Chart title.
        #[serde(default)]
        title: Option<String>,
        /// Object name.
        #[serde(default)]
        name: Option<String>,
    },
}

/// A row that looks like column headers, where the host has no table
/// object. A guess from the cell values, for a person to confirm.
#[derive(Debug, Clone, Deserialize)]
pub struct HeaderGuess {
    /// Where the row is, for its adapter. Returned as it came.
    pub anchor: Value,
    /// Whether the row is frozen, which does not make it a header.
    #[serde(default)]
    pub frozen: bool,
}

fn yes() -> bool {
    true
}

impl Node {
    /// The fields every node has.
    pub fn base(&self) -> &Base {
        match self {
            Node::Paragraph { base, .. }
            | Node::Shape { base, .. }
            | Node::Image { base, .. }
            | Node::Table { base, .. }
            | Node::Link { base, .. }
            | Node::Sheet { base, .. }
            | Node::Chart { base, .. } => base,
        }
    }
}

/// One object of a slide's reading order.
#[derive(Debug, Clone, Deserialize)]
pub struct SlideElement {
    /// Host id.
    pub id: String,
    /// Name shown to the author.
    pub label: String,
    /// Place on the slide.
    #[serde(default, rename = "box")]
    pub bounds: Option<BoxPt>,
    /// Nothing for a screen reader to announce.
    #[serde(default)]
    pub silent: bool,
}

/// A slide.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideInfo {
    /// Host id.
    pub id: String,
    /// From 1.
    pub number: f64,
    /// Where the slide is, for its adapter.
    pub anchor: Value,
    /// Node id of the title placeholder, when the layout has one.
    #[serde(default)]
    pub title_node: Option<String>,
    /// Elements in reading order.
    pub order: Vec<SlideElement>,
}

/// File properties.
#[derive(Debug, Clone, Deserialize)]
pub struct Properties {
    /// Title.
    pub title: State<String>,
    /// BCP 47 language tag.
    pub language: State<String>,
}

/// How much of a text document the read reached.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    /// Stories that were read.
    #[serde(default)]
    pub read: Vec<String>,
    /// Stories the client could not read: nothing in them has a result.
    #[serde(default)]
    pub not_read: Vec<String>,
    /// Whether changes are being tracked. Absent where the host has no such
    /// mode.
    #[serde(default)]
    pub tracking: Option<State<bool>>,
    /// Tracked changes that await review.
    #[serde(default)]
    pub pending_changes: Option<State<f64>>,
    /// Comments, whose words are not checked.
    #[serde(default)]
    pub comments: Option<State<f64>>,
    /// Document tabs that were read; unreadable when the host could not list
    /// them.
    #[serde(default)]
    pub tabs: Option<State<f64>>,
    /// What the host gives an add-on no way to see at all: `pageVariants`
    /// for the headers and footers of a first page or of even pages,
    /// `suggestions` for edits that were suggested and not yet accepted.
    #[serde(default)]
    pub unseen: Vec<String>,
}

/// What a live editor reports about its open document.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureDoc {
    /// Schema version.
    pub schema: u32,
    /// `word`, `powerpoint`, `excel`, `google-docs`, `google-slides` or
    /// `google-sheets`.
    pub host: String,
    /// `document`, `presentation` or `spreadsheet`.
    pub kind: String,
    /// File name.
    pub file_name: String,
    /// File properties.
    pub properties: Properties,
    /// Nodes in reading order.
    pub nodes: Vec<Node>,
    /// Slides, for a presentation.
    #[serde(default)]
    pub slides: Vec<SlideInfo>,
    /// How much of the document was read, when the adapter says.
    #[serde(default)]
    pub coverage: Option<Coverage>,
}

/// What this host and client can write.
#[derive(Debug, Clone, Deserialize)]
pub struct Capabilities {
    /// Fix property to whether the client can write it.
    pub write: Map<String, Value>,
}

impl Capabilities {
    /// Whether the client can write a property.
    pub fn can(&self, property: &str) -> bool {
        self.write.get(property).and_then(Value::as_bool) == Some(true)
    }
}

/// A failed request, with a stable code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostError {
    /// `INVALID_ARGUMENT` or `SCHEMA_MISMATCH`.
    pub code: &'static str,
    /// One sentence.
    pub message: String,
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for HostError {}

/// What the rules are run with.
pub struct Ctx<'a> {
    /// The document.
    pub doc: &'a StructureDoc,
    /// What the client can write.
    pub capabilities: &'a Capabilities,
    /// `AA` or `AAA`.
    pub level: &'a str,
}

/// Run every rule. Structure in, findings out; nothing is read or written
/// anywhere else. The result is the TypeScript `CheckResult`.
pub fn check(doc: &StructureDoc, capabilities: &Capabilities, level: &str) -> Value {
    let ctx = Ctx {
        doc,
        capabilities,
        level,
    };
    let mut findings: Vec<Value> = Vec::new();
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut applied = Vec::new();
    for (id, run) in rules::RULES {
        let found = run(&ctx);
        applied.push(json!({"id": id, "applicable": !found.is_empty()}));
        for mut finding in found {
            let key = finding["id"].as_str().unwrap_or_default().to_string();
            let count = seen.entry(key.clone()).or_insert(0);
            if *count > 0 {
                // A second finding on the same place keeps its own id.
                finding["id"] = Value::String(format!("{key}~{count}"));
            }
            *count += 1;
            findings.push(finding);
        }
    }
    json!({"level": level, "findings": findings, "rules": applied})
}

/// [`check`] from JSON text to JSON text, for the bindings.
pub fn check_json(doc: &str, capabilities: &str, level: &str) -> Result<String, HostError> {
    let invalid = |what: &str, e: serde_json::Error| HostError {
        code: "INVALID_ARGUMENT",
        message: format!("{what} is not valid: {e}"),
    };
    if level != "AA" && level != "AAA" {
        return Err(HostError {
            code: "INVALID_ARGUMENT",
            message: format!("the level '{level}' is neither AA nor AAA"),
        });
    }
    let raw: Value = serde_json::from_str(doc).map_err(|e| invalid("the document", e))?;
    match raw.get("schema").and_then(Value::as_u64) {
        Some(v) if v == u64::from(SCHEMA_VERSION) => {},
        other => {
            return Err(HostError {
                code: "SCHEMA_MISMATCH",
                message: format!(
                    "the document is schema {}, and this engine reads schema {SCHEMA_VERSION}",
                    other.map_or("unknown".to_string(), |v| v.to_string())
                ),
            });
        },
    }
    let doc: StructureDoc = serde_json::from_value(raw).map_err(|e| invalid("the document", e))?;
    let capabilities: Capabilities =
        serde_json::from_str(capabilities).map_err(|e| invalid("the capabilities", e))?;
    Ok(check(&doc, &capabilities, level).to_string())
}

/// The rule ids, in the order the panel lists them.
pub fn rule_ids() -> Vec<&'static str> {
    rules::RULES.iter().map(|(id, _)| *id).collect()
}
