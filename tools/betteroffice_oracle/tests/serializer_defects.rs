// SPDX-License-Identifier: MIT OR Apache-2.0
//! 6. Negative tests: why BetterOffice's WRITERS stay disabled for
//! remediation.
//!
//! These tests pass when the defect is present. They exist so the reason is
//! a recorded, re-runnable fact rather than a remembered audit note; if
//! BetterOffice fixes its serializer they fail, and that is the signal to
//! look again. Everything goes through BetterOffice's public API:
//! `parse_docx_s9_wire` -> `S13SaveRequest` -> `write_docx_s13`, the same
//! round trip its own `tests/fidelity_replay.rs` uses, and the public
//! `serialize_drawing_content`.

use betteroffice_oracle::{fixtures, print_table};
use docx_parse::serializer::{
    S13SaveRequest, SerializerContext, SerializerDeterminism, serialize_drawing_content, write_docx_s13_with_warnings,
};
use docx_parse::{S9ParseOptions, parse_docx_s9_wire};
use serde_json::{Value, json};

fn determinism() -> Value {
    json!({"seed": "0".repeat(64), "now": "2000-01-01T00:00:00.000Z"})
}

fn document_xml(bytes: &[u8]) -> String {
    let parts = ooxml_opc::unzip_parts(bytes).unwrap();
    String::from_utf8(parts.into_iter().find(|(n, _)| n == "word/document.xml").unwrap().1).unwrap()
}

/// Parse, optionally edit the model, save.
fn save(bytes: &[u8], edit: impl Fn(&mut Value)) -> (Vec<u8>, Vec<String>) {
    let parsed = parse_docx_s9_wire(bytes, S9ParseOptions::default()).unwrap();
    let package = parsed.document.package;
    let mut content = serde_json::to_value(&package.document.content).unwrap();
    edit(&mut content);
    let request: S13SaveRequest = serde_json::from_value(json!({
        "determinism": determinism(),
        "document": {
            "content": content,
            "finalSectionProperties": package.document.final_section_properties,
            "customRootBindings": package.document.custom_root_bindings,
            "comments": package.document.comments
        },
        "relationshipEntries": package.relationship_entries,
        "options": {"updateModifiedDate": false}
    }))
    .unwrap();
    write_docx_s13_with_warnings(request, bytes).unwrap()
}

/// The `wp:docPr` start tag (and whether it has children) for a docPr id.
fn doc_pr(xml: &str, id: u32) -> String {
    let start = xml.find(&format!(r#"<wp:docPr id="{id}""#)).unwrap_or_else(|| panic!("no docPr {id} in {xml}"));
    let end = start + xml[start..].find('>').unwrap() + 1;
    xml[start..end].to_string()
}

fn image(content: &Value, paragraph: usize) -> Value {
    content[paragraph]["content"][1]["content"][0]["image"].clone()
}

#[test]
fn betteroffice_serializer_loses_picture_title() {
    let source = fixtures::pictures_docx();
    let original = document_xml(&source);
    assert!(doc_pr(&original, 1).contains(r#"title="Revenue chart""#));

    // The parser reads the title: the loss is in the writer.
    let parsed = parse_docx_s9_wire(&source, S9ParseOptions::default()).unwrap();
    let content = serde_json::to_value(&parsed.document.package.document.content).unwrap();
    assert_eq!(image(&content, 0)["title"], json!("Revenue chart"));
    assert_eq!(image(&content, 0)["alt"], json!("A bar chart of revenue"));

    // (a) A save that changes nothing.
    let (unedited, warnings_a) = save(&source, |_| {});
    let unedited = document_xml(&unedited);
    // (b) A save after the one edit a remediation tool makes: new alt text.
    let (edited, warnings_b) = save(&source, |content| {
        content[0]["content"][1]["content"][0]["image"]["alt"] = json!("Revenue rises each quarter");
    });
    let edited = document_xml(&edited);
    // (c) The public drawing serializer on the parsed picture.
    let model: docx_parse::image::Image = serde_json::from_value(image(&content, 0)).unwrap();
    let mut context =
        SerializerContext::new(&serde_json::from_value::<SerializerDeterminism>(determinism()).unwrap()).unwrap();
    let direct = serialize_drawing_content(&model, &mut context).unwrap();

    print_table(
        "6a. wp:docPr of the described picture through BetterOffice's writer",
        &["path", "wp:docPr written", "title kept", "warnings"],
        &[
            vec!["source file".into(), doc_pr(&original, 1), "yes".into(), "-".into()],
            vec!["parse -> write_docx_s13, no edit".into(), doc_pr(&unedited, 1), doc_pr(&unedited, 1).contains("title=").to_string(), format!("{warnings_a:?}")],
            vec!["parse -> edit alt -> write_docx_s13".into(), doc_pr(&edited, 1), doc_pr(&edited, 1).contains("title=").to_string(), format!("{warnings_b:?}")],
            vec!["serialize_drawing_content(parsed image)".into(), doc_pr(&direct, 1), doc_pr(&direct, 1).contains("title=").to_string(), "-".into()],
        ],
    );

    // The defect: the title is gone on every path, and nothing warns.
    for (path, xml) in [("unedited save", &unedited), ("edited save", &edited), ("direct", &direct)] {
        assert!(!xml.contains("Revenue chart"), "{path}: the title survived; the defect is fixed, revisit the writer ban");
        assert!(doc_pr(xml, 1).contains("descr="), "{path}: descr is still written");
    }
    assert_eq!(doc_pr(&unedited, 1), r#"<wp:docPr id="1" name="Picture 1" descr="A bar chart of revenue"/>"#);
    assert!(warnings_a.is_empty() && warnings_b.is_empty(), "the loss is silent");

    // Not asked for, but seen in the same output and worth recording: the
    // picture's own name is replaced by the media file name.
    println!("\n   also changed by the unedited save: pic:cNvPr name \"Picture 1\" -> {}",
        if unedited.contains(r#"<pic:cNvPr id="1" name="image1.png"/>"#) { "\"image1.png\"" } else { "(unchanged)" });
    assert!(original.contains(r#"<pic:cNvPr id="1" name="Picture 1"/>"#));
    assert!(unedited.contains(r#"<pic:cNvPr id="1" name="image1.png"/>"#));
}

#[test]
fn betteroffice_serializer_loses_the_decorative_mark_or_writes_hidden() {
    let source = fixtures::pictures_docx();
    let original = document_xml(&source);
    assert!(original.contains("adec:decorative") && !doc_pr(&original, 2).contains("hidden"));

    // The parser sees the mark in one of its two models of the drawing, and
    // not in the one the writer serializes from.
    let parsed = parse_docx_s9_wire(&source, S9ParseOptions::default()).unwrap();
    let content = serde_json::to_value(&parsed.document.package.document.content).unwrap();
    let drawing = content[1]["content"][1]["content"][0]["drawing"].clone();
    let model = image(&content, 1);
    println!("\n== 6b. How BetterOffice parses the adec:decorative picture");
    println!("   drawing properties: decorative = {}, hidden = {}", drawing["decorative"], drawing["hidden"]);
    println!("   image model       : decorative = {}", model.get("decorative").unwrap_or(&Value::Null));
    assert_eq!(drawing["decorative"], json!(true));
    assert_eq!(model.get("decorative"), None, "the image model does not carry the mark");

    // (a) A save that changes nothing: the mark is dropped, nothing replaces it.
    let (unedited, warnings) = save(&source, |_| {});
    let unedited = document_xml(&unedited);

    // (b) The writer given a picture its model says is decorative, which is
    // what an editor built on this model sets: it writes hidden="1".
    let mut flagged: docx_parse::image::Image = serde_json::from_value(model.clone()).unwrap();
    flagged.decorative = Some(true);
    let mut context =
        SerializerContext::new(&serde_json::from_value::<SerializerDeterminism>(determinism()).unwrap()).unwrap();
    let direct = serialize_drawing_content(&flagged, &mut context).unwrap();
    // (c) The same through a whole save.
    let (saved_flagged, _) = save(&source, |content| {
        content[1]["content"][1]["content"][0]["image"]["decorative"] = json!(true);
    });
    let saved_flagged = document_xml(&saved_flagged);

    let row = |path: &str, xml: &str| {
        vec![
            path.to_string(),
            doc_pr(xml, 2),
            xml.contains("adec:decorative").to_string(),
            doc_pr(xml, 2).contains(r#"hidden="1""#).to_string(),
        ]
    };
    print_table(
        "6b. wp:docPr of the decorative picture through BetterOffice's writer",
        &["path", "wp:docPr written", "adec:decorative kept", "hidden=\"1\" written"],
        &[
            row("source file", &original),
            row("parse -> write_docx_s13, no edit", &unedited),
            row("serialize_drawing_content(image.decorative = true)", &direct),
            row("parse -> set image.decorative -> write_docx_s13", &saved_flagged),
        ],
    );

    // Defect 1: an unedited round trip silently turns a decorative picture
    // into an undescribed one.
    assert!(!unedited.contains("decorative"), "the mark survived; the defect is fixed, revisit the writer ban");
    assert_eq!(doc_pr(&unedited, 2), r#"<wp:docPr id="2" name="Picture 2"/>"#);
    assert!(warnings.is_empty(), "the loss is silent");
    // Defect 2: asked to write "decorative", the writer writes "hidden"
    // instead: the picture stops being shown, and it is still not marked
    // decorative in the way Word reads.
    for (path, xml) in [("direct", &direct), ("saved", &saved_flagged)] {
        assert_eq!(doc_pr(xml, 2), r#"<wp:docPr id="2" name="Picture 2" hidden="1"/>"#, "{path}");
        assert!(!xml.contains("adec:decorative"), "{path}");
    }
}

/// Their own fidelity oracle, run on their own writer's unedited round trip
/// of the same file. Printed in full; pinned on the two lines that matter.
#[test]
fn betteroffice_fidelity_oracle_reports_its_own_serializer_on_this_file() {
    let source = fixtures::pictures_docx();
    let (saved, _) = save(&source, |_| {});
    let before = ooxml_opc::unzip_parts(&source).unwrap();
    let after = ooxml_opc::unzip_parts(&saved).unwrap();
    let findings = ooxml_fidelity::roundtrip_findings(&before, &after).unwrap();
    println!("\n== 6c. ooxml-fidelity roundtrip_findings on BetterOffice's own unedited save ({} findings)", findings.len());
    for f in &findings {
        println!("   {f}");
    }
    assert!(findings.iter().any(|f| f == "fingerprint differs: word/document.xml"), "{findings:#?}");
    assert!(
        findings.iter().any(|f| f.starts_with("census loss") && f.contains("decorative")),
        "their census sees the decorative element go: {findings:#?}"
    );
}
