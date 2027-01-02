// SPDX-License-Identifier: MIT OR Apache-2.0
//! Comparison 5: the fidelity of OUR patcher, judged by THEIR tools.
//!
//! The synthetic DOCX of `tests/a11y.rs` (`docx(true)`) gets one picture's
//! alternative text and a document title through `Session::apply`. The
//! package before and after is then read by BetterOffice's own container
//! reader and handed to its fidelity oracles (`ooxml-fidelity`: structural
//! fingerprint, semantic digest, element census, round-trip findings) and
//! its token diff (`ooxml-diff`).
//!
//! Scope: `ooxml-fidelity`'s semantic digest models WordprocessingML only
//! (its module is `wml`; its list of modelled parts is `word/...`). Nothing
//! here says anything about PPTX or XLSX patches.

use std::collections::BTreeMap;

use betteroffice_oracle::{fixtures, print_table};
use ooxml_diff::{DiffKind, DiffLimits, LimitFallback, diff_tokens};
use ooxml_fidelity::{XmlLimits, element_census, losses, parse_part, roundtrip_findings, structural_fingerprint, wml};
use rs_office_a11y::{Operation, Session};
use serde_json::json;

const ALT: &str = "Revenue by quarter, rising from Q1 to Q4";
const TITLE: &str = "Budget 2027";
const TARGET: &str = "word/document.xml#docPr:2";

/// Split XML into tags and the text between them, so a token diff names the
/// element that changed.
fn tokens(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find('<') {
        if start > 0 {
            out.push(rest[..start].to_string());
        }
        let end = rest[start..].find('>').map_or(rest.len(), |e| start + e + 1);
        out.push(rest[start..end].to_string());
        rest = &rest[end..];
    }
    if !rest.is_empty() {
        out.push(rest.to_string());
    }
    out
}

#[test]
fn our_docx_patch_changes_only_what_was_asked_by_betteroffice_fidelity_tools() {
    let before = fixtures::a11y_docx(true);
    let mut session = Session::open(&before, Some("doc")).unwrap();
    let set = session.change_set(vec![
        Operation::new("set_alt_text", Some(TARGET), None, json!({"description": ALT})),
        Operation::new("set_title", None, None, json!({"title": TITLE})),
    ]);
    let result = session.apply(&set).expect("the change set is admissible");
    assert!(result.committed);
    assert!(result.operations.iter().all(|o| o.verified == Some(true)), "{:?}", result.operations);
    let after = session.bytes().unwrap();

    // From here on, only BetterOffice code reads the two packages.
    let b = ooxml_opc::unzip_parts(&before).unwrap();
    let a = ooxml_opc::unzip_parts(&after).unwrap();
    let before_parts: BTreeMap<&str, &Vec<u8>> = b.iter().map(|(n, d)| (n.as_str(), d)).collect();
    let after_parts: BTreeMap<&str, &Vec<u8>> = a.iter().map(|(n, d)| (n.as_str(), d)).collect();

    // 1. Part by part: bytes, and for XML parts their structural fingerprint.
    let limits = XmlLimits::default();
    let fingerprint = |name: &str, bytes: &[u8]| {
        ooxml_fidelity::is_xml_part(name)
            .then(|| structural_fingerprint(&parse_part(bytes, name, &limits).unwrap()))
    };
    let mut names: Vec<&str> = before_parts.keys().chain(after_parts.keys()).copied().collect();
    names.sort_unstable();
    names.dedup();
    let mut rows = Vec::new();
    let mut changed = Vec::new();
    for name in &names {
        let (x, y) = (before_parts.get(name), after_parts.get(name));
        let bytes = match (x, y) {
            (Some(x), Some(y)) if x == y => "identical",
            (Some(_), Some(_)) => "changed",
            (None, Some(_)) => "added",
            (Some(_), None) => "removed",
            (None, None) => unreachable!(),
        };
        let tree = match (x, y) {
            (Some(x), Some(y)) => match (fingerprint(name, x), fingerprint(name, y)) {
                (Some(p), Some(q)) if p == q => "same tree",
                (Some(_), Some(_)) => "tree differs",
                _ => "not XML",
            },
            _ => "-",
        };
        if bytes != "identical" {
            changed.push((*name, bytes));
        }
        rows.push(vec![
            (*name).to_string(),
            x.map_or("-".into(), |d| d.len().to_string()),
            y.map_or("-".into(), |d| d.len().to_string()),
            bytes.into(),
            tree.into(),
        ]);
    }
    print_table(
        "5. Our patch, part by part (read by ooxml-opc, fingerprinted by ooxml-fidelity)",
        &["part", "bytes before", "bytes after", "bytes", "structural fingerprint"],
        &rows,
    );
    assert_eq!(
        changed,
        [
            ("[Content_Types].xml", "changed"),
            ("_rels/.rels", "changed"),
            ("docProps/core.xml", "added"),
            ("word/document.xml", "changed"),
        ],
        "the parts our patcher may touch for these two operations, and no other"
    );
    // The parts the engine does not model came through byte for byte.
    for untouched in ["word/styles.xml", "word/media/image1.png", "customXml/item1.xml", "word/embeddings/blob.bin", "word/_rels/document.xml.rels"] {
        assert_eq!(before_parts[untouched], after_parts[untouched], "{untouched}");
    }

    // 2. The token diff of the main document part: one start tag.
    let text = |parts: &BTreeMap<&str, &Vec<u8>>, name: &str| String::from_utf8(parts[name].to_vec()).unwrap();
    let (old, new) = (tokens(&text(&before_parts, "word/document.xml")), tokens(&text(&after_parts, "word/document.xml")));
    let diff = diff_tokens(&old, &new, DiffLimits::new(100_000, 4_000_000, LimitFallback::Error)).unwrap();
    let mut removed = Vec::new();
    let mut inserted = Vec::new();
    for hunk in &diff.hunks {
        match hunk.kind {
            DiffKind::Delete => removed.extend(old[hunk.old.clone()].iter().cloned()),
            DiffKind::Insert => inserted.extend(new[hunk.new.clone()].iter().cloned()),
            DiffKind::Equal => {},
        }
    }
    println!("\n== 5. ooxml-diff over the tokens of word/document.xml ({} tokens before, {} after, coarsened: {})", old.len(), new.len(), diff.coarsened);
    println!("   removed : {removed:?}");
    println!("   inserted: {inserted:?}");
    assert!(!diff.coarsened);
    assert_eq!(removed, [r#"<wp:docPr id="2" name="Picture 2"/>"#]);
    assert_eq!(inserted, [format!(r#"<wp:docPr id="2" name="Picture 2" descr="{ALT}"/>"#)]);

    // 3. The element census: nothing was lost; what was gained is the new part.
    let (census_before, census_after) = (element_census(&b).unwrap(), element_census(&a).unwrap());
    let lost = losses(&census_before, &census_after);
    let gained: Vec<String> = losses(&census_after, &census_before)
        .into_iter()
        .map(|l| format!("{}:{} {} -> {}", l.namespace, l.local, l.after, l.before))
        .collect();
    println!("\n== 5. ooxml-fidelity element census");
    println!("   elements lost  : {lost:?}");
    for g in &gained {
        println!("   elements gained: {g}");
    }
    assert!(lost.is_empty(), "{lost:?}");
    assert_eq!(
        gained,
        [
            "http://purl.org/dc/elements/1.1/:title 0 -> 1",
            "http://schemas.openxmlformats.org/package/2006/content-types:Override 2 -> 3",
            "http://schemas.openxmlformats.org/package/2006/metadata/core-properties:coreProperties 0 -> 1",
            "http://schemas.openxmlformats.org/package/2006/relationships:Relationship 4 -> 5",
        ]
    );

    // 4. The semantic digest and the round-trip findings. Their tool is
    // written to judge a save that was meant to change nothing, so every
    // line is a change it noticed; each must be one we asked for.
    let differences = wml::diff_digests(&wml::semantic_digest(&b).unwrap(), &wml::semantic_digest(&a).unwrap());
    let findings = roundtrip_findings(&b, &a).unwrap();
    print_table(
        "5. ooxml-fidelity semantic digest: every difference it reports",
        &["path", "before", "after"],
        &differences
            .iter()
            .map(|d| vec![d.path.clone(), d.before.clone(), d.after.clone()])
            .collect::<Vec<_>>(),
    );
    println!("\n== 5. ooxml-fidelity roundtrip_findings (all of them)");
    for f in &findings {
        println!("   {f}");
    }
    let paths: Vec<&str> = differences.iter().map(|d| d.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "[Content_Types].xml entry",
            "_rels/.rels entry",
            "docProps/core.xml",
            "word/document.xml block[1].genericStructure",
        ],
        "one difference per intended change"
    );
    // block[1] is the second paragraph, the one holding docPr id 2; only its
    // drawing changed. Text, paragraph and run properties of every block,
    // the unknown x: markup of block[2] and the table are reported unchanged.
    assert!(differences[3].before.starts_with("w:drawing#") && differences[3].after.starts_with("w:drawing#"));
    assert!(differences[0].after.contains("/docProps/core.xml") && differences[0].before == "absent");
    assert!(differences[1].after.contains("metadata/core-properties") && differences[1].before == "absent");
    let kinds: Vec<&str> = findings.iter().map(|f| f.split(':').next().unwrap()).collect();
    assert_eq!(
        kinds,
        ["fingerprint differs", "part added", "digest", "digest", "digest", "digest"],
        "{findings:#?}"
    );
    assert_eq!(findings[0], "fingerprint differs: word/document.xml");
    assert_eq!(findings[1], "part added: docProps/core.xml");
    assert!(
        !findings.iter().any(|f| f.starts_with("part dropped")
            || f.starts_with("census loss")
            || f.starts_with("unmodelled part rewritten")
            || f.starts_with("bytes differ")
            || f.starts_with("unparseable part")),
        "{findings:#?}"
    );

    // 5. And the new values are there, read by their parser.
    let reopened = docx_parse::parse_docx_s9_wire(&after, docx_parse::S9ParseOptions::default()).unwrap();
    let wire = serde_json::to_value(&reopened.document.package.document.content).unwrap();
    let alts: Vec<_> = (0..2).map(|p| wire[p]["content"][1]["content"][0]["image"]["alt"].clone()).collect();
    println!("\n== 5. BetterOffice docx-parse reading the patched file: alt of picture 1 = {}, picture 2 = {}", alts[0], alts[1]);
    assert_eq!(alts, [serde_json::Value::Null, json!(ALT)], "one placement changed, the other untouched");
    let core = text(&after_parts, "docProps/core.xml");
    assert!(core.contains(&format!("<dc:title>{TITLE}</dc:title>")), "{core}");
}
