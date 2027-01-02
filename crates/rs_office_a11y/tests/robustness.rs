// SPDX-License-Identifier: MIT OR Apache-2.0
//! Defect classes found by the December 2026 audit, each as a synthetic
//! package: strict-conformance namespaces, a part that yields no nodes,
//! damage that was in the file before any change, targets that moved or
//! changed, package limits, and values that used to underflow.

use std::io::{Cursor, Write};
use std::time::Instant;

use rs_office_a11y::{
    Code, Limits, NodeKind, Operation, Outcome, Package, Session, TransactionPolicy,
    package::Problem,
};
use serde_json::{Value, json};

const CT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="sigs" ContentType="application/vnd.openxmlformats-package.digital-signature-origin"/>"#;
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const T_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const S_REL: &str = "http://purl.oclc.org/ooxml/officeDocument/relationships";
const T_W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const S_W: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const DOCX_CT: &str = r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#;
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 1, 2, 3];

fn zip(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut w = zip::write::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts {
        w.start_file(*name, options).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn rels(base: &str, entries: &[(&str, &str, &str)]) -> Vec<u8> {
    let body: String = entries
        .iter()
        .map(|(id, kind, target)| {
            format!(r#"<Relationship Id="{id}" Type="{base}/{kind}" Target="{target}"/>"#)
        })
        .collect();
    format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}">{body}</Relationships>"#).into_bytes()
}

/// A Word document whose body is `body`, in the transitional or the strict
/// namespaces.
fn docx_of(
    body: &str,
    strict: bool,
    extra: &[(&str, Vec<u8>)],
    doc_rels: &[(&str, &str, &str)],
) -> Vec<u8> {
    let (w, rel) = if strict { (S_W, S_REL) } else { (T_W, T_REL) };
    let conformance = if strict {
        r#" w:conformance="strict""#
    } else {
        ""
    };
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{w}" xmlns:r="{rel}"{conformance}><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    let mut parts: Vec<(&str, Vec<u8>)> = vec![
        ("[Content_Types].xml", format!("{CT}{DOCX_CT}</Types>").into_bytes()),
        ("_rels/.rels", rels(rel, &[("rId1", "officeDocument", "word/document.xml")])),
        ("word/document.xml", document.into_bytes()),
    ];
    if !doc_rels.is_empty() {
        parts.push(("word/_rels/document.xml.rels", rels(rel, doc_rels)));
    }
    parts.extend(extra.iter().cloned());
    zip(&parts)
}

fn paragraphs(count: usize) -> String {
    (0..count)
        .map(|i| {
            format!(r#"<w:p><w:r><w:t>Paragraph number {i} of the report body.</w:t></w:r></w:p>"#)
        })
        .collect()
}

fn one(session: &mut Session, operation: Operation) -> rs_office_a11y::PatchResult {
    let set = session.change_set(vec![operation]);
    session.apply(&set).unwrap()
}

#[test]
fn a_strict_conformance_document_is_read_like_a_transitional_one() {
    let body = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:outlineLvl w:val="0"/></w:pPr><w:r><w:t>Annual report</w:t></w:r></w:p>{}"#,
        paragraphs(14)
    );
    let strict = Session::open(&docx_of(&body, true, &[], &[]), Some("strict")).unwrap();
    let plain = Session::open(&docx_of(&body, false, &[], &[]), Some("plain")).unwrap();
    let count = |s: &Session| {
        s.snapshot()
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Paragraph)
            .count()
    };
    assert_eq!(count(&plain), 15);
    assert_eq!(count(&strict), 15, "a strict document must yield the same paragraphs");
    let heading = strict
        .snapshot()
        .nodes
        .iter()
        .find(|n| n.text.as_deref() == Some("Annual report"))
        .unwrap();
    assert_eq!(heading.semantics.role.as_deref(), Some("heading"));
    assert!(
        strict
            .snapshot()
            .coverage
            .iter()
            .any(|g| g.area == "strict-conformance"),
        "the snapshot says the file is strict"
    );
}

#[test]
fn a_strict_document_is_checked_but_not_rewritten() {
    let body = format!(r#"<w:p><w:r><w:t>Only line</w:t></w:r></w:p>{}"#, paragraphs(2));
    let mut session = Session::open(&docx_of(&body, true, &[], &[]), None).unwrap();
    let result = one(
        &mut session,
        Operation::new("set_title", None, None, json!({"title": "Report"})),
    );
    assert!(!result.committed);
    assert_eq!(result.operations[0].code, Some(Code::OperationUnsupported));
    assert_eq!(session.revision(), 0);
}

#[test]
fn a_main_part_that_yields_no_nodes_is_never_reported_as_passing() {
    // The body is not well formed, so nothing can be read from it.
    let broken = zip(&[
        ("[Content_Types].xml", format!("{CT}{DOCX_CT}</Types>").into_bytes()),
        ("_rels/.rels", rels(T_REL, &[("rId1", "officeDocument", "word/document.xml")])),
        (
            "word/document.xml",
            format!(r#"<w:document xmlns:w="{T_W}"><w:body><w:p></w:body></w:document>"#)
                .into_bytes(),
        ),
    ]);
    let session = Session::open(&broken, None).unwrap();
    assert!(session.snapshot().nodes.is_empty());
    let report = session.check();
    assert!(
        report.findings.iter().all(|f| f.outcome != Outcome::Pass),
        "no rule may pass on a document that was not read: {:?}",
        report
            .findings
            .iter()
            .filter(|f| f.outcome == Outcome::Pass)
            .map(|f| &f.rule_id)
            .collect::<Vec<_>>()
    );
    assert!(!report.rules.is_empty());
    for rule in &report.rules {
        assert_eq!(rule.status, "not_evaluated", "{} claims to have run", rule.rule_id);
        assert_eq!(rule.pass, 0);
    }
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.outcome == Outcome::NotEvaluated && f.target.is_none()),
        "the report says in a finding that the document was not evaluated"
    );
}

#[test]
fn damage_that_was_already_in_the_file_does_not_block_a_fix() {
    let body = paragraphs(2);
    let bytes = docx_of(&body, false, &[], &[("rId9", "image", "media/missing.png")]);
    let package = Package::read(&bytes).unwrap();
    let problems = package.problems();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(matches!(&problems[0], Problem::MissingTarget { id, .. } if id == "rId9"));

    let mut session = Session::open(&bytes, None).unwrap();
    assert!(
        session
            .snapshot()
            .coverage
            .iter()
            .any(|g| g.area == "package-damage"),
        "the damage is reported, not hidden"
    );
    let result = one(
        &mut session,
        Operation::new("set_title", None, None, json!({"title": "Report"})),
    );
    assert!(result.committed, "{:?}", result.operations);
    assert_eq!(session.snapshot().metadata.title.as_deref(), Some("Report"));
    // The dangling relationship is still there, exactly as it was.
    let after = Package::read(&session.bytes().unwrap()).unwrap();
    assert_eq!(after.problems(), problems);
}

#[test]
fn damage_a_change_would_add_is_still_refused() {
    let base = Package::read(&docx_of(
        &paragraphs(1),
        false,
        &[],
        &[("rId9", "image", "media/missing.png")],
    ))
    .unwrap();
    let mut worse = base.clone();
    worse
        .set(
            "word/_rels/document.xml.rels",
            rels(
                T_REL,
                &[
                    ("rId9", "image", "media/missing.png"),
                    ("rId10", "image", "media/also-missing.png"),
                ],
            ),
        )
        .unwrap();
    assert!(base.validate_against(&base).is_ok());
    let error = worse.validate_against(&base).unwrap_err();
    assert_eq!(error.code, Code::PatchInvalid);
    assert!(error.message.contains("rId10"), "{}", error.message);
    assert!(
        !error.message.contains("rId9"),
        "only the new damage is named: {}",
        error.message
    );
}

#[test]
fn a_target_that_changed_since_it_was_recorded_is_refused_as_stale() {
    let body =
        format!(r#"<w:p><w:r><w:t>First heading candidate</w:t></w:r></w:p>{}"#, paragraphs(2));
    let mut session = Session::open(&docx_of(&body, false, &[], &[]), None).unwrap();
    let target = session
        .snapshot()
        .nodes
        .iter()
        .find(|n| n.text.as_deref() == Some("First heading candidate"))
        .unwrap()
        .clone();

    let mut wrong =
        Operation::new("set_heading_level", Some(&target.id), None, json!({"level": 1}));
    wrong.expected_fingerprint = Some("0000000000000000".to_string());
    let refused = one(&mut session, wrong);
    assert!(!refused.committed);
    assert_eq!(refused.operations[0].code, Some(Code::TargetStale));

    let mut right =
        Operation::new("set_heading_level", Some(&target.id), None, json!({"level": 1}));
    right.expected_fingerprint = Some(target.source.fingerprint.clone());
    let applied = one(&mut session, right);
    assert!(applied.committed, "{:?}", applied.operations);
}

#[test]
fn a_recorded_source_is_found_again_only_when_one_object_answers() {
    let body = r#"<w:p><w:r><w:t>Twin</w:t></w:r></w:p><w:p><w:r><w:t>Twin</w:t></w:r></w:p><w:p><w:r><w:t>Single</w:t></w:r></w:p>"#;
    let first = Session::open(&docx_of(body, false, &[], &[]), None).unwrap();
    let find = |s: &Session, text: &str, nth: usize| {
        s.snapshot()
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::Paragraph && n.text.as_deref() == Some(text))
            .nth(nth)
            .unwrap()
            .source
            .clone()
    };
    let single = find(&first, "Single", 0);
    let twin = find(&first, "Twin", 1);

    // The same document with a paragraph added at the top: everything moved.
    let moved = format!(r#"<w:p><w:r><w:t>New opening</w:t></w:r></w:p>{body}"#);
    let second = Session::open(&docx_of(&moved, false, &[], &[]), None).unwrap();
    let hit = second.relocate(&single, None);
    assert_eq!(hit.status, "moved");
    assert_eq!(
        second
            .snapshot()
            .node(hit.node_id.as_deref().unwrap())
            .unwrap()
            .text
            .as_deref(),
        Some("Single")
    );
    let twins = second.relocate(&twin, None);
    assert_eq!(twins.status, "ambiguous", "two identical paragraphs cannot be told apart");
    assert!(twins.node_id.is_none());
    assert_eq!(twins.candidates.len(), 2);

    // The very same package: the place tells the twins apart. Without that
    // knowledge it does not.
    let hash = first.snapshot().package_hash.clone();
    assert_eq!(first.relocate(&twin, Some(&hash)).status, "exact");
    assert_eq!(first.relocate(&twin, None).status, "ambiguous");
    assert_eq!(first.relocate(&single, None).status, "exact");

    // Content gone.
    let gone =
        Session::open(&docx_of(r#"<w:p><w:r><w:t>Other</w:t></w:r></w:p>"#, false, &[], &[]), None)
            .unwrap();
    assert_eq!(gone.relocate(&single, None).status, "missing");
}

#[test]
fn opening_a_long_document_takes_time_in_proportion_to_its_length() {
    let time = |count: usize| {
        let bytes = docx_of(&paragraphs(count), false, &[], &[]);
        (0..3)
            .map(|_| {
                let started = Instant::now();
                let session = Session::open(&bytes, None).unwrap();
                assert!(session.snapshot().nodes.len() >= count);
                started.elapsed().as_secs_f64()
            })
            .fold(f64::MAX, f64::min)
    };
    let (small, large) = (time(4_000), time(16_000));
    // Four times the paragraphs: about four times the work when linear,
    // about sixteen when every paragraph rescans its siblings.
    assert!(
        large < small * 8.0 + 0.05,
        "16,000 paragraphs took {large:.3}s against {small:.3}s for 4,000"
    );
}

#[test]
fn a_package_that_expands_far_beyond_its_size_is_refused() {
    let bomb = zip(&[
        ("[Content_Types].xml", format!("{CT}{DOCX_CT}</Types>").into_bytes()),
        ("_rels/.rels", rels(T_REL, &[("rId1", "officeDocument", "word/document.xml")])),
        (
            "word/document.xml",
            format!(r#"<w:document xmlns:w="{T_W}"><w:body/></w:document>"#).into_bytes(),
        ),
        ("word/media/zeros.bin", vec![0u8; 48 << 20]),
    ]);
    assert!(bomb.len() < 1 << 20, "the fixture is small on disk");
    let error = Package::read_with(&bomb, &Limits::browser()).unwrap_err();
    assert_eq!(error.code, Code::LimitExceeded);
    assert!(error.message.contains("ratio"), "{}", error.message);
}

#[test]
fn package_limits_are_applied_to_entries_size_and_input() {
    let limits = Limits {
        max_entries: 4,
        ..Limits::browser()
    };
    let mut parts: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".to_string(), format!("{CT}{DOCX_CT}</Types>").into_bytes()),
        (
            "_rels/.rels".to_string(),
            rels(T_REL, &[("rId1", "officeDocument", "word/document.xml")]),
        ),
        (
            "word/document.xml".to_string(),
            format!(r#"<w:document xmlns:w="{T_W}"><w:body/></w:document>"#).into_bytes(),
        ),
    ];
    for i in 0..3 {
        parts.push((format!("word/media/i{i}.png"), PNG.to_vec()));
    }
    let borrowed: Vec<(&str, Vec<u8>)> =
        parts.iter().map(|(n, d)| (n.as_str(), d.clone())).collect();
    let bytes = zip(&borrowed);
    assert_eq!(Package::read_with(&bytes, &limits).unwrap_err().code, Code::LimitExceeded);
    assert!(Package::read_with(&bytes, &Limits::browser()).is_ok());

    let tiny_input = Limits {
        max_input_bytes: 64,
        ..Limits::browser()
    };
    assert_eq!(Package::read_with(&bytes, &tiny_input).unwrap_err().code, Code::LimitExceeded);

    let tiny_total = Limits {
        max_total_bytes: 256,
        ..Limits::browser()
    };
    assert_eq!(Package::read_with(&bytes, &tiny_total).unwrap_err().code, Code::LimitExceeded);
}

#[test]
fn markup_nested_beyond_the_limit_is_an_error_and_not_a_crash() {
    let deep = format!("{}{}", "<w:tbl>".repeat(400), "</w:tbl>".repeat(400));
    let bytes = docx_of(&deep, false, &[], &[]);
    // The part is reported as unreadable; nothing panics and nothing passes.
    let session = Session::open(&bytes, None).unwrap();
    assert!(
        session
            .snapshot()
            .coverage
            .iter()
            .any(|g| g.area == "unreadable-part")
    );
    assert!(
        session
            .check()
            .findings
            .iter()
            .all(|f| f.outcome != Outcome::Pass)
    );
}

#[test]
fn a_signed_package_is_checked_but_never_rewritten() {
    let bytes = docx_of(
        &paragraphs(2),
        false,
        &[
            ("_xmlsignatures/origin.sigs", Vec::new()),
            (
                "_xmlsignatures/sig1.xml",
                br#"<Signature xmlns="http://www.w3.org/2000/09/xmldsig#"/>"#.to_vec(),
            ),
        ],
        &[],
    );
    let mut session = Session::open(&bytes, None).unwrap();
    assert!(
        session
            .snapshot()
            .coverage
            .iter()
            .any(|g| g.area == "digital-signature")
    );
    let result = one(
        &mut session,
        Operation::new("set_title", None, None, json!({"title": "Report"})),
    );
    assert!(!result.committed);
    assert_eq!(result.operations[0].code, Some(Code::OperationBlocked));
}

const XLSX_CT: &str = r#"<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#;
const T_S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

#[test]
fn a_row_or_column_numbered_zero_is_read_without_underflow() {
    let sheet = format!(
        r#"<worksheet xmlns="{T_S}"><cols><col min="0" max="0" hidden="1"/></cols><sheetData><row r="0" hidden="1"><c r="A1" t="inlineStr"><is><t>x</t></is></c></row></sheetData></worksheet>"#
    );
    let bytes = zip(&[
        ("[Content_Types].xml", format!("{CT}{XLSX_CT}</Types>").into_bytes()),
        ("_rels/.rels", rels(T_REL, &[("rId1", "officeDocument", "xl/workbook.xml")])),
        ("xl/workbook.xml", format!(r#"<workbook xmlns="{T_S}" xmlns:r="{T_REL}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#).into_bytes()),
        ("xl/_rels/workbook.xml.rels", rels(T_REL, &[("rId1", "worksheet", "worksheets/sheet1.xml")])),
        ("xl/worksheets/sheet1.xml", sheet.into_bytes()),
    ]);
    let session = Session::open(&bytes, None).unwrap();
    assert!(
        session
            .snapshot()
            .nodes
            .iter()
            .any(|n| n.kind == NodeKind::Sheet)
    );
}

#[test]
fn every_capability_a_node_advertises_has_a_writer_behind_it() {
    const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
    const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
    let frame = format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="7" name="Table 1"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></p:xfrm><a:graphic><a:graphicData uri="{A}/table"><a:tbl><a:tblPr/><a:tblGrid><a:gridCol w="100"/></a:tblGrid><a:tr h="10"><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>Year</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#
    );
    let slide = format!(
        r#"<p:sld xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{T_REL}"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{frame}</p:spTree></p:cSld></p:sld>"#
    );
    let bytes = zip(&[
        ("[Content_Types].xml", format!(r#"{CT}<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/></Types>"#).into_bytes()),
        ("_rels/.rels", rels(T_REL, &[("rId1", "officeDocument", "ppt/presentation.xml")])),
        ("ppt/presentation.xml", format!(r#"<p:presentation xmlns:p="{P}" xmlns:r="{T_REL}"><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/></p:presentation>"#).into_bytes()),
        ("ppt/_rels/presentation.xml.rels", rels(T_REL, &[("rId1", "slide", "slides/slide1.xml")])),
        ("ppt/slides/slide1.xml", slide.into_bytes()),
    ]);
    let session = Session::open(&bytes, None).unwrap();
    let table = session
        .snapshot()
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Table)
        .expect("the table is a node")
        .clone();
    for capability in table.capabilities.iter().filter(|c| c.supported) {
        let value: Value = match capability.kind.as_str() {
            "set_alt_text" => json!({"description": "Sales by year"}),
            "set_decorative" => json!({"decorative": true}),
            "set_table_header_row" => json!({"header": true}),
            _ => continue,
        };
        let mut fresh = Session::open(&bytes, None).unwrap();
        let mut set = fresh.change_set(vec![Operation::new(
            &capability.kind,
            Some(&table.id),
            None,
            value,
        )]);
        set.transaction = TransactionPolicy::Atomic;
        let result = fresh.apply(&set).unwrap();
        assert!(
            result.committed,
            "{} is advertised on a table but was refused: {:?}",
            capability.kind, result.operations[0].reason
        );
    }
}

/// Prints open and check times for long documents. Run in release:
/// `cargo test -p rs_office_a11y --release --test robustness -- --ignored --nocapture profile`.
#[test]
#[ignore = "a measurement, not an assertion"]
fn profile_open_times() {
    for count in [1_000usize, 4_000, 8_000, 16_000] {
        let bytes = docx_of(&paragraphs(count), false, &[], &[]);
        let started = Instant::now();
        let session = Session::open(&bytes, None).unwrap();
        let open = started.elapsed();
        let started = Instant::now();
        let report = session.check();
        println!(
            "paragraphs={count} file_bytes={} open_ms={:.1} check_ms={:.1} nodes={} findings={}",
            bytes.len(),
            open.as_secs_f64() * 1e3,
            started.elapsed().as_secs_f64() * 1e3,
            session.snapshot().nodes.len(),
            report.findings.len()
        );
    }
}
