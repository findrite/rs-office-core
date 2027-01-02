// SPDX-License-Identifier: MIT OR Apache-2.0
//! What each file rule decides. Every rule here is run on a small synthetic
//! document that has the defect and on the same document with the defect
//! put right, and the outcome it reports for each is asserted by rule id.
//! Where a rule offers a fix, the fix is applied and the rule is run again.

use std::io::{Cursor, Write};

use rs_office_a11y::{CheckReport, Finding, Operation, Outcome, Session};
use serde_json::json;

const CT_HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#;
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const CORE_REL: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 1, 2, 3, 0xff, 0xfe,
];

fn zip(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut w = zip::write::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in parts {
        w.start_file(name.as_str(), options).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// One relationship: `(id, kind, target)`. A target that starts with a
/// scheme is written as external.
type Rel<'a> = (&'a str, &'a str, &'a str);

fn rels(entries: &[Rel]) -> Vec<u8> {
    let body: String = entries
        .iter()
        .map(|(id, kind, target)| {
            let kind = if *kind == "core-properties" {
                CORE_REL.to_string()
            } else {
                format!("{OFFICE_REL}/{kind}")
            };
            let mode = if target.contains("://") {
                r#" TargetMode="External""#
            } else {
                ""
            };
            format!(r#"<Relationship Id="{id}" Type="{kind}" Target="{target}"{mode}/>"#)
        })
        .collect();
    format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}">{body}</Relationships>"#).into_bytes()
}

/// The package relationships and, when a title is given, the core
/// properties part that holds it.
fn root_parts(main: &str, title: Option<&str>) -> Vec<(String, Vec<u8>)> {
    let mut list = vec![("rId1", "officeDocument", main)];
    let mut parts = Vec::new();
    if let Some(title) = title {
        list.push(("rId2", "core-properties", "docProps/core.xml"));
        parts.push((
            "docProps/core.xml".to_string(),
            format!(r#"<?xml version="1.0" encoding="UTF-8"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{title}</dc:title></cp:coreProperties>"#).into_bytes(),
        ));
    }
    parts.insert(0, ("_rels/.rels".to_string(), rels(&list)));
    parts
}

// ---------------------------------------------------------------- Word --

/// What a synthetic Word document is made of.
#[derive(Default)]
struct Docx<'a> {
    body: &'a str,
    /// The core-properties title.
    title: Option<&'a str>,
    /// The language of the document defaults.
    language: Option<&'a str>,
    /// Relationships of the main part beside the styles.
    rels: &'a [Rel<'a>],
}

impl Docx<'_> {
    fn bytes(&self) -> Vec<u8> {
        let lang = self
            .language
            .map(|l| format!(r#"<w:lang w:val="{l}"/>"#))
            .unwrap_or_default();
        let heading = |n: u8| {
            format!(
                r#"<w:style w:type="paragraph" w:styleId="Heading{n}"><w:name w:val="heading {n}"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="{}"/></w:pPr></w:style>"#,
                n - 1
            )
        };
        let styles = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/>{lang}</w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>{}{}{}</w:styles>"#,
            heading(1),
            heading(2),
            heading(3),
        );
        let document = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{W}" xmlns:r="{OFFICE_REL}"><w:body>{}<w:sectPr/></w:body></w:document>"#,
            self.body
        );
        let mut doc_rels = vec![("rIdStyles", "styles", "styles.xml")];
        doc_rels.extend_from_slice(self.rels);
        let mut parts = vec![(
            "[Content_Types].xml".to_string(),
            format!(r#"{CT_HEAD}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#).into_bytes(),
        )];
        parts.extend(root_parts("word/document.xml", self.title));
        parts.push(("word/document.xml".to_string(), document.into_bytes()));
        parts.push(("word/_rels/document.xml.rels".to_string(), rels(&doc_rels)));
        parts.push(("word/styles.xml".to_string(), styles.into_bytes()));
        zip(&parts)
    }

    fn check(&self) -> CheckReport {
        Session::open(&self.bytes(), None).unwrap().check()
    }
}

fn para(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

fn heading(level: u8, text: &str) -> String {
    format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading{level}"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
    )
}

fn body_text(count: usize) -> String {
    (0..count)
        .map(|i| para(&format!("Sentence number {i} of the body, which ends in a full stop.")))
        .collect()
}

fn cell(props: &str, content: &str) -> String {
    format!("<w:tc><w:tcPr>{props}</w:tcPr>{content}</w:tc>")
}

fn row(props: &str, cells: &[String]) -> String {
    format!("<w:tr>{props}{}</w:tr>", cells.concat())
}

fn table(rows: &[String]) -> String {
    format!(
        r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr>{}</w:tbl>"#,
        rows.concat()
    )
}

const HEADER: &str = "<w:trPr><w:tblHeader/></w:trPr>";

// ------------------------------------------------------- the assertions --

fn of<'a>(report: &'a CheckReport, rule: &str) -> Vec<&'a Finding> {
    assert!(
        report.rules.iter().any(|r| r.rule_id == rule),
        "{rule} is not a rule of the {} profile",
        report.profile
    );
    report
        .findings
        .iter()
        .filter(|f| f.rule_id == rule)
        .collect()
}

/// The findings of a rule that are not passes.
fn raised<'a>(report: &'a CheckReport, rule: &str) -> Vec<&'a Finding> {
    of(report, rule)
        .into_iter()
        .filter(|f| f.outcome != Outcome::Pass)
        .collect()
}

/// The rule raised exactly one finding, with this outcome.
#[track_caller]
fn one<'a>(report: &'a CheckReport, rule: &str, outcome: Outcome) -> &'a Finding {
    let found = raised(report, rule);
    assert_eq!(
        found.iter().map(|f| f.outcome).collect::<Vec<_>>(),
        vec![outcome],
        "{rule}: {:?}",
        found.iter().map(|f| &f.title).collect::<Vec<_>>()
    );
    let coverage = report.rules.iter().find(|r| r.rule_id == rule).unwrap();
    match outcome {
        Outcome::Fail => assert_eq!(coverage.fail, 1, "{rule} counts its failure"),
        Outcome::NeedsReview => assert_eq!(coverage.needs_review, 1, "{rule} counts its review"),
        _ => assert_eq!(coverage.unsupported, 1, "{rule} counts what it did not evaluate"),
    }
    found[0]
}

/// The rule looked at something and objected to nothing.
#[track_caller]
fn passes(report: &CheckReport, rule: &str) {
    let found = of(report, rule);
    assert!(!found.is_empty(), "{rule} had nothing to look at");
    assert!(
        found.iter().all(|f| f.outcome == Outcome::Pass),
        "{rule}: {:?}",
        raised(report, rule)
            .iter()
            .map(|f| &f.title)
            .collect::<Vec<_>>()
    );
    let coverage = report.rules.iter().find(|r| r.rule_id == rule).unwrap();
    assert_eq!(coverage.pass as usize, found.len());
    assert_eq!(coverage.fail + coverage.needs_review + coverage.unsupported, 0);
}

/// The rule had nothing to look at, which is neither a pass nor a failure.
#[track_caller]
fn silent(report: &CheckReport, rule: &str) {
    let found = of(report, rule);
    assert!(
        found.is_empty(),
        "{rule}: {:?}",
        found.iter().map(|f| &f.title).collect::<Vec<_>>()
    );
}

/// Apply the first operation a finding offers, with `value` merged into it,
/// and return the report of the document as it then is.
#[track_caller]
fn fixed(bytes: &[u8], finding: &Finding, value: serde_json::Value) -> CheckReport {
    let mut session = Session::open(bytes, None).unwrap();
    let mut operation: Operation = finding
        .fix
        .operations
        .first()
        .unwrap_or_else(|| panic!("{} offers no operation", finding.rule_id))
        .clone();
    if let (Some(into), Some(from)) = (operation.value.as_object_mut(), value.as_object()) {
        for (k, v) in from {
            into.insert(k.clone(), v.clone());
        }
    }
    let set = session.change_set(vec![operation]);
    let result = session.apply(&set).unwrap();
    assert!(result.committed, "{:?}", result.operations);
    // The saved bytes, opened afresh, are what is judged.
    Session::open(&session.bytes().unwrap(), None)
        .unwrap()
        .check()
}

// ------------------------------------------------------- Word: headings --

#[test]
fn docx_heading_structure_fails_a_long_document_with_no_headings() {
    let rule = "docx.heading.structure";
    let long = body_text(12);
    let report = Docx {
        body: &long,
        ..Docx::default()
    }
    .check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "The document has no headings");
    assert!(finding.target.is_none(), "it is a finding about the document");

    // One paragraph fewer is short enough to need none.
    let short = body_text(11);
    passes(
        &Docx {
            body: &short,
            ..Docx::default()
        }
        .check(),
        rule,
    );

    // The long document with a heading over it.
    let headed = format!("{}{long}", heading(1, "Annual report"));
    passes(
        &Docx {
            body: &headed,
            ..Docx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn docx_heading_structure_fails_a_skipped_level_and_passes_once_it_is_put_right() {
    let rule = "docx.heading.structure";
    let body = format!(
        "{}{}{}{}",
        heading(1, "Annual report"),
        para("Opening words."),
        heading(3, "Revenue"),
        para("Closing words.")
    );
    let doc = Docx {
        body: &body,
        ..Docx::default()
    };
    let report = doc.check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "Heading level jumps from 1 to 3");
    assert_eq!(finding.fix.operations[0].kind, "set_heading_level");
    assert_eq!(finding.fix.operations[0].value["level"], 2, "the next level down is proposed");

    passes(&fixed(&doc.bytes(), finding, json!({})), rule);

    // Going back up any number of levels is not a skip.
    let up = format!(
        "{}{}{}{}",
        heading(1, "One"),
        heading(2, "Two"),
        heading(3, "Three"),
        heading(1, "Four")
    );
    passes(
        &Docx {
            body: &up,
            ..Docx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn docx_heading_structure_fails_an_empty_heading_and_asks_about_a_first_heading_below_level_one() {
    let rule = "docx.heading.structure";
    let empty = format!(
        r#"{}<w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr></w:p>{}"#,
        heading(1, "Annual report"),
        para("Text.")
    );
    let doc = Docx {
        body: &empty,
        ..Docx::default()
    };
    let report = doc.check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "A heading is empty");
    // The fix takes the heading level off the empty paragraph.
    passes(&fixed(&doc.bytes(), finding, json!({})), rule);

    let late = format!("{}{}", heading(2, "Revenue"), para("Text."));
    let report = Docx {
        body: &late,
        ..Docx::default()
    }
    .check();
    let finding = one(&report, rule, Outcome::NeedsReview);
    assert_eq!(finding.title, "The first heading is level 2");
}

#[test]
fn docx_heading_visual_only_lists_text_that_only_looks_like_a_heading() {
    let rule = "docx.heading.visual-only";
    let looks = r#"<w:p><w:r><w:rPr><w:b/><w:sz w:val="36"/></w:rPr><w:t>Budget overview</w:t></w:r></w:p>"#;
    let body = format!("{looks}{}", para("The budget rose by four per cent this year."));
    let doc = Docx {
        body: &body,
        ..Docx::default()
    };
    let report = doc.check();
    // The rule never fails outright: formatting is a hint, so it asks.
    let finding = one(&report, rule, Outcome::NeedsReview);
    assert_eq!(finding.target.as_deref(), Some("word/document.xml#p0"));
    assert!(finding.explanation.contains("Budget overview"));
    assert_eq!(finding.fix.operations[0].kind, "set_heading_level");
    assert_eq!(finding.fix.operations[0].value["level"], 2, "18 pt over 11 pt body text");

    // Made a real heading, it is no longer listed.
    let after = fixed(&doc.bytes(), finding, json!({}));
    silent(&after, rule);
    assert_eq!(
        one(&after, "docx.heading.structure", Outcome::NeedsReview).title,
        "The first heading is level 2",
        "the heading rule now sees it"
    );

    // The same words in body formatting, or as a sentence, are not listed.
    for plain in [
        para("Budget overview"),
        r#"<w:p><w:r><w:rPr><w:b/><w:sz w:val="36"/></w:rPr><w:t>The budget rose by four per cent.</w:t></w:r></w:p>"#.to_string(),
    ] {
        silent(
            &Docx {
                body: &plain,
                ..Docx::default()
            }
            .check(),
            rule,
        );
    }
}

// --------------------------------------------------------- Word: tables --

fn grid(header: bool) -> String {
    let text = |t: &str| cell("", &para(t));
    table(&[
        row(if header { HEADER } else { "" }, &[text("Name"), text("Total")]),
        row("", &[text("North"), text("12")]),
    ])
}

#[test]
fn docx_table_header_row_fails_a_table_with_no_header_row() {
    let rule = "docx.table.header-row";
    let body = grid(false);
    let doc = Docx {
        body: &body,
        ..Docx::default()
    };
    let report = doc.check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "The table has no header row");
    assert_eq!(finding.fix.operations[0].kind, "set_table_header_row");
    passes(&fixed(&doc.bytes(), finding, json!({})), rule);

    let marked = grid(true);
    passes(
        &Docx {
            body: &marked,
            ..Docx::default()
        }
        .check(),
        rule,
    );

    // A header mark switched off is no header.
    let off = grid(true).replace("<w:tblHeader/>", r#"<w:tblHeader w:val="0"/>"#);
    one(
        &Docx {
            body: &off,
            ..Docx::default()
        }
        .check(),
        rule,
        Outcome::Fail,
    );

    // One row or one column is more likely layout: a question, not a failure.
    let strip = table(&[row(
        "",
        &[cell("", &para("Left")), cell("", &para("Right"))],
    )]);
    let finding_report = Docx {
        body: &strip,
        ..Docx::default()
    }
    .check();
    one(&finding_report, rule, Outcome::NeedsReview);

    // No table, nothing to say.
    let none = para("No table here.");
    silent(
        &Docx {
            body: &none,
            ..Docx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn docx_table_complexity_lists_merged_and_nested_tables() {
    let rule = "docx.table.complexity";
    let text = |t: &str| cell("", &para(t));

    let spanned = table(&[
        row(
            HEADER,
            &[cell(
                r#"<w:gridSpan w:val="2"/>"#,
                &para("Totals by region"),
            )],
        ),
        row("", &[text("North"), text("12")]),
    ]);
    let report = Docx {
        body: &spanned,
        ..Docx::default()
    }
    .check();
    assert_eq!(one(&report, rule, Outcome::NeedsReview).title, "The table has merged cells");

    let vertical = table(&[
        row(HEADER, &[text("Region"), text("Total")]),
        row(
            "",
            &[
                cell(r#"<w:vMerge w:val="restart"/>"#, &para("North")),
                text("12"),
            ],
        ),
        row("", &[cell("<w:vMerge/>", &para("")), text("14")]),
    ]);
    let report = Docx {
        body: &vertical,
        ..Docx::default()
    }
    .check();
    assert_eq!(one(&report, rule, Outcome::NeedsReview).title, "The table has merged cells");

    // A table inside a cell: the outer and the inner table are both listed.
    let inner = grid(true);
    let nested = table(&[
        row(HEADER, &[text("Region"), text("Detail")]),
        row("", &[text("North"), cell("", &format!("{inner}{}", para("")))]),
    ]);
    let report = Docx {
        body: &nested,
        ..Docx::default()
    }
    .check();
    let found = raised(&report, rule);
    assert_eq!(found.len(), 2, "{:?}", found.iter().map(|f| &f.title).collect::<Vec<_>>());
    assert!(
        found
            .iter()
            .all(|f| f.outcome == Outcome::NeedsReview && f.title == "The table is nested")
    );

    let plain = grid(true);
    passes(
        &Docx {
            body: &plain,
            ..Docx::default()
        }
        .check(),
        rule,
    );
}

// ---------------------------------------------------------- Word: links --

fn link(text: &str) -> String {
    format!(
        r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:hyperlink r:id="rId7"><w:r><w:t>{text}</w:t></w:r></w:hyperlink></w:p>"#
    )
}

const LINK_REL: &[Rel] = &[("rId7", "hyperlink", "https://example.org/report-2026")];

#[test]
fn docx_link_text_fails_text_that_does_not_say_where_the_link_goes() {
    let rule = "docx.link.text";
    let check = |body: &str| {
        Docx {
            body,
            rels: LINK_REL,
            ..Docx::default()
        }
        .check()
    };
    for generic in ["click here", "Here", "Read more.", "LINK"] {
        let report = check(&link(generic));
        let finding = one(&report, rule, Outcome::Fail);
        assert!(
            finding
                .explanation
                .contains("https://example.org/report-2026")
        );
        assert_eq!(finding.evidence[0].value, generic);
    }
    // A link with no text at all.
    let bare = r#"<w:p><w:hyperlink r:id="rId7"><w:r><w:t></w:t></w:r></w:hyperlink></w:p>"#;
    one(&check(bare), rule, Outcome::Fail);

    // An address as the text is a question for a person, not a failure.
    for address in ["https://example.org/report-2026", "www.example.org"] {
        one(&check(&link(address)), rule, Outcome::NeedsReview);
    }

    for good in ["the 2026 annual report", "Download the 2026 annual report"] {
        passes(&check(&link(good)), rule);
    }
    silent(&check(&para("No link here.")), rule);
}

// ------------------------------------------------------- Word: metadata --

#[test]
fn docx_metadata_title_fails_without_a_title_property() {
    let rule = "docx.metadata.title";
    let body = format!("{}{}", heading(1, "Annual report"), para("Text."));
    let doc = Docx {
        body: &body,
        ..Docx::default()
    };
    let report = doc.check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "The document has no title");
    assert_eq!(finding.fix.operations[0].kind, "set_title");
    assert_eq!(
        finding.fix.operations[0].value["title"], "Annual report",
        "the first heading is suggested, never written unasked"
    );
    passes(&fixed(&doc.bytes(), finding, json!({})), rule);

    passes(
        &Docx {
            body: &body,
            title: Some("Annual report 2026"),
            ..Docx::default()
        }
        .check(),
        rule,
    );
    // A title of white space is no title.
    one(
        &Docx {
            body: &body,
            title: Some("  "),
            ..Docx::default()
        }
        .check(),
        rule,
        Outcome::Fail,
    );
}

#[test]
fn docx_metadata_language_fails_without_a_default_language() {
    let rule = "docx.metadata.language";
    let body = para("Text.");
    let doc = Docx {
        body: &body,
        ..Docx::default()
    };
    let report = doc.check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "The document states no default language");
    assert_eq!(finding.fix.operations[0].kind, "set_language");
    passes(&fixed(&doc.bytes(), finding, json!({"language": "en-GB"})), rule);

    passes(
        &Docx {
            body: &body,
            language: Some("en-US"),
            ..Docx::default()
        }
        .check(),
        rule,
    );

    // A language on some runs is not a default: it is offered as the guess.
    let french =
        r#"<w:p><w:r><w:rPr><w:lang w:val="fr-FR"/></w:rPr><w:t>Bonjour.</w:t></w:r></w:p>"#;
    let report = Docx {
        body: french,
        ..Docx::default()
    }
    .check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.fix.operations[0].value["language"], "fr-FR");
}

// ------------------------------------------------------------ PowerPoint --

/// What a synthetic one-slide deck is made of.
#[derive(Default)]
struct Pptx<'a> {
    /// The shapes of the slide, after the group properties of the tree.
    shapes: &'a str,
    /// The core-properties title.
    title: Option<&'a str>,
    /// The language of the presentation's default text style.
    language: Option<&'a str>,
    /// The slide background as six hex digits.
    background: Option<&'a str>,
    /// Relationships of the slide.
    rels: &'a [Rel<'a>],
}

impl Pptx<'_> {
    fn bytes(&self) -> Vec<u8> {
        let background = self
            .background
            .map(|hex| format!(r#"<p:bg><p:bgPr><a:solidFill><a:srgbClr val="{hex}"/></a:solidFill></p:bgPr></p:bg>"#))
            .unwrap_or_default();
        let slide = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><p:sld xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{OFFICE_REL}"><p:cSld>{background}<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{}</p:spTree></p:cSld></p:sld>"#,
            self.shapes
        );
        let default_style = self
            .language
            .map(|l| format!(r#"<p:defaultTextStyle><a:lvl1pPr><a:defRPr lang="{l}"/></a:lvl1pPr></p:defaultTextStyle>"#))
            .unwrap_or_default();
        let presentation = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><p:presentation xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{OFFICE_REL}"><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/>{default_style}</p:presentation>"#
        );
        let mut parts = vec![(
            "[Content_Types].xml".to_string(),
            format!(r#"{CT_HEAD}<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/></Types>"#).into_bytes(),
        )];
        parts.extend(root_parts("ppt/presentation.xml", self.title));
        parts.push(("ppt/presentation.xml".to_string(), presentation.into_bytes()));
        parts.push((
            "ppt/_rels/presentation.xml.rels".to_string(),
            rels(&[("rId1", "slide", "slides/slide1.xml")]),
        ));
        parts.push(("ppt/slides/slide1.xml".to_string(), slide.into_bytes()));
        let mut slide_rels = vec![("rIdImage", "image", "../media/image1.png")];
        slide_rels.extend_from_slice(self.rels);
        parts.push(("ppt/slides/_rels/slide1.xml.rels".to_string(), rels(&slide_rels)));
        parts.push(("ppt/media/image1.png".to_string(), PNG.to_vec()));
        zip(&parts)
    }

    fn check(&self) -> CheckReport {
        Session::open(&self.bytes(), None).unwrap().check()
    }
}

fn frame(x: i64, y: i64) -> String {
    format!(r#"<a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="3000000" cy="800000"/></a:xfrm>"#)
}

/// A title placeholder at the top of the slide.
fn title_shape(id: u32, text: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Title {id}"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr>{}</p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="en-US"/><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"#,
        frame(500_000, 300_000)
    )
}

/// A text box: `sp_pr` follows the frame inside `p:spPr`, and `runs` are the
/// `a:r` elements of its one paragraph.
fn text_box(id: u32, x: i64, y: i64, sp_pr: &str, runs: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Box {id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr>{}{sp_pr}</p:spPr><p:txBody><a:bodyPr/><a:p>{runs}</a:p></p:txBody></p:sp>"#,
        frame(x, y)
    )
}

fn run(props: &str, inner: &str, text: &str) -> String {
    format!(r#"<a:r><a:rPr{props}>{inner}</a:rPr><a:t>{text}</a:t></a:r>"#)
}

fn picture(id: u32, attributes: &str, y: i64) -> String {
    format!(
        r#"<p:pic><p:nvPicPr><p:cNvPr id="{id}" name="Picture {id}"{attributes}/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rIdImage"/></p:blipFill><p:spPr>{}</p:spPr></p:pic>"#,
        frame(500_000, y)
    )
}

#[test]
fn pptx_object_alt_text_fails_a_picture_with_no_description() {
    let rule = "pptx.object.alt-text";
    let shapes = format!("{}{}", title_shape(2, "Sales"), picture(3, "", 2_000_000));
    let deck = Pptx {
        shapes: &shapes,
        ..Pptx::default()
    };
    let report = deck.check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "The picture has no alternative text");
    assert_eq!(finding.fix.operations[0].kind, "set_alt_text");
    assert_eq!(finding.fix.operations[1].kind, "set_decorative");
    passes(
        &fixed(&deck.bytes(), finding, json!({"description": "Sales rose each quarter"})),
        rule,
    );
    // Marked decorative, it passes as well.
    let mut session = Session::open(&deck.bytes(), None).unwrap();
    let set = session.change_set(vec![finding.fix.operations[1].clone()]);
    assert!(session.apply(&set).unwrap().committed);
    passes(&session.check(), rule);

    let described = format!(
        "{}{}",
        title_shape(2, "Sales"),
        picture(3, r#" descr="Sales by quarter""#, 2_000_000)
    );
    passes(
        &Pptx {
            shapes: &described,
            ..Pptx::default()
        }
        .check(),
        rule,
    );

    // A file name, or the object's own name, is a placeholder to look at.
    for placeholder in ["image1.png", "Picture 3"] {
        let shapes = format!(
            "{}{}",
            title_shape(2, "Sales"),
            picture(3, &format!(r#" descr="{placeholder}""#), 2_000_000)
        );
        one(
            &Pptx {
                shapes: &shapes,
                ..Pptx::default()
            }
            .check(),
            rule,
            Outcome::NeedsReview,
        );
    }

    // A hidden picture is not announced, and a slide of text has no object.
    for none in [
        format!("{}{}", title_shape(2, "Sales"), picture(3, r#" hidden="1""#, 2_000_000)),
        title_shape(2, "Sales"),
    ] {
        silent(
            &Pptx {
                shapes: &none,
                ..Pptx::default()
            }
            .check(),
            rule,
        );
    }
}

#[test]
fn pptx_object_alt_text_is_asked_of_a_group_and_not_of_what_is_in_it() {
    let rule = "pptx.object.alt-text";
    let group = |attributes: &str| {
        format!(
            r#"{}<p:grpSp><p:nvGrpSpPr><p:cNvPr id="6" name="Group 5"{attributes}/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="1000000" y="3000000"/><a:ext cx="4000000" cy="2000000"/><a:chOff x="0" y="0"/><a:chExt cx="4000000" cy="2000000"/></a:xfrm></p:grpSpPr>{}</p:grpSp>"#,
            title_shape(2, "Sales"),
            picture(7, "", 500_000)
        )
    };
    let bare = group("");
    let report = Pptx {
        shapes: &bare,
        ..Pptx::default()
    }
    .check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "The group has no alternative text");

    let described = group(r#" descr="Sales chart with its legend""#);
    passes(
        &Pptx {
            shapes: &described,
            ..Pptx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn pptx_slide_reading_order_lists_a_slide_read_out_of_order() {
    let rule = "pptx.slide.reading-order";
    let words = run(r#" lang="en-US""#, "", "Words");
    let upper = text_box(3, 500_000, 1_500_000, "", &words);
    let lower = text_box(4, 500_000, 4_000_000, "", &words);

    // The title is listed last, so it is read last.
    let late = format!("{upper}{lower}{}", title_shape(2, "Sales"));
    let deck = Pptx {
        shapes: &late,
        ..Pptx::default()
    };
    let report = deck.check();
    let finding = one(&report, rule, Outcome::NeedsReview);
    assert_eq!(finding.title, "Slide 1: the title is not read first");
    assert_eq!(finding.fix.operations[0].kind, "set_reading_order");
    // Nothing overlaps, so the reorder is offered and puts the rule right.
    passes(&fixed(&deck.bytes(), finding, json!({})), rule);

    // The lower box listed before the upper one.
    let swapped = format!("{}{lower}{upper}", title_shape(2, "Sales"));
    let report = Pptx {
        shapes: &swapped,
        ..Pptx::default()
    }
    .check();
    let finding = one(&report, rule, Outcome::NeedsReview);
    assert_eq!(finding.title, "Slide 1: objects are not read in the order they appear");

    let in_order = format!("{}{upper}{lower}", title_shape(2, "Sales"));
    passes(
        &Pptx {
            shapes: &in_order,
            ..Pptx::default()
        }
        .check(),
        rule,
    );

    // An object whose position is not stated leaves the order undecided.
    let unplaced = format!(
        r#"{}<p:sp><p:nvSpPr><p:cNvPr id="9" name="Box 9"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:p>{words}</a:p></p:txBody></p:sp>"#,
        title_shape(2, "Sales")
    );
    one(
        &Pptx {
            shapes: &unplaced,
            ..Pptx::default()
        }
        .check(),
        rule,
        Outcome::NotEvaluated,
    );
}

fn slide_table(table_props: &str, first_cell: &str) -> String {
    let text = |t: &str| {
        format!(
            r#"<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="en-US"/><a:t>{t}</a:t></a:r></a:p></a:txBody></a:tc>"#
        )
    };
    format!(
        r#"{}<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="7" name="Table 6" descr="Sales by year"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="500000" y="2000000"/><a:ext cx="3000000" cy="800000"/></p:xfrm><a:graphic><a:graphicData uri="{A}/table"><a:tbl><a:tblPr{table_props}/><a:tblGrid><a:gridCol w="1500000"/><a:gridCol w="1500000"/></a:tblGrid><a:tr h="400000">{first_cell}</a:tr><a:tr h="400000">{}{}</a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#,
        title_shape(2, "Sales"),
        text("2026"),
        text("12"),
    )
}

fn header_cells() -> String {
    let text = |t: &str| {
        format!(
            r#"<a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="en-US"/><a:t>{t}</a:t></a:r></a:p></a:txBody></a:tc>"#
        )
    };
    format!("{}{}", text("Year"), text("Total"))
}

#[test]
fn pptx_table_header_row_fails_a_table_with_no_header_row() {
    let rule = "pptx.table.header-row";
    let shapes = slide_table("", &header_cells());
    let deck = Pptx {
        shapes: &shapes,
        ..Pptx::default()
    };
    let report = deck.check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "The table has no header row");
    assert_eq!(finding.fix.operations[0].kind, "set_table_header_row");
    passes(&fixed(&deck.bytes(), finding, json!({})), rule);

    let marked = slide_table(r#" firstRow="1""#, &header_cells());
    passes(
        &Pptx {
            shapes: &marked,
            ..Pptx::default()
        }
        .check(),
        rule,
    );
    let off = slide_table(r#" firstRow="0""#, &header_cells());
    one(
        &Pptx {
            shapes: &off,
            ..Pptx::default()
        }
        .check(),
        rule,
        Outcome::Fail,
    );
    let none = title_shape(2, "Sales");
    silent(
        &Pptx {
            shapes: &none,
            ..Pptx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn pptx_table_complexity_lists_a_table_with_merged_cells() {
    let rule = "pptx.table.complexity";
    let merged = r#"<a:tc gridSpan="2"><a:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="en-US"/><a:t>Sales by year</a:t></a:r></a:p></a:txBody></a:tc><a:tc hMerge="1"><a:txBody><a:bodyPr/><a:p/></a:txBody></a:tc>"#;
    let shapes = slide_table(r#" firstRow="1""#, merged);
    let report = Pptx {
        shapes: &shapes,
        ..Pptx::default()
    }
    .check();
    assert_eq!(one(&report, rule, Outcome::NeedsReview).title, "The table has merged cells");

    let plain = slide_table(r#" firstRow="1""#, &header_cells());
    passes(
        &Pptx {
            shapes: &plain,
            ..Pptx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn pptx_link_text_fails_text_that_does_not_say_where_the_link_goes() {
    let rule = "pptx.link.text";
    const LINK: &[Rel] = &[("rId9", "hyperlink", "https://example.org/report-2026")];
    let check = |text: &str| {
        let shapes = format!(
            "{}{}",
            title_shape(2, "Sales"),
            text_box(
                3,
                500_000,
                2_000_000,
                "",
                &run(r#" lang="en-US""#, r#"<a:hlinkClick r:id="rId9"/>"#, text)
            )
        );
        Pptx {
            shapes: &shapes,
            rels: LINK,
            ..Pptx::default()
        }
        .check()
    };
    let report = check("click here");
    let finding = one(&report, rule, Outcome::Fail);
    assert!(
        finding
            .explanation
            .contains("https://example.org/report-2026")
    );
    one(&check("https://example.org/report-2026"), rule, Outcome::NeedsReview);
    passes(&check("The 2026 annual report"), rule);

    // Text with no link in it is not this rule's business.
    let plain = title_shape(2, "Sales");
    silent(
        &Pptx {
            shapes: &plain,
            ..Pptx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn pptx_metadata_title_fails_without_a_title_property() {
    let rule = "pptx.metadata.title";
    let shapes = title_shape(2, "Sales in 2026");
    let deck = Pptx {
        shapes: &shapes,
        ..Pptx::default()
    };
    let report = deck.check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "The document has no title");
    assert_eq!(
        finding.fix.operations[0].value["title"], "Sales in 2026",
        "the first slide's title is suggested"
    );
    passes(&fixed(&deck.bytes(), finding, json!({})), rule);
    passes(
        &Pptx {
            shapes: &shapes,
            title: Some("Sales review"),
            ..Pptx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn pptx_text_language_fails_text_that_states_no_language() {
    let rule = "pptx.text.language";
    let unmarked = text_box(3, 500_000, 2_000_000, "", &run("", "", "Words"));
    let deck = Pptx {
        shapes: &unmarked,
        ..Pptx::default()
    };
    let report = deck.check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "Text states no language");
    assert_eq!(finding.fix.operations[0].kind, "set_language");
    passes(&fixed(&deck.bytes(), finding, json!({"language": "en-GB"})), rule);

    // A language on the run, or on the presentation's default text style.
    let marked = text_box(3, 500_000, 2_000_000, "", &run(r#" lang="en-US""#, "", "Words"));
    passes(
        &Pptx {
            shapes: &marked,
            ..Pptx::default()
        }
        .check(),
        rule,
    );
    passes(
        &Pptx {
            shapes: &unmarked,
            language: Some("en-US"),
            ..Pptx::default()
        }
        .check(),
        rule,
    );
}

fn solid(hex: &str) -> String {
    format!(r#"<a:solidFill><a:srgbClr val="{hex}"/></a:solidFill>"#)
}

#[test]
fn pptx_text_contrast_fails_pale_text_on_the_fill_behind_it() {
    let rule = "pptx.text.contrast";
    let lang = r#" lang="en-US""#;
    let boxed = |fill: &str, color: &str, props: &str| {
        text_box(
            3,
            500_000,
            2_000_000,
            &solid(fill),
            &run(&format!("{lang}{props}"), &solid(color), "Words"),
        )
    };

    // On the shape's own fill.
    let pale = boxed("FFFFFF", "BBBBBB", "");
    let report = Pptx {
        shapes: &pale,
        ..Pptx::default()
    }
    .check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "Text contrast is 1.92:1, below 4.5:1");
    let evidence = |kind: &str| {
        finding
            .evidence
            .iter()
            .find(|e| e.rule == kind)
            .map(|e| e.value.clone())
    };
    assert_eq!(evidence("contrast.backgroundSource").as_deref(), Some("shapeFill"));
    assert_eq!(evidence("contrast.foreground").as_deref(), Some("BBBBBB"));
    let dark = boxed("FFFFFF", "333333", "");
    passes(
        &Pptx {
            shapes: &dark,
            ..Pptx::default()
        }
        .check(),
        rule,
    );

    // #888888 on white is 3.54:1: short of 4.5 for body text, enough for large.
    let small = boxed("FFFFFF", "888888", r#" sz="1200""#);
    one(
        &Pptx {
            shapes: &small,
            ..Pptx::default()
        }
        .check(),
        rule,
        Outcome::Fail,
    );
    let large = boxed("FFFFFF", "888888", r#" sz="2400""#);
    passes(
        &Pptx {
            shapes: &large,
            ..Pptx::default()
        }
        .check(),
        rule,
    );

    // On the slide background, through a box with no fill.
    let open =
        text_box(3, 500_000, 2_000_000, "<a:noFill/>", &run(lang, &solid("FFFFFF"), "Words"));
    let on = |background: &'static str| {
        Pptx {
            shapes: &open,
            background: Some(background),
            ..Pptx::default()
        }
        .check()
    };
    let report = on("EEEEEE");
    let finding = one(&report, rule, Outcome::Fail);
    assert!(
        finding
            .evidence
            .iter()
            .any(|e| e.rule == "contrast.backgroundSource" && e.value == "slideBackground")
    );
    passes(&on("1F3864"), rule);

    // On a filled rectangle drawn beneath the text.
    let over = |fill: &str| {
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="8" name="Panel 8"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="1500000"/><a:ext cx="9000000" cy="3000000"/></a:xfrm>{}</p:spPr></p:sp>{open}"#,
            solid(fill)
        )
    };
    let light_panel = over("F2F2F2");
    let report = Pptx {
        shapes: &light_panel,
        background: Some("000000"),
        ..Pptx::default()
    }
    .check();
    let finding = one(&report, rule, Outcome::Fail);
    assert!(
        finding
            .evidence
            .iter()
            .any(|e| e.rule == "contrast.backgroundSource" && e.value == "objectBehind"),
        "the panel, not the black slide, is behind the white text"
    );
    let dark_panel = over("1F3864");
    passes(
        &Pptx {
            shapes: &dark_panel,
            background: Some("FFFFFF"),
            ..Pptx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn pptx_text_contrast_does_not_judge_what_it_cannot_resolve() {
    let rule = "pptx.text.contrast";
    let lang = r#" lang="en-US""#;
    let white = run(lang, &solid("FFFFFF"), "Words");
    let check = |shapes: &str| {
        Pptx {
            shapes,
            background: Some("FFFFFF"),
            ..Pptx::default()
        }
        .check()
    };

    // A colour that is inherited.
    let inherited = text_box(3, 500_000, 2_000_000, "<a:noFill/>", &run(lang, "", "Words"));
    one(&check(&inherited), rule, Outcome::NotEvaluated);

    // White text on a shape filled with a gradient, a pattern, a picture, a
    // theme colour or a translucent colour: what is behind the text is the
    // shape's own fill, which is not resolved, and never the white slide.
    for fill in [
        r#"<a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="000000"/></a:gs><a:gs pos="100000"><a:srgbClr val="1F3864"/></a:gs></a:gsLst></a:gradFill>"#,
        r#"<a:pattFill prst="pct50"><a:fgClr><a:srgbClr val="000000"/></a:fgClr><a:bgClr><a:srgbClr val="1F3864"/></a:bgClr></a:pattFill>"#,
        r#"<a:blipFill><a:blip r:embed="rIdImage"/></a:blipFill>"#,
        r#"<a:solidFill><a:schemeClr val="tx1"/></a:solidFill>"#,
        r#"<a:solidFill><a:srgbClr val="000000"><a:alpha val="50000"/></a:srgbClr></a:solidFill>"#,
    ] {
        let shapes = text_box(3, 500_000, 2_000_000, fill, &white);
        let report = check(&shapes);
        let found = raised(&report, rule);
        assert_eq!(
            found.iter().map(|f| f.outcome).collect::<Vec<_>>(),
            vec![Outcome::NotEvaluated],
            "{fill}: {:?}",
            found.iter().map(|f| &f.title).collect::<Vec<_>>()
        );
    }

    // White text over a picture.
    let over_picture = format!(
        "{}{}",
        picture(5, r#" descr="A dark photograph""#, 2_000_000),
        text_box(3, 500_000, 2_000_000, "<a:noFill/>", &white)
    );
    one(&check(&over_picture), rule, Outcome::NotEvaluated);
}

// ----------------------------------------------------------------- Excel --

/// What a synthetic one-sheet workbook is made of.
#[derive(Default)]
struct Xlsx<'a> {
    /// The rows of the sheet: each cell is `(style index, text)`.
    rows: &'a [&'a [(usize, &'a str)]],
    /// What follows `sheetData` in the sheet.
    after: &'a str,
    /// The core-properties title.
    title: Option<&'a str>,
    /// `headerRowCount` of a defined table over the cells, when there is one.
    table_header_rows: Option<u32>,
    /// Relationships of the sheet.
    rels: &'a [Rel<'a>],
}

/// Fonts: 0 black, 1 pale grey, 2 none stated. Fills: 2 near black, 3 pale
/// yellow. Cell formats pair them as the tests need.
const CELL_STYLES: &str = r#"<fonts count="3"><font><color rgb="FF000000"/></font><font><color rgb="FFBBBBBB"/></font><font><sz val="11"/></font></fonts><fills count="4"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF1F1F1F"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFF2CC"/></patternFill></fill></fills><cellXfs count="5"><xf fontId="0" fillId="0"/><xf fontId="1" fillId="0"/><xf fontId="0" fillId="2"/><xf fontId="1" fillId="2"/><xf fontId="0" fillId="3"/></cellXfs>"#;
const BLACK: usize = 0;
const PALE: usize = 1;
const BLACK_ON_DARK: usize = 2;
const PALE_ON_DARK: usize = 3;
const BLACK_ON_YELLOW: usize = 4;

impl Xlsx<'_> {
    fn bytes(&self) -> Vec<u8> {
        let column = |i: usize| char::from(b'A' + i as u8);
        let data: String = self
            .rows
            .iter()
            .enumerate()
            .map(|(r, cells)| {
                let cells: String = cells
                    .iter()
                    .enumerate()
                    .map(|(c, (style, text))| {
                        format!(
                            r#"<c r="{}{}" s="{style}" t="inlineStr"><is><t>{text}</t></is></c>"#,
                            column(c),
                            r + 1
                        )
                    })
                    .collect();
                format!(r#"<row r="{}">{cells}</row>"#, r + 1)
            })
            .collect();
        let width = self.rows.iter().map(|r| r.len()).max().unwrap_or(1).max(1);
        let range = format!("A1:{}{}", column(width - 1), self.rows.len().max(1));
        let table_part = if self.table_header_rows.is_some() {
            r#"<tableParts count="1"><tablePart r:id="rIdTable"/></tableParts>"#
        } else {
            ""
        };
        let sheet = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="{S}" xmlns:r="{OFFICE_REL}"><dimension ref="{range}"/><sheetData>{data}</sheetData>{}{table_part}</worksheet>"#,
            self.after
        );
        let workbook = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="{S}" xmlns:r="{OFFICE_REL}"><sheets><sheet name="Regions" sheetId="1" r:id="rId1"/></sheets></workbook>"#
        );
        let styles = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="{S}">{CELL_STYLES}</styleSheet>"#
        );
        let mut parts = vec![(
            "[Content_Types].xml".to_string(),
            format!(r#"{CT_HEAD}<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/><Override PartName="/xl/tables/table1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/></Types>"#).into_bytes(),
        )];
        parts.extend(root_parts("xl/workbook.xml", self.title));
        parts.push(("xl/workbook.xml".to_string(), workbook.into_bytes()));
        parts.push((
            "xl/_rels/workbook.xml.rels".to_string(),
            rels(&[
                ("rId1", "worksheet", "worksheets/sheet1.xml"),
                ("rId2", "styles", "styles.xml"),
            ]),
        ));
        parts.push(("xl/styles.xml".to_string(), styles.into_bytes()));
        parts.push(("xl/worksheets/sheet1.xml".to_string(), sheet.into_bytes()));
        let mut sheet_rels = self.rels.to_vec();
        if let Some(header_rows) = self.table_header_rows {
            sheet_rels.push(("rIdTable", "table", "../tables/table1.xml"));
            let columns: String = (1..=width)
                .map(|i| format!(r#"<tableColumn id="{i}" name="Column{i}"/>"#))
                .collect();
            parts.push((
                "xl/tables/table1.xml".to_string(),
                format!(r#"<?xml version="1.0" encoding="UTF-8"?><table xmlns="{S}" id="1" name="Regions" displayName="Regions" ref="{range}" headerRowCount="{header_rows}"><tableColumns count="{width}">{columns}</tableColumns></table>"#).into_bytes(),
            ));
        }
        if !sheet_rels.is_empty() {
            parts.push(("xl/worksheets/_rels/sheet1.xml.rels".to_string(), rels(&sheet_rels)));
        }
        zip(&parts)
    }

    fn check(&self) -> CheckReport {
        Session::open(&self.bytes(), None).unwrap().check()
    }
}

const REGIONS: &[&[(usize, &str)]] = &[
    &[(BLACK, "Region"), (BLACK, "Total")],
    &[(BLACK, "North"), (BLACK, "12")],
    &[(BLACK, "South"), (BLACK, "14")],
];

#[test]
fn xlsx_table_header_row_fails_a_defined_table_with_no_header_row() {
    let rule = "xlsx.table.header-row";
    let report = Xlsx {
        rows: REGIONS,
        table_header_rows: Some(0),
        ..Xlsx::default()
    }
    .check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "The table has no header row");
    assert_eq!(finding.target.as_deref(), Some("xl/tables/table1.xml"));
    assert!(
        finding.fix.operations.is_empty(),
        "a header row is never switched on here: it changes the table's range"
    );

    passes(
        &Xlsx {
            rows: REGIONS,
            table_header_rows: Some(1),
            ..Xlsx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn xlsx_table_header_row_asks_about_a_block_of_data_that_is_not_a_table() {
    let rule = "xlsx.table.header-row";
    let report = Xlsx {
        rows: REGIONS,
        ..Xlsx::default()
    }
    .check();
    let finding = one(&report, rule, Outcome::NeedsReview);
    assert_eq!(finding.title, "The sheet holds data that is not a defined table");
    assert_eq!(finding.target.as_deref(), Some("xl/worksheets/sheet1.xml"));

    // A few cells, or one column of them, are not taken for a data table.
    const NOTE: &[&[(usize, &str)]] = &[&[(BLACK, "Prepared by"), (BLACK, "Finance")]];
    const COLUMN: &[&[(usize, &str)]] = &[
        &[(BLACK, "Notes")],
        &[(BLACK, "a")],
        &[(BLACK, "b")],
        &[(BLACK, "c")],
        &[(BLACK, "d")],
        &[(BLACK, "e")],
    ];
    for rows in [NOTE, COLUMN] {
        silent(
            &Xlsx {
                rows,
                ..Xlsx::default()
            }
            .check(),
            rule,
        );
    }
}

fn hyperlinks(attributes: &str) -> String {
    format!(r#"<hyperlinks><hyperlink ref="A1" r:id="rIdLink"{attributes}/></hyperlinks>"#)
}

#[test]
fn xlsx_link_text_fails_a_link_that_does_not_say_where_it_goes() {
    let rule = "xlsx.link.text";
    const LINK: &[Rel] = &[("rIdLink", "hyperlink", "https://example.org/report-2026")];
    let book = |text: &'static str, attributes: &str| {
        let rows: &[&[(usize, &str)]] = &[&[(BLACK, text)]];
        Xlsx {
            rows,
            after: &hyperlinks(attributes),
            rels: LINK,
            ..Xlsx::default()
        }
        .bytes()
    };
    let check = |text: &'static str, attributes: &str| {
        Session::open(&book(text, attributes), None)
            .unwrap()
            .check()
    };

    let report = check("click here", "");
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.target.as_deref(), Some("xl/worksheets/sheet1.xml#link:A1"));
    assert!(
        finding
            .explanation
            .contains("https://example.org/report-2026")
    );

    // A bare address is a question, and a ScreenTip does not answer it: it
    // is named in the finding and the text still has to be rewritten by hand.
    let address = "https://example.org/report-2026";
    let report = check(address, "");
    let finding = one(&report, rule, Outcome::NeedsReview);
    assert!(finding.fix.operations.is_empty());
    assert!(!finding.explanation.contains("ScreenTip"));
    let report = check(address, r#" tooltip="The 2026 annual report""#);
    let finding = one(&report, rule, Outcome::NeedsReview);
    assert!(finding.fix.operations.is_empty());
    assert!(
        finding
            .explanation
            .contains(r#"It has the ScreenTip "The 2026 annual report", which does not count as link text."#)
    );
    assert!(finding.evidence.iter().any(|e| e.rule == "link.screenTip"));
    let report = check("click here", r#" tooltip="The 2026 annual report""#);
    assert!(one(&report, rule, Outcome::Fail).explanation.contains("ScreenTip"));
    // A ScreenTip of white space is none.
    let report = check(address, r#" tooltip="  ""#);
    assert!(!one(&report, rule, Outcome::NeedsReview).explanation.contains("ScreenTip"));
    // Descriptive text passes with or without one.
    passes(&check("The 2026 annual report", r#" tooltip="Opens in the browser""#), rule);

    passes(&check("The 2026 annual report", ""), rule);

    let plain: &[&[(usize, &str)]] = &[&[(BLACK, "No link")]];
    silent(
        &Xlsx {
            rows: plain,
            ..Xlsx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn xlsx_metadata_title_fails_without_a_title_property() {
    let rule = "xlsx.metadata.title";
    let book = Xlsx {
        rows: REGIONS,
        ..Xlsx::default()
    };
    let report = book.check();
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "The document has no title");
    assert_eq!(finding.fix.operations[0].kind, "set_title");
    passes(&fixed(&book.bytes(), finding, json!({"title": "Totals by region"})), rule);
    passes(
        &Xlsx {
            rows: REGIONS,
            title: Some("Totals by region"),
            ..Xlsx::default()
        }
        .check(),
        rule,
    );
}

#[test]
fn xlsx_cell_contrast_fails_a_font_colour_too_close_to_the_fill() {
    let rule = "xlsx.cell.contrast";
    let check = |style: usize, text: &'static str| {
        let rows: &[&[(usize, &str)]] = &[&[(style, text)]];
        Xlsx {
            rows,
            ..Xlsx::default()
        }
        .check()
    };

    // Pale grey on the white of a cell with no fill.
    let report = check(PALE, "Total");
    let finding = one(&report, rule, Outcome::Fail);
    assert_eq!(finding.title, "Cell text contrast is 1.92:1, below 4.5:1");
    assert_eq!(finding.target.as_deref(), Some("xl/worksheets/sheet1.xml#A1"));
    // Black on a near-black fill.
    let report = check(BLACK_ON_DARK, "Total");
    let finding = one(&report, rule, Outcome::Fail);
    assert!(
        finding
            .evidence
            .iter()
            .any(|e| e.rule == "contrast.background" && e.value == "1F1F1F")
    );

    for good in [BLACK, PALE_ON_DARK, BLACK_ON_YELLOW] {
        passes(&check(good, "Total"), rule);
    }

    // A cell with nothing in it has no text to read, whatever its colours.
    silent(&check(PALE, ""), rule);
}

/// The rules this file is answerable for: each is named in a test above.
#[test]
fn every_rule_without_an_earlier_verdict_test_is_a_rule_of_its_profile() {
    let docx = Docx {
        body: &para("Text."),
        ..Docx::default()
    }
    .check();
    let pptx = Pptx {
        shapes: &title_shape(2, "Sales"),
        ..Pptx::default()
    }
    .check();
    let xlsx = Xlsx {
        rows: REGIONS,
        ..Xlsx::default()
    }
    .check();
    for (report, rules) in [
        (
            &docx,
            &[
                "docx.heading.structure",
                "docx.heading.visual-only",
                "docx.table.header-row",
                "docx.table.complexity",
                "docx.link.text",
                "docx.metadata.title",
                "docx.metadata.language",
            ][..],
        ),
        (
            &pptx,
            &[
                "pptx.object.alt-text",
                "pptx.slide.reading-order",
                "pptx.table.header-row",
                "pptx.table.complexity",
                "pptx.link.text",
                "pptx.metadata.title",
                "pptx.text.language",
                "pptx.text.contrast",
            ][..],
        ),
        (
            &xlsx,
            &[
                "xlsx.table.header-row",
                "xlsx.link.text",
                "xlsx.metadata.title",
                "xlsx.cell.contrast",
            ][..],
        ),
    ] {
        for rule in rules {
            assert!(
                report.rules.iter().any(|r| r.rule_id == *rule),
                "{rule} is gone from {}",
                report.profile
            );
        }
    }
}
