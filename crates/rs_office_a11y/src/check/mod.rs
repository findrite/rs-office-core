// SPDX-License-Identifier: MIT OR Apache-2.0
//! Accessibility checks: one rule profile per format, over the native
//! snapshot.
//!
//! A rule reports one finding per target it looked at, passes included, so
//! "the rule ran and found nothing wrong here" can be told apart from "the
//! rule did not look". A rule that cannot judge something says so in its
//! coverage rather than passing it. Questions of meaning — is this
//! description accurate, is this really a heading — are reported as
//! `needs_review`, never as a pass or an automatic fix.

use serde_json::{Value, json};

use super::model::*;

pub mod contrast;
pub(crate) mod docx;
pub use docx::{TypedLabel, typed_list_label};
mod pptx;
mod xlsx;

/// What a passing report does and does not establish.
pub const CONFORMANCE_NOTE: &str = "not assessed: these rules cover part of what makes a document accessible. Passing them is not a claim of conformance to WCAG, PDF/UA, EN 301 549 or any other standard, and nothing here was checked in Microsoft Office or with assistive technology. A PDF/UA reference names the requirement a PDF exported from this file would have to meet and that this property of the file feeds; the exported PDF itself is not checked here.";

/// The name the reports use for ISO 14289-1.
pub const PDFUA: &str = "PDF/UA-1 (ISO 14289-1)";

/// What a rule bears on in PDF/UA-1, by the part of its id after the format:
/// `(clause of ISO 14289-1, Matterhorn Protocol checkpoint, relation)`.
///
/// PDF/UA is a standard for PDF files, so no rule here tests it. An Office
/// file is the source of an exported PDF's tags, and each entry names the
/// requirement that export depends on this property for: `export` when the
/// exported structure comes straight from it (a heading style becomes a
/// heading tag), `impact` when it only bears on the requirement. A rule
/// with no counterpart in PDF/UA has no entry.
const PDFUA_MAP: &[(&str, &str, &str, &str)] = &[
    ("object.alt-text", "7.3 Graphics", "13 Graphics", "export"),
    ("heading.structure", "7.4 Headings", "14 Headings", "export"),
    ("heading.visual-only", "7.4 Headings", "09 Appropriate Tags", "export"),
    ("list.native", "7.6 Lists", "16 Lists", "export"),
    ("table.header-row", "7.5 Tables", "15 Tables", "export"),
    ("table.header-cells", "7.5 Tables", "15 Tables", "export"),
    ("object.floating", "7.1 General", "09 Appropriate Tags", "impact"),
    ("table.complexity", "7.5 Tables", "15 Tables", "impact"),
    ("cells.merged", "7.5 Tables", "15 Tables", "impact"),
    ("link.text", "7.18.5 Links", "28 Annotations", "export"),
    ("metadata.title", "7.1 General", "06 Metadata, 07 Dictionary", "export"),
    ("metadata.language", "7.2 Text", "11 Declared Natural Language", "export"),
    ("text.language", "7.2 Text", "11 Declared Natural Language", "export"),
    ("text.contrast", "7.1 General", "04 Colour and Contrast", "impact"),
    ("cell.contrast", "7.1 General", "04 Colour and Contrast", "impact"),
    ("slide.title", "7.4 Headings", "14 Headings", "export"),
    ("slide.reading-order", "7.1 General", "09 Appropriate Tags", "export"),
];

/// The PDF/UA-1 reference of a rule, if it has one.
pub fn pdfua_ref(rule_id: &str) -> Option<StandardRef> {
    let key = rule_id.split_once('.').map_or(rule_id, |(_, rest)| rest);
    PDFUA_MAP
        .iter()
        .find(|(id, ..)| *id == key)
        .map(|(_, clause, checkpoint, relation)| StandardRef {
            standard: PDFUA.to_string(),
            clause: format!("{clause} · Matterhorn {checkpoint}"),
            relation: (*relation).to_string(),
        })
}

/// The definition of one rule.
#[derive(Debug, Clone, Copy)]
pub struct Rule {
    /// Stable id, prefixed with the format.
    pub id: &'static str,
    /// Bumped when the rule's logic changes.
    pub version: u32,
    /// Short title.
    pub title: &'static str,
    /// What the rule looks for.
    pub description: &'static str,
    /// `(clause, name, relation)` in WCAG 2.2.
    pub wcag: &'static [(&'static str, &'static str, &'static str)],
    /// Operation kinds its fixes use.
    pub fixes: &'static [&'static str],
    /// What the rule cannot judge.
    pub limitation: Option<&'static str>,
}

impl Rule {
    fn standards(&self) -> Vec<StandardRef> {
        self.wcag
            .iter()
            .map(|(clause, name, relation)| StandardRef {
                standard: "WCAG 2.2".to_string(),
                clause: format!("{clause} {name}"),
                relation: (*relation).to_string(),
            })
            .chain(pdfua_ref(self.id))
            .collect()
    }
}

/// Collects findings and per-rule counts while a profile runs.
pub struct Ctx<'a> {
    /// The snapshot under check.
    pub snap: &'a DocumentSnapshot,
    findings: Vec<Finding>,
    rules: Vec<RuleCoverage>,
}

impl<'a> Ctx<'a> {
    fn new(snap: &'a DocumentSnapshot) -> Self {
        Ctx {
            snap,
            findings: Vec::new(),
            rules: Vec::new(),
        }
    }

    /// Declare a rule before reporting against it.
    pub fn rule(&mut self, rule: &Rule) {
        self.rules.push(RuleCoverage {
            rule_id: rule.id.to_string(),
            rule_version: rule.version,
            title: rule.title.to_string(),
            description: rule.description.to_string(),
            standards: rule.standards(),
            status: if rule.limitation.is_some() {
                "partially_evaluated"
            } else {
                "evaluated"
            }
            .to_string(),
            limitation: rule.limitation.map(str::to_string),
            targets: 0,
            pass: 0,
            fail: 0,
            needs_review: 0,
            unsupported: 0,
            fix_operations: rule.fixes.iter().map(|s| (*s).to_string()).collect(),
        });
    }

    /// Mark the rule most recently declared as not having run, and why.
    pub fn not_evaluated(&mut self, why: &str) {
        if let Some(rule) = self.rules.last_mut() {
            rule.status = "not_evaluated".to_string();
            rule.limitation = Some(why.to_string());
        }
    }

    /// Report an outcome for a target.
    #[allow(clippy::too_many_arguments)]
    pub fn report(
        &mut self,
        rule: &Rule,
        node: Option<&Node>,
        outcome: Outcome,
        severity: Severity,
        title: impl Into<String>,
        explanation: impl Into<String>,
        evidence: Vec<Evidence>,
        fix: FixInfo,
    ) {
        if let Some(cov) = self.rules.iter_mut().find(|r| r.rule_id == rule.id) {
            cov.targets += 1;
            match outcome {
                Outcome::Pass => cov.pass += 1,
                Outcome::Fail => cov.fail += 1,
                Outcome::NeedsReview => cov.needs_review += 1,
                Outcome::Unsupported | Outcome::NotEvaluated => cov.unsupported += 1,
            }
        }
        let requires_review = outcome == Outcome::NeedsReview
            || matches!(fix.fixability, Fixability::NeedsInput)
            || fix.note.is_some();
        self.findings.push(Finding {
            id: format!("{}@{}", rule.id, node.map_or("document", |n| n.id.as_str())),
            rule_id: rule.id.to_string(),
            rule_version: rule.version,
            format: self.snap.format,
            severity,
            outcome,
            target: node.map(|n| n.id.clone()),
            source: node.map(|n| n.source.clone()),
            location: node.map(location).unwrap_or_else(|| Location {
                label: "Document".to_string(),
                ..Location::default()
            }),
            title: title.into(),
            explanation: explanation.into(),
            evidence,
            standards: rule.standards(),
            fix,
            requires_review,
            verification: VerificationStatus::Unverified,
        });
    }

    /// Report a pass.
    pub fn pass(&mut self, rule: &Rule, node: Option<&Node>, title: impl Into<String>) {
        self.report(
            rule,
            node,
            Outcome::Pass,
            Severity::Advisory,
            title,
            "",
            Vec::new(),
            FixInfo::none(),
        );
    }
}

/// Where a person would look for a node.
pub fn location(node: &Node) -> Location {
    let c = &node.context;
    let label = if let Some(slide) = c.slide {
        format!("Slide {}", slide + 1)
    } else if let Some(sheet) = &c.sheet_name {
        match &c.range {
            Some(range) if node.kind != NodeKind::Sheet => format!("{sheet}!{range}"),
            _ => format!("Sheet '{sheet}'"),
        }
    } else if let Some(ordinal) = c.paragraph_ordinal {
        format!("{} paragraph {}", c.story.as_deref().unwrap_or("body"), ordinal + 1)
    } else {
        c.story.clone().unwrap_or_else(|| "Document".to_string())
    };
    Location {
        label,
        slide: c.slide,
        sheet: c.sheet,
        range: c.range.clone(),
        story: c.story.clone(),
    }
}

/// A document that was not read is not a document with nothing wrong in it.
/// When the snapshot has no content nodes, or a part could not be read,
/// "nothing found" is an absence of evidence, so no rule may keep a pass it
/// reached by finding nothing.
fn guard_unread(ctx: &mut Ctx) {
    let unread: Vec<&CoverageGap> = ctx
        .snap
        .coverage
        .iter()
        .filter(|g| g.area == "unreadable-part")
        .collect();
    let content = ctx
        .snap
        .nodes
        .iter()
        .filter(|n| !matches!(n.kind, NodeKind::Sheet | NodeKind::Slide))
        .count();
    let parts = |gaps: &[&CoverageGap]| {
        gaps.iter()
            .filter_map(|g| g.part.as_deref())
            .collect::<Vec<_>>()
            .join(", ")
    };
    if content == 0 && (!unread.is_empty() || ctx.snap.nodes.is_empty()) {
        let why = if unread.is_empty() {
            "No content could be read from the document, so nothing was evaluated.".to_string()
        } else {
            format!(
                "The document could not be read ({}), so nothing was evaluated.",
                parts(&unread)
            )
        };
        for rule in &mut ctx.rules {
            rule.status = "not_evaluated".to_string();
            rule.limitation = Some(why.clone());
            rule.targets = 0;
            rule.pass = 0;
            rule.fail = 0;
            rule.needs_review = 0;
            rule.unsupported = 0;
        }
        let format = ctx.snap.format;
        ctx.findings.clear();
        ctx.findings.push(Finding {
            id: "document.not-evaluated@document".to_string(),
            rule_id: "document.not-evaluated".to_string(),
            rule_version: 1,
            format,
            severity: Severity::Error,
            outcome: Outcome::NotEvaluated,
            target: None,
            source: None,
            location: Location {
                label: "Document".to_string(),
                ..Location::default()
            },
            title: "The document was not evaluated".to_string(),
            explanation: why,
            evidence: Vec::new(),
            standards: Vec::new(),
            fix: FixInfo::none(),
            requires_review: true,
            verification: VerificationStatus::Unverified,
        });
    } else if !unread.is_empty() {
        // Some parts were read. What was found stands; a rule that found
        // nothing to object to has only looked at part of the document.
        let why = format!(
            "Not every part could be read ({}); the result covers the rest only.",
            parts(&unread)
        );
        for rule in ctx.rules.iter_mut().filter(|r| r.status == "evaluated") {
            rule.status = "partially_evaluated".to_string();
            rule.limitation = Some(why.clone());
        }
        ctx.findings
            .retain(|f| !(f.outcome == Outcome::Pass && f.target.is_none()));
    }
}

/// Run the profile of the snapshot's format.
pub fn run(snap: &DocumentSnapshot) -> CheckReport {
    let mut ctx = Ctx::new(snap);
    let profile = match snap.format {
        Format::Docx => {
            docx::run(&mut ctx);
            "docx-a11y/1"
        },
        Format::Pptx => {
            pptx::run(&mut ctx);
            "pptx-a11y/1"
        },
        Format::Xlsx => {
            xlsx::run(&mut ctx);
            "xlsx-a11y/1"
        },
    };
    guard_unread(&mut ctx);
    CheckReport {
        schema_version: SCHEMA_VERSION,
        engine_version: ENGINE_VERSION.to_string(),
        profile: profile.to_string(),
        document_id: snap.document_id.clone(),
        format: snap.format,
        revision: snap.revision,
        package_hash: snap.package_hash.clone(),
        rules: ctx.rules,
        findings: ctx.findings,
        conformance: CONFORMANCE_NOTE.to_string(),
    }
}

/// An operation template a fix offers.
pub fn op(kind: &str, node: Option<&Node>, expected: Value, value: Value) -> Operation {
    Operation::new(kind, node.map(|n| n.id.as_str()), Some(expected), value)
}

fn input(path: &str, label: &str, kind: &str) -> FixInput {
    FixInput {
        path: path.to_string(),
        label: label.to_string(),
        input: kind.to_string(),
    }
}

const IMAGE_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".gif", ".bmp", ".tif", ".tiff", ".svg", ".emf", ".wmf", ".webp",
];

/// Why a description looks like a placeholder rather than a description.
pub fn placeholder_alt(alt: &str, name: Option<&str>) -> Option<&'static str> {
    let t = alt.trim();
    let lower = t.to_lowercase();
    if t.chars().count() < 3 {
        Some("it is shorter than three characters")
    } else if IMAGE_EXTENSIONS.iter().any(|e| lower.ends_with(e)) {
        Some("it is a file name")
    } else if name.is_some_and(|n| n.trim().eq_ignore_ascii_case(t)) {
        Some("it repeats the object's name")
    } else if lower.starts_with("description automatically generated")
        || lower.contains("description automatically generated")
    {
        Some("it is an automatically generated description that nobody has confirmed")
    } else if [
        "image", "picture", "graphic", "photo", "img", "chart", "untitled",
    ]
    .contains(&lower.as_str())
    {
        Some("it only names the kind of object")
    } else {
        None
    }
}

/// The alternative-text rule shared by all three formats, on one object.
pub fn check_alt(ctx: &mut Ctx, rule: &Rule, node: &Node, what: &str) {
    let s = &node.semantics;
    if s.hidden == Some(true) {
        return;
    }
    if s.decorative == Some(true) {
        ctx.pass(rule, Some(node), format!("{what} is marked decorative"));
        return;
    }
    let writable = node
        .capabilities
        .iter()
        .any(|c| c.kind == "set_alt_text" && c.supported);
    let expected = json!({"altText": s.alt_text, "decorative": false});
    match s.alt_text.as_deref().filter(|a| !a.trim().is_empty()) {
        Some(alt) => match placeholder_alt(alt, s.name.as_deref()) {
            Some(why) => ctx.report(
                rule,
                Some(node),
                Outcome::NeedsReview,
                Severity::Warning,
                format!("{what} has a description that may be a placeholder"),
                format!("The description is \"{alt}\": {why}. Whether a description conveys what the object shows is for a person to judge."),
                vec![Evidence::new("alt.placeholder", alt, 0.8)],
                FixInfo {
                    fixability: if writable { Fixability::NeedsInput } else { Fixability::Manual },
                    operations: if writable { vec![op("set_alt_text", Some(node), expected, json!({"description": ""}))] } else { Vec::new() },
                    inputs: vec![input("value.description", "Description", "multiline")],
                    note: None,
                    changes_rendering: false,
                },
            ),
            None => ctx.pass(rule, Some(node), format!("{what} has a description")),
        },
        None => {
            let mut operations = Vec::new();
            if writable {
                operations.push(op("set_alt_text", Some(node), expected.clone(), json!({"description": ""})));
                operations.push(op("set_decorative", Some(node), json!({"decorative": false}), json!({"decorative": true})));
            }
            ctx.report(
                rule,
                Some(node),
                Outcome::Fail,
                Severity::Error,
                format!("{what} has no alternative text"),
                "A screen reader announces the object without saying what it shows. Describe it, or mark it decorative if it carries no information.",
                vec![Evidence::new("alt.missing", s.name.clone().unwrap_or_default(), 1.0)],
                FixInfo {
                    fixability: if writable { Fixability::NeedsInput } else { Fixability::Manual },
                    operations,
                    inputs: vec![input("value.description", "Description", "multiline")],
                    note: (!writable).then(|| node.capabilities.iter().find(|c| c.kind == "set_alt_text").and_then(|c| c.reason.clone()).unwrap_or_default()),
                    changes_rendering: false,
                },
            );
        },
    }
}

const GENERIC_LINK_TEXT: &[&str] = &[
    "click here",
    "here",
    "more",
    "read more",
    "learn more",
    "link",
    "this link",
    "this",
    "details",
    "more info",
    "info",
    "go",
    "download",
];

/// A sentence naming a ScreenTip, for a finding on link text; empty when there is none.
/// A ScreenTip shows on hover and is not reliably read out, so it never counts as link text.
pub fn screen_tip_sentence(tip: Option<&str>) -> String {
    match tip.map(str::trim).filter(|t| !t.is_empty()) {
        Some(tip) => format!(" It has the ScreenTip \"{tip}\", which does not count as link text."),
        None => String::new(),
    }
}

/// [`screen_tip_sentence`] for a hyperlink node.
pub fn screen_tip_note(link: &Node) -> String {
    screen_tip_sentence(link.semantics.title.as_deref())
}

/// The evidence of a finding on link text: the text, and the ScreenTip when there is one.
pub fn link_evidence(link: &Node, text: &str) -> Vec<Evidence> {
    let mut out = vec![Evidence::new("link.text", text, 1.0)];
    if let Some(tip) = link.semantics.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        out.push(Evidence::new("link.screenTip", tip, 1.0));
    }
    out
}

/// Why a link's text does not say where it goes, when it does not.
pub fn weak_link_text(text: &str) -> Option<(&'static str, bool)> {
    let t = text.trim();
    let lower = t.to_lowercase();
    if t.is_empty() {
        Some(("the link has no text", true))
    } else if GENERIC_LINK_TEXT.contains(&lower.trim_end_matches(['.', ':', '!']).trim()) {
        Some(("the text does not say where the link goes", true))
    } else if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("www.")
    {
        Some(("the text is a web address", false))
    } else {
        None
    }
}

/// The document-title rule shared by all three formats.
pub fn check_title(ctx: &mut Ctx, rule: &Rule, suggestion: Option<String>) {
    ctx.rule(rule);
    match ctx
        .snap
        .metadata
        .title
        .as_deref()
        .filter(|t| !t.trim().is_empty())
    {
        Some(title) => ctx.pass(rule, None, format!("The document title is \"{title}\"")),
        None => {
            let suggested = suggestion
                .map(|s| s.trim().chars().take(200).collect::<String>())
                .filter(|s| !s.is_empty());
            ctx.report(
                rule,
                None,
                Outcome::Fail,
                Severity::Error,
                "The document has no title",
                "The title property is what a window, a tab and a screen reader announce for the file. It is separate from any title text on the first page.",
                suggested.iter().map(|s| Evidence::new("title.suggestion", s.clone(), 0.5)).collect(),
                FixInfo {
                    fixability: Fixability::NeedsInput,
                    operations: vec![op("set_title", None, json!({"title": null}), json!({"title": suggested.unwrap_or_default()}))],
                    inputs: vec![input("value.title", "Title", "text")],
                    note: None,
                    changes_rendering: false,
                },
            );
        },
    }
}

/// Judge one colour pair. Returns the ratio and whether it meets the
/// threshold for the text size.
pub fn judge_contrast(
    foreground: &str,
    background: &str,
    size_pt: Option<f64>,
    bold: bool,
) -> Option<(f64, f64, bool)> {
    let fg = contrast::parse_hex(foreground)?;
    let bg = contrast::parse_hex(background)?;
    let ratio = contrast::ratio(fg, bg);
    let need = if size_pt.is_some_and(|s| contrast::is_large_text(s, bold)) {
        contrast::AA_LARGE
    } else {
        contrast::AA_NORMAL
    };
    Some((ratio, need, ratio + 1e-9 >= need))
}

/// Whether a DOCX paragraph looks like a heading by formatting alone.
pub fn visual_heading_docx(node: &Node) -> Option<(u8, Vec<Evidence>)> {
    docx::visual_heading(node)
}

pub(crate) fn fix_input(path: &str, label: &str, kind: &str) -> FixInput {
    input(path, label, kind)
}
