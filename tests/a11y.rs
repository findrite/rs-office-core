// SPDX-License-Identifier: MIT OR Apache-2.0
//! The accessibility workflow against small synthetic packages: source
//! mapping of repeated content, native patches that survive a save, what a
//! save leaves untouched, and the revision rules.
#![cfg(feature = "a11y")]

use std::io::{Cursor, Write};

use office_oxide::a11y::{
    ChangeSet, Code, LayoutEvidence, LayoutFragment, MappingStatus, NodeKind, Operation, Outcome,
    Package, Session, model::SCHEMA_VERSION,
};
use serde_json::{Value, json};

const CT_HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="bin" ContentType="application/octet-stream"/>"#;
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 1, 2, 3, 0xff, 0xfe,
];

fn zip(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut w = zip::write::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in parts {
        w.start_file(*name, options).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn rels(entries: &[(&str, &str, &str)]) -> Vec<u8> {
    let body: String = entries
        .iter()
        .map(|(id, kind, target)| {
            format!(r#"<Relationship Id="{id}" Type="{OFFICE_REL}/{kind}" Target="{target}"/>"#)
        })
        .collect();
    format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}">{body}</Relationships>"#).into_bytes()
}

fn picture(doc_pr_id: u32, name: &str) -> String {
    format!(
        r#"<w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><wp:docPr id="{doc_pr_id}" name="{name}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="{name}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId2"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    )
}

/// A document with repeated text, one image placed four times (twice under
/// the same `docPr` id), mixed run formatting, a table, markup this crate
/// does not model, and parts it does not read.
fn docx(heading_style: bool) -> Vec<u8> {
    let body = format!(
        r#"<w:p><w:r><w:t>Repeated line</w:t></w:r>{p1}</w:p><w:p><w:r><w:t>Repeated line</w:t></w:r>{p2}</w:p><w:p x:keep="yes"><w:r><w:rPr><w:b/><w:sz w:val="36"/></w:rPr><w:t>Budget overview</w:t></w:r><x:unknown mode="1"><x:inner>kept</x:inner></x:unknown></w:p><w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Hello </w:t></w:r><w:r><w:rPr><w:i/><w:color w:val="C00000"/></w:rPr><w:t>world</w:t></w:r></w:p><w:p>{p7}{p7b}</w:p><w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tr><w:tc><w:p><w:r><w:t>Name</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Total</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:sectPr/>"#,
        p1 = picture(1, "Picture 1"),
        p2 = picture(2, "Picture 2"),
        p7 = picture(7, "Twin"),
        p7b = picture(7, "Twin"),
    );
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="{OFFICE_REL}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:x="urn:example:extension"><w:body>{body}</w:body></w:document>"#
    );
    let heading = if heading_style {
        r#"<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:color w:val="2F5496"/><w:sz w:val="26"/></w:rPr></w:style>"#
    } else {
        ""
    };
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>{heading}</w:styles>"#
    );
    zip(&[
        (
            "[Content_Types].xml",
            format!(r#"{CT_HEAD}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#).into_bytes(),
        ),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "word/document.xml")])),
        ("word/document.xml", document.into_bytes()),
        ("word/_rels/document.xml.rels", rels(&[("rId1", "styles", "styles.xml"), ("rId2", "image", "media/image1.png"), ("rId3", "customXml", "../customXml/item1.xml")])),
        ("word/styles.xml", styles.into_bytes()),
        ("word/media/image1.png", PNG.to_vec()),
        ("customXml/item1.xml", br#"<?xml version="1.0"?><root xmlns="urn:example:data"><!-- not read --><v a='1'>x</v></root>"#.to_vec()),
        ("word/embeddings/blob.bin", vec![0, 159, 146, 150, 255, 0, 13, 10]),
    ])
}

fn sp(id: u32, name: &str, x: i64, y: i64, text: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="2000000" cy="1000000"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="en-US" b="1"/><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"#
    )
}

/// One slide: an empty title placeholder, two text boxes that overlap and
/// say the same thing, one that stands clear, and a group holding a picture.
fn pptx() -> Vec<u8> {
    let tree = format!(
        r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Title 1"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="9000000" cy="900000"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/><a:p><a:endParaRPr lang="en-GB"/></a:p></p:txBody></p:sp>{a}{b}{c}<p:grpSp><p:nvGrpSpPr><p:cNvPr id="6" name="Group 5"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="1000000" y="5000000"/><a:ext cx="2000000" cy="1000000"/><a:chOff x="0" y="0"/><a:chExt cx="4000000" cy="2000000"/></a:xfrm></p:grpSpPr><p:pic><p:nvPicPr><p:cNvPr id="7" name="Picture 6"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId2"/></p:blipFill><p:spPr><a:xfrm><a:off x="2000000" y="1000000"/><a:ext cx="2000000" cy="1000000"/></a:xfrm></p:spPr></p:pic></p:grpSp>"#,
        a = sp(3, "Box A", 1_000_000, 2_000_000, "Same words"),
        b = sp(4, "Box B", 2_000_000, 2_500_000, "Same words"),
        c = sp(5, "Box C", 6_000_000, 4_000_000, "Apart"),
    );
    let slide = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="{OFFICE_REL}"><p:cSld><p:spTree>{tree}</p:spTree></p:cSld></p:sld>"#
    );
    let presentation = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="{OFFICE_REL}"><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/></p:presentation>"#
    );
    zip(&[
        (
            "[Content_Types].xml",
            format!(r#"{CT_HEAD}<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/></Types>"#).into_bytes(),
        ),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "ppt/presentation.xml")])),
        ("ppt/presentation.xml", presentation.into_bytes()),
        ("ppt/_rels/presentation.xml.rels", rels(&[("rId1", "slide", "slides/slide1.xml")])),
        ("ppt/slides/slide1.xml", slide.into_bytes()),
        ("ppt/slides/_rels/slide1.xml.rels", rels(&[("rId2", "image", "../media/image1.png")])),
        ("ppt/media/image1.png", PNG.to_vec()),
    ])
}

/// Two sheets: shared strings used twice, a number, formulas with cached
/// results that refer across sheets, a merge, a defined name and a picture.
fn xlsx() -> Vec<u8> {
    let ns = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let workbook = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="{ns}" xmlns:r="{OFFICE_REL}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/><sheet name="Data" sheetId="2" r:id="rId2"/></sheets><definedNames><definedName name="Total">Sheet1!$A$3</definedName></definedNames></workbook>"#
    );
    let sheet1 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="{ns}" xmlns:r="{OFFICE_REL}"><dimension ref="A1:C3"/><sheetData><row r="1"><c r="A1" t="s" s="0"><v>0</v></c><c r="B1" t="s"><v>0</v></c></row><row r="2"><c r="A2"><v>5</v></c><c r="B2" t="s"><v>1</v></c></row><row r="3"><c r="A3"><f>Data!A1+A2</f><v>12</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="B2:C2"/></mergeCells><drawing r:id="rId1"/></worksheet>"#
    );
    let sheet2 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="{ns}"><sheetData><row r="1"><c r="A1"><v>7</v></c><c r="B1"><f>Sheet1!A2*2</f><v>10</v></c><c r="C1"><f>'Sheet1'!A2&amp;"Sheet1!A2"</f><v>5Sheet1!A2</v></c></row></sheetData></worksheet>"#
    );
    let strings = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="{ns}" count="3" uniqueCount="2"><si><t>Name</t></si><si><t>Merged label</t></si></sst>"#
    );
    let drawing = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="{OFFICE_REL}"><xdr:twoCellAnchor><xdr:from><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>6</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="Picture 1"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/></xdr:blipFill><xdr:spPr/></xdr:pic><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#
    );
    let ws = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
    zip(&[
        (
            "[Content_Types].xml",
            format!(r#"{CT_HEAD}<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ws}"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="{ws}"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/><Override PartName="/xl/drawings/drawing1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/></Types>"#).into_bytes(),
        ),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "xl/workbook.xml")])),
        ("xl/workbook.xml", workbook.into_bytes()),
        ("xl/_rels/workbook.xml.rels", rels(&[("rId1", "worksheet", "worksheets/sheet1.xml"), ("rId2", "worksheet", "worksheets/sheet2.xml"), ("rId3", "sharedStrings", "sharedStrings.xml")])),
        ("xl/worksheets/sheet1.xml", sheet1.into_bytes()),
        ("xl/worksheets/_rels/sheet1.xml.rels", rels(&[("rId1", "drawing", "../drawings/drawing1.xml")])),
        ("xl/worksheets/sheet2.xml", sheet2.into_bytes()),
        ("xl/sharedStrings.xml", strings.into_bytes()),
        ("xl/drawings/drawing1.xml", drawing.into_bytes()),
        ("xl/drawings/_rels/drawing1.xml.rels", rels(&[("rId1", "image", "../media/image1.png")])),
        ("xl/media/image1.png", PNG.to_vec()),
    ])
}

fn op(kind: &str, target: Option<&str>, value: Value) -> Operation {
    Operation::new(kind, target, None, value)
}

fn apply(session: &mut Session, operations: Vec<Operation>) -> office_oxide::a11y::PatchResult {
    let set = session.change_set(operations);
    session.apply(&set).expect("the change set is admissible")
}

fn part(bytes: &[u8], name: &str) -> String {
    String::from_utf8(Package::read(bytes).unwrap().get(name).unwrap().to_vec()).unwrap()
}

fn ids(session: &Session, kind: NodeKind) -> Vec<String> {
    session
        .snapshot()
        .nodes
        .iter()
        .filter(|n| n.kind == kind)
        .map(|n| n.id.clone())
        .collect()
}

fn evidence(session: &Session, fragments: Vec<LayoutFragment>) -> LayoutEvidence {
    LayoutEvidence {
        schema_version: SCHEMA_VERSION,
        renderer: "test".into(),
        document_id: session.document_id().into(),
        revision: session.revision(),
        package_hash: session.package_hash().into(),
        layout_revision: 1,
        context: json!({"kind": "page", "index": 0}),
        units: "css-px".into(),
        origin: "top-left".into(),
        text_offset_encoding: "utf16".into(),
        geometry_complete: true,
        missing_fonts: vec![],
        fragments,
    }
}

fn fragment(key: Value, text: Option<&str>) -> LayoutFragment {
    LayoutFragment {
        key,
        rects: vec![[0.0, 0.0, 10.0, 10.0]],
        pages: vec![],
        rotation_deg: None,
        text_range: None,
        text: text.map(str::to_string),
    }
}

#[test]
fn repeated_text_and_a_repeated_picture_map_by_position_not_by_content() {
    let session = Session::open(&docx(false), Some("doc")).unwrap();
    let pictures = ids(&session, NodeKind::Image);
    assert_eq!(pictures.len(), 4, "one node per placement of the same image");
    let map = session.map_layout(&evidence(
        &session,
        vec![
            fragment(json!({"type": "paragraph", "part": "/word/document.xml", "ordinal": 0}), Some("Repeated line")),
            fragment(json!({"type": "paragraph", "part": "/word/document.xml", "ordinal": 1}), Some("Repeated line")),
            fragment(json!({"type": "image", "part": "word/document.xml", "paragraphOrdinal": 1, "index": 0}), None),
            fragment(json!({"type": "image", "part": "word/document.xml", "paragraphOrdinal": 4}), None),
            fragment(json!({"type": "paragraph", "part": "word/document.xml", "ordinal": 2}), Some("Something else entirely")),
        ],
    ));
    let f = &map.fragments;
    assert_ne!(f[0].node_id, f[1].node_id, "equal text, different paragraphs");
    assert_eq!(f[1].node_id.as_deref(), Some("word/document.xml#p1"));
    assert_eq!(f[2].node_id.as_deref(), Some("word/document.xml#docPr:2"));
    assert_eq!(
        f[3].status,
        MappingStatus::Ambiguous,
        "two drawings in the paragraph and no index given"
    );
    assert_eq!(f[3].candidates.len(), 2);
    assert_eq!(
        f[4].status,
        MappingStatus::Ambiguous,
        "the text drawn is not the text at that position"
    );
    assert!(f[4].node_id.is_none());
}

#[test]
fn alternative_text_reaches_one_placement_and_survives_reopening() {
    let mut session = Session::open(&docx(false), Some("doc")).unwrap();
    let text = "Revenue rises from Q1 to Q4: \"up\" & <steady>\nsecond line";
    let result = apply(
        &mut session,
        vec![op(
            "set_alt_text",
            Some("word/document.xml#docPr:2"),
            json!({"description": text}),
        )],
    );
    assert!(result.committed);
    assert_eq!(result.operations[0].verified, Some(true));
    assert_eq!(result.changed_parts, vec!["word/document.xml"]);

    let saved = session.bytes().unwrap();
    let reopened = Session::open(&saved, Some("doc")).unwrap();
    let alt = |id: &str| {
        reopened
            .snapshot()
            .node(id)
            .unwrap()
            .semantics
            .alt_text
            .clone()
    };
    assert_eq!(alt("word/document.xml#docPr:2").as_deref(), Some(text));
    assert_eq!(
        alt("word/document.xml#docPr:1"),
        None,
        "the same image placed elsewhere is untouched"
    );
    assert_eq!(reopened.package_hash(), session.package_hash());
}

#[test]
fn objects_sharing_a_native_id_are_told_apart_by_structure() {
    let mut session = Session::open(&docx(false), Some("doc")).unwrap();
    let twins: Vec<_> = session
        .snapshot()
        .nodes
        .iter()
        .filter(|n| n.semantics.name.as_deref() == Some("Twin"))
        .cloned()
        .collect();
    assert_eq!(twins.len(), 2);
    assert!(
        twins.iter().all(|n| !n.source.native_id_unique),
        "id 7 is used twice, so it is not an identity"
    );
    assert_ne!(twins[0].id, twins[1].id);
    let result = apply(
        &mut session,
        vec![op(
            "set_alt_text",
            Some(&twins[1].id),
            json!({"description": "second twin"}),
        )],
    );
    assert_eq!(result.operations[0].verified, Some(true));
    let after = session.snapshot();
    assert_eq!(after.node(&twins[0].id).unwrap().semantics.alt_text, None);
    assert_eq!(
        after
            .node(&twins[1].id)
            .unwrap()
            .semantics
            .alt_text
            .as_deref(),
        Some("second twin")
    );
}

#[test]
fn a_heading_keeps_its_look_when_the_document_has_no_heading_style() {
    let mut session = Session::open(&docx(false), Some("doc")).unwrap();
    let target = "word/document.xml#p2";
    let before = part(&session.bytes().unwrap(), "word/document.xml");
    let run = r#"<w:r><w:rPr><w:b/><w:sz w:val="36"/></w:rPr><w:t>Budget overview</w:t></w:r>"#;
    assert!(before.contains(run));
    let result =
        apply(&mut session, vec![op("set_heading_level", Some(target), json!({"level": 2}))]);
    assert!(result.committed, "{:?}", result.operations);
    assert!(
        !result.operations[0].changes_rendering,
        "a bare style on a default-styled paragraph changes nothing visible"
    );
    let saved = session.bytes().unwrap();
    let document = part(&saved, "word/document.xml");
    assert!(
        document.contains(&format!(r#"<w:pPr><w:pStyle w:val="Heading2"/></w:pPr>{run}"#)),
        "{document}"
    );
    let styles = part(&saved, "word/styles.xml");
    let added = &styles[styles.find(r#"w:styleId="Heading2""#).unwrap()..];
    assert!(
        added.contains(r#"<w:name w:val="heading 2"/>"#)
            && added.contains(r#"<w:outlineLvl w:val="1"/>"#)
    );
    assert!(!added.contains("<w:rPr>"), "the added style carries no run formatting");
    let node = Session::open(&saved, None)
        .unwrap()
        .snapshot()
        .node(target)
        .unwrap()
        .clone();
    assert_eq!(
        (node.semantics.role.as_deref(), node.semantics.level),
        (Some("heading"), Some(2))
    );
}

#[test]
fn a_heading_that_takes_an_existing_style_says_it_changes_the_look() {
    let mut session = Session::open(&docx(true), Some("doc")).unwrap();
    let styled = apply(
        &mut session,
        vec![op(
            "set_heading_level",
            Some("word/document.xml#p2"),
            json!({"level": 2}),
        )],
    );
    assert!(styled.operations[0].changes_rendering);
    assert!(styled.invalidation.layout);
    let outline = apply(
        &mut session,
        vec![op(
            "set_heading_level",
            Some("word/document.xml#p3"),
            json!({"level": 3, "mode": "outline"}),
        )],
    );
    assert!(
        !outline.operations[0].changes_rendering,
        "an outline level alone never changes appearance"
    );
    let node = session.snapshot().node("word/document.xml#p3").unwrap();
    assert_eq!(
        (node.semantics.level, node.semantics.level_source.as_deref()),
        (Some(3), Some("outlineLevel"))
    );
}

#[test]
fn a_save_leaves_other_parts_and_unknown_markup_exactly_as_they_were() {
    let original = docx(false);
    let mut session = Session::open(&original, Some("doc")).unwrap();
    apply(
        &mut session,
        vec![
            op("set_alt_text", Some("word/document.xml#docPr:1"), json!({"description": "x"})),
            op("set_table_header_row", Some("word/document.xml#tbl0"), json!({"header": true})),
        ],
    );
    let saved = session.bytes().unwrap();
    let (before, after) = (Package::read(&original).unwrap(), Package::read(&saved).unwrap());
    assert_eq!(
        before.names().collect::<Vec<_>>(),
        after.names().collect::<Vec<_>>(),
        "same entries in the same order"
    );
    for name in before.names().filter(|n| *n != "word/document.xml") {
        assert_eq!(before.get(name), after.get(name), "{name} must be byte-identical");
    }
    let document = part(&saved, "word/document.xml");
    assert!(document.contains(r#"<w:p x:keep="yes">"#));
    assert!(document.contains(r#"<x:unknown mode="1"><x:inner>kept</x:inner></x:unknown>"#));
    assert!(document.contains(r#"<w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc>"#));
    assert_eq!(after.changed_parts(&before), vec!["word/document.xml"]);
    assert!(after.validate().is_ok());
}

#[test]
fn a_text_edit_rewrites_only_what_changed_and_keeps_each_runs_formatting() {
    let mut session = Session::open(&docx(false), Some("doc")).unwrap();
    let result = apply(
        &mut session,
        vec![op(
            "set_text",
            Some("word/document.xml#p3"),
            json!({"text": "Hello brave new world"}),
        )],
    );
    assert_eq!(result.operations[0].verified, Some(true), "{:?}", result.operations);
    let document = part(&session.bytes().unwrap(), "word/document.xml");
    assert!(document.contains(r#"<w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Hello brave new </w:t></w:r><w:r><w:rPr><w:i/><w:color w:val="C00000"/></w:rPr><w:t>world</w:t></w:r>"#), "{document}");
    let refused = apply(
        &mut session,
        vec![op(
            "set_text",
            Some("word/document.xml#p3"),
            json!({"text": "Hello\nworld"}),
        )],
    );
    assert!(!refused.committed);
    assert_eq!(
        refused.operations[0].code,
        Some(Code::OperationBlocked),
        "a paragraph break cannot be typed into a paragraph"
    );
    let with_picture = apply(
        &mut session,
        vec![op(
            "set_text",
            Some("word/document.xml#p0"),
            json!({"text": "x"}),
        )],
    );
    assert_eq!(
        with_picture.operations[0].code,
        Some(Code::OperationUnsupported),
        "a paragraph holding a drawing is not edited"
    );
}

#[test]
fn a_change_set_made_before_an_edit_is_refused_after_it() {
    let mut session = Session::open(&docx(false), Some("doc")).unwrap();
    let stale: ChangeSet = session.change_set(vec![op(
        "set_alt_text",
        Some("word/document.xml#docPr:1"),
        json!({"description": "late"}),
    )]);
    apply(
        &mut session,
        vec![op(
            "set_text",
            Some("word/document.xml#p3"),
            json!({"text": "Hello there world"}),
        )],
    );
    let err = session.apply(&stale).unwrap_err();
    assert_eq!(err.code, Code::RevisionStale);
    assert_eq!(session.revision(), 1, "nothing was committed");
    let mut other = stale.clone();
    other.document_id = "another".into();
    assert_eq!(session.apply(&other).unwrap_err().code, Code::DocumentMismatch);
    let mut fresh = session.change_set(vec![op(
        "set_alt_text",
        Some("word/document.xml#docPr:1"),
        json!({"description": "late"}),
    )]);
    fresh.operations[0].expected = Some(json!({"altText": "something else"}));
    let result = session.apply(&fresh).unwrap();
    assert_eq!(
        result.operations[0].code,
        Some(Code::PreconditionFailed),
        "the file no longer holds what the request expected"
    );
}

#[test]
fn an_atomic_change_set_commits_nothing_when_one_operation_is_refused() {
    let mut session = Session::open(&docx(false), Some("doc")).unwrap();
    let result = apply(
        &mut session,
        vec![
            op("set_alt_text", Some("word/document.xml#docPr:1"), json!({"description": "ok"})),
            op("set_alt_text", Some("no-such-node"), json!({"description": "x"})),
            op("make_it_accessible", None, json!({})),
        ],
    );
    assert!(!result.committed);
    assert_eq!(
        result
            .operations
            .iter()
            .map(|o| o.status.as_str())
            .collect::<Vec<_>>(),
        ["not_committed", "rejected", "not_committed"]
    );
    assert_eq!(result.operations[1].code, Some(Code::TargetNotFound));
    assert_eq!(
        (session.revision(), session.bytes().unwrap()),
        (0, docx(false)),
        "revision zero is still the uploaded bytes"
    );
}

#[test]
fn undo_puts_back_one_change_and_refuses_to_overwrite_a_later_one() {
    let mut session = Session::open(&docx(false), Some("doc")).unwrap();
    let original_hash = session.package_hash().to_string();
    apply(
        &mut session,
        vec![op(
            "set_alt_text",
            Some("word/document.xml#docPr:1"),
            json!({"description": "first"}),
        )],
    );
    apply(
        &mut session,
        vec![op(
            "set_alt_text",
            Some("word/document.xml#docPr:2"),
            json!({"description": "other target"}),
        )],
    );
    apply(
        &mut session,
        vec![op(
            "set_alt_text",
            Some("word/document.xml#docPr:1"),
            json!({"description": "second"}),
        )],
    );

    assert_eq!(
        session.undo_entry(1).unwrap_err().code,
        Code::UndoBlocked,
        "the same picture was changed again later"
    );
    session
        .undo_entry(2)
        .expect("a change to another target can be undone on its own");
    let alt = |s: &Session, id: &str| s.snapshot().node(id).unwrap().semantics.alt_text.clone();
    assert_eq!(alt(&session, "word/document.xml#docPr:2"), None);
    assert_eq!(alt(&session, "word/document.xml#docPr:1").as_deref(), Some("second"));

    session.undo().unwrap();
    assert_eq!(alt(&session, "word/document.xml#docPr:1").as_deref(), Some("first"));
    session.redo().unwrap();
    assert_eq!(alt(&session, "word/document.xml#docPr:1").as_deref(), Some("second"));
    session.undo().unwrap();
    session.undo().unwrap();
    assert_eq!(
        session.package_hash(),
        original_hash,
        "every change undone leaves the original content"
    );
    assert_eq!(session.original_bytes(), docx(false).as_slice());
}

#[test]
fn a_reorder_that_restacks_overlapping_shapes_is_refused_until_allowed() {
    let mut session = Session::open(&pptx(), Some("deck")).unwrap();
    let slide = "ppt/slides/slide1.xml";
    let id = |n: u32| format!("{slide}#sp:{n}");
    let order = |s: &Session| s.snapshot().node(slide).unwrap().props["readingOrder"].clone();
    assert_eq!(order(&session), json!([id(2), id(3), id(4), id(5), id(6)]));

    let swap_overlapping = json!({"order": [id(2), id(4), id(3), id(5), id(6)]});
    let refused = apply(
        &mut session,
        vec![op(
            "set_reading_order",
            Some(slide),
            swap_overlapping.clone(),
        )],
    );
    assert_eq!(
        refused.operations[0].code,
        Some(Code::OperationBlocked),
        "Box A and Box B overlap"
    );
    assert!(!refused.committed);

    let move_clear = apply(
        &mut session,
        vec![op(
            "set_reading_order",
            Some(slide),
            json!({"order": [id(2), id(5), id(3), id(4), id(6)]}),
        )],
    );
    assert!(move_clear.committed, "{:?}", move_clear.operations);
    assert_eq!(move_clear.operations[0].verified, Some(true));
    assert!(!move_clear.operations[0].changes_rendering, "no overlapping pair changed order");
    let xml = part(&session.bytes().unwrap(), slide);
    let at = |name: &str| xml.find(&format!(r#"name="{name}""#)).unwrap();
    assert!(
        at("Title 1") < at("Box C")
            && at("Box C") < at("Box A")
            && at("Box A") < at("Box B")
            && at("Box B") < at("Group 5")
    );

    let mut allowed = swap_overlapping;
    allowed["order"] = json!([id(2), id(5), id(4), id(3), id(6)]);
    allowed["allowStackingChange"] = json!(true);
    let forced = apply(&mut session, vec![op("set_reading_order", Some(slide), allowed)]);
    assert!(
        forced.committed && forced.operations[0].changes_rendering,
        "the result says the stacking changed"
    );
}

#[test]
fn a_grouped_picture_keeps_its_group_and_is_addressed_on_its_own() {
    let mut session = Session::open(&pptx(), Some("deck")).unwrap();
    let picture = session
        .snapshot()
        .node("ppt/slides/slide1.xml#sp:7")
        .unwrap()
        .clone();
    assert_eq!(
        picture.parent.as_deref(),
        Some("ppt/slides/slide1.xml#sp:6"),
        "the group is a node, not flattened away"
    );
    assert_eq!(picture.context.shape_path.as_deref(), Some("4.0"));
    assert_eq!(
        picture.context.frame_emu,
        Some([2_000_000, 5_500_000, 1_000_000, 500_000]),
        "child space mapped through the group"
    );

    let map = session.map_layout(&evidence(
        &session,
        vec![
            fragment(json!({"type": "shape", "slide": 0, "objectId": 7, "path": "4.0"}), None),
            fragment(json!({"type": "shape", "slide": 0, "objectId": 3}), Some("Same words")),
            fragment(json!({"type": "shape", "slide": 0, "objectId": 4}), Some("Same words")),
            fragment(json!({"type": "shape", "slide": 0, "objectId": 99}), None),
        ],
    ));
    assert_eq!(map.fragments[0].node_id.as_deref(), Some(picture.id.as_str()));
    assert_ne!(
        map.fragments[1].node_id, map.fragments[2].node_id,
        "two boxes with the same words are two targets"
    );
    assert_eq!(map.fragments[3].status, MappingStatus::Unmapped);

    apply(
        &mut session,
        vec![op(
            "set_decorative",
            Some(&picture.id),
            json!({"decorative": true}),
        )],
    );
    let xml = part(&session.bytes().unwrap(), "ppt/slides/slide1.xml");
    assert!(xml.contains(r#"<p:cNvPr id="7" name="Picture 6"><a:extLst><a:ext uri="{C183D7F6-B498-43B3-948B-1728B52AA6E4}"><adec:decorative xmlns:adec="http://schemas.microsoft.com/office/drawing/2017/decorative" val="1"/></a:ext></a:extLst></p:cNvPr>"#), "{xml}");
    let described = apply(
        &mut session,
        vec![op(
            "set_alt_text",
            Some(&picture.id),
            json!({"description": "A chart"}),
        )],
    );
    assert_eq!(described.operations[0].verified, Some(true));
    let node = session.snapshot().node(&picture.id).unwrap();
    assert_eq!(
        (node.semantics.alt_text.as_deref(), node.semantics.decorative),
        (Some("A chart"), None),
        "describing an object clears its decorative mark"
    );
}

#[test]
fn an_empty_title_placeholder_is_filled_and_the_title_rule_then_passes() {
    let mut session = Session::open(&pptx(), Some("deck")).unwrap();
    let before = session.check();
    let finding = before
        .findings
        .iter()
        .find(|f| f.rule_id == "pptx.slide.title")
        .unwrap();
    assert_eq!(finding.outcome, Outcome::Fail);
    let mut fix = finding.fix.operations[0].clone();
    fix.value = json!({"text": "Quarterly results"});
    let result = apply(&mut session, vec![fix]);
    assert_eq!(result.operations[0].verified, Some(true), "{:?}", result.operations);
    let xml = part(&session.bytes().unwrap(), "ppt/slides/slide1.xml");
    assert!(xml.contains(r#"<a:p><a:r><a:rPr lang="en-GB"/><a:t>Quarterly results</a:t></a:r><a:endParaRPr lang="en-GB"/></a:p>"#), "{xml}");
    let after = session.verify_against(&before);
    let title = after
        .findings
        .iter()
        .find(|f| f.rule_id == "pptx.slide.title")
        .unwrap();
    assert_eq!(
        (title.outcome, format!("{:?}", title.verification)),
        (Outcome::Pass, "VerifiedFixed".to_string())
    );
    let shape_named_title = session
        .snapshot()
        .nodes
        .iter()
        .filter(|n| n.semantics.role.as_deref() == Some("slideTitle"))
        .count();
    assert_eq!(
        shape_named_title, 1,
        "only the placeholder is a title; a shape's name never makes it one"
    );
}

#[test]
fn a_formula_cell_refuses_a_value_and_a_shared_string_edit_touches_one_cell() {
    let mut session = Session::open(&xlsx(), Some("book")).unwrap();
    let sheet = "xl/worksheets/sheet1.xml";
    let formula = session
        .snapshot()
        .node(&format!("{sheet}#A3"))
        .unwrap()
        .clone();
    assert_eq!(
        (formula.props["formula"].as_str(), formula.props["cachedValue"].as_str()),
        (Some("Data!A1+A2"), Some("12"))
    );
    let refused =
        apply(&mut session, vec![op("set_text", Some(&formula.id), json!({"text": "12"}))]);
    assert_eq!(refused.operations[0].code, Some(Code::OperationUnsupported));
    assert!(
        refused.operations[0]
            .reason
            .as_deref()
            .unwrap()
            .contains("formula")
    );

    let strings_before = part(&session.bytes().unwrap(), "xl/sharedStrings.xml");
    let result = apply(
        &mut session,
        vec![op(
            "set_text",
            Some(&format!("{sheet}#A1")),
            json!({"text": "Region <North>"}),
        )],
    );
    assert_eq!(result.operations[0].verified, Some(true), "{:?}", result.operations);
    let saved = session.bytes().unwrap();
    assert_eq!(
        part(&saved, "xl/sharedStrings.xml"),
        strings_before,
        "the string B1 still uses is not altered"
    );
    let xml = part(&saved, sheet);
    assert!(xml.contains(r#"<c r="A1" t="inlineStr" s="0"><is><t>Region &lt;North&gt;</t></is></c><c r="B1" t="s"><v>0</v></c>"#), "{xml}");
    assert!(
        xml.contains("<c r=\"A3\"><f>Data!A1+A2</f><v>12</v></c>"),
        "the formula and its cached value are untouched"
    );
    assert!(
        part(&saved, "xl/workbook.xml").contains(r#"<calcPr fullCalcOnLoad="1"/>"#),
        "dependent results are recalculated on open"
    );
    let reopened = Session::open(&saved, None).unwrap();
    assert_eq!(
        reopened
            .snapshot()
            .node(&format!("{sheet}#B1"))
            .unwrap()
            .text
            .as_deref(),
        Some("Name")
    );
    assert_eq!(reopened.cell(0, "A1").unwrap().text.as_deref(), Some("Region <North>"));
}

#[test]
fn renaming_a_sheet_rewrites_references_to_it_and_nothing_else() {
    let mut session = Session::open(&xlsx(), Some("book")).unwrap();
    let report = session.check();
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.rule_id == "xlsx.sheet.name"
                && f.outcome == Outcome::Fail
                && f.target.as_deref() == Some("xl/worksheets/sheet1.xml"))
    );
    let taken = apply(
        &mut session,
        vec![op(
            "rename_sheet",
            Some("xl/worksheets/sheet1.xml"),
            json!({"name": "data"}),
        )],
    );
    assert_eq!(
        taken.operations[0].code,
        Some(Code::InvalidArgument),
        "names are unique without regard to case"
    );
    let result = apply(
        &mut session,
        vec![op(
            "rename_sheet",
            Some("xl/worksheets/sheet1.xml"),
            json!({"name": "Q1 Sales"}),
        )],
    );
    assert_eq!(result.operations[0].verified, Some(true), "{:?}", result.operations);
    let saved = session.bytes().unwrap();
    let workbook = part(&saved, "xl/workbook.xml");
    assert!(workbook.contains(r#"<sheet name="Q1 Sales" sheetId="1" r:id="rId1"/>"#));
    assert!(workbook.contains("<definedName name=\"Total\">'Q1 Sales'!$A$3</definedName>"));
    let data = part(&saved, "xl/worksheets/sheet2.xml");
    assert!(data.contains("<f>'Q1 Sales'!A2*2</f><v>10</v>"), "{data}");
    assert!(
        data.contains(r#"<f>'Q1 Sales'!A2&amp;"Sheet1!A2"</f>"#),
        "text inside a string literal is not a reference"
    );
    assert_eq!(
        part(&saved, "xl/worksheets/sheet1.xml"),
        part(&xlsx(), "xl/worksheets/sheet1.xml"),
        "the renamed sheet's own part does not mention its name"
    );
    let after = session.verify_against(&report);
    assert!(after.findings.iter().any(|f| f.rule_id == "xlsx.sheet.name"
        && f.outcome == Outcome::Pass
        && format!("{:?}", f.verification) == "VerifiedFixed"));
}

#[test]
fn merged_cells_and_sheet_drawings_are_found_mapped_and_patched() {
    let mut session = Session::open(&xlsx(), Some("book")).unwrap();
    let snap = session.snapshot();
    let merge = snap
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::MergedRange)
        .unwrap();
    assert_eq!(merge.context.range.as_deref(), Some("B2:C2"));
    let drawing = snap
        .nodes
        .iter()
        .find(|n| n.kind == NodeKind::Image)
        .unwrap()
        .clone();
    assert_eq!(
        (drawing.context.anchor_index, drawing.context.anchor_cells),
        (Some(0), Some([4, 1, 6, 8]))
    );
    let report = session.check();
    let outcome = |rule: &str| {
        report
            .findings
            .iter()
            .filter(|f| f.rule_id == rule)
            .map(|f| f.outcome)
            .collect::<Vec<_>>()
    };
    assert!(
        outcome("xlsx.cells.merged").contains(&Outcome::NeedsReview),
        "a merge is a question for a person, never an automatic unmerge"
    );
    assert!(
        report
            .rules
            .iter()
            .find(|r| r.rule_id == "xlsx.cells.merged")
            .unwrap()
            .fix_operations
            .is_empty()
    );
    assert!(outcome("xlsx.object.alt-text").contains(&Outcome::Fail));

    let map = session.map_layout(&evidence(
        &session,
        vec![
            fragment(json!({"type": "cell", "sheet": 0, "row": 1, "col": 2}), None),
            fragment(json!({"type": "cell", "sheet": 0, "row": 0, "col": 0}), Some("Name")),
            fragment(json!({"type": "cell", "sheet": 0, "row": 0, "col": 1}), Some("Name")),
            fragment(json!({"type": "drawing", "sheet": 0, "anchorIndex": 0}), None),
            fragment(json!({"type": "cell", "sheet": 0, "row": 40, "col": 9}), None),
        ],
    ));
    let f = &map.fragments;
    assert_eq!(
        f[0].node_id.as_deref(),
        Some("xl/worksheets/sheet1.xml#B2"),
        "a cell inside a merge is the merge's first cell"
    );
    assert_eq!(
        (f[1].node_id.as_deref(), f[2].node_id.as_deref()),
        (Some("xl/worksheets/sheet1.xml#A1"), Some("xl/worksheets/sheet1.xml#B1")),
        "equal values, different cells"
    );
    assert_eq!(f[3].node_id.as_deref(), Some(drawing.id.as_str()));
    assert_eq!(f[4].status, MappingStatus::Unmapped);

    let mut stale = evidence(&session, vec![fragment(json!({"type": "sheet", "sheet": 0}), None)]);
    let result = apply(
        &mut session,
        vec![op(
            "set_alt_text",
            Some(&drawing.id),
            json!({"description": "Logo", "title": "Brand"}),
        )],
    );
    assert_eq!(result.operations[0].verified, Some(true));
    assert_eq!(result.changed_parts, vec!["xl/drawings/drawing1.xml"]);
    stale.layout_revision = 2;
    assert_eq!(
        session.map_layout(&stale).fragments[0].status,
        MappingStatus::Stale,
        "a layout of an earlier revision maps to nothing"
    );
    let unsupported = apply(
        &mut session,
        vec![op(
            "set_heading_level",
            Some("xl/worksheets/sheet1.xml#A1"),
            json!({"level": 1}),
        )],
    );
    assert_eq!(
        unsupported.operations[0].code,
        Some(Code::OperationUnsupported),
        "a workbook has no headings to set"
    );
}

#[test]
fn a_title_is_written_where_no_core_properties_part_existed() {
    let mut session = Session::open(&xlsx(), Some("book")).unwrap();
    assert_eq!(session.snapshot().metadata.title, None);
    let result =
        apply(&mut session, vec![op("set_title", None, json!({"title": "Sales & plans"}))]);
    assert_eq!(result.operations[0].verified, Some(true), "{:?}", result.operations);
    let saved = session.bytes().unwrap();
    let package = Package::read(&saved).unwrap();
    assert!(package.validate().is_ok());
    assert!(part(&saved, "docProps/core.xml").contains("<dc:title>Sales &amp; plans</dc:title>"));
    assert_eq!(
        package.content_type("docProps/core.xml").as_deref(),
        Some("application/vnd.openxmlformats-package.core-properties+xml")
    );
    session.undo().unwrap();
    assert!(!session.package().has("docProps/core.xml"), "undo removes the part it added");
    assert_eq!(
        session.package().get("[Content_Types].xml"),
        Package::read(&xlsx()).unwrap().get("[Content_Types].xml")
    );
}

#[test]
fn bytes_that_are_not_a_supported_package_are_errors_with_a_code() {
    assert_eq!(
        Session::open(b"not a zip at all", None).err().unwrap().code,
        Code::InvalidPackage
    );
    assert_eq!(
        Session::open(&zip(&[("hello.txt", b"hi".to_vec())]), None)
            .err()
            .unwrap()
            .code,
        Code::InvalidPackage
    );
    let odd = zip(&[
        ("[Content_Types].xml", format!("{CT_HEAD}</Types>").into_bytes()),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "main.xml")])),
        ("main.xml", b"<a/>".to_vec()),
    ]);
    assert_eq!(Session::open(&odd, None).err().unwrap().code, Code::UnsupportedFormat);
    let broken = zip(&[
        ("[Content_Types].xml", format!(r#"{CT_HEAD}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#).into_bytes()),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "word/document.xml")])),
        ("word/document.xml", b"<w:document xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'><w:body><w:p></w:body>".to_vec()),
    ]);
    let session = Session::open(&broken, None)
        .expect("an unreadable part is a coverage gap, not a failure to open");
    assert!(
        session
            .snapshot()
            .coverage
            .iter()
            .any(|g| g.area == "unreadable-part")
    );
}

#[test]
fn every_rule_names_its_wcag_criterion_and_its_pdfua_requirement_where_one_exists() {
    use office_oxide::a11y::check::{PDFUA, pdfua_ref};

    for (bytes, without_pdfua) in [
        // Spacing made with empty paragraphs has no counterpart in PDF/UA.
        (docx(true), &["docx.text.blank-paragraphs"][..]),
        (pptx(), &[][..]),
        // A sheet's name and an empty sheet have no counterpart in PDF/UA.
        (xlsx(), &["xlsx.sheet.name", "xlsx.sheet.empty"][..]),
    ] {
        let report = Session::open(&bytes, None).unwrap().check();
        assert!(!report.rules.is_empty());
        for rule in &report.rules {
            assert!(
                rule.standards.iter().any(|s| s.standard == "WCAG 2.2"),
                "{} names no WCAG 2.2 criterion",
                rule.rule_id
            );
            let pdfua: Vec<_> = rule
                .standards
                .iter()
                .filter(|s| s.standard == PDFUA)
                .collect();
            if without_pdfua.contains(&rule.rule_id.as_str()) {
                assert!(pdfua.is_empty(), "{} should name no PDF/UA clause", rule.rule_id);
            } else {
                assert_eq!(pdfua.len(), 1, "{} should name one PDF/UA clause", rule.rule_id);
                assert!(pdfua[0].clause.contains("Matterhorn"));
                assert!(matches!(pdfua[0].relation.as_str(), "export" | "impact"));
            }
        }
        // A finding carries the references of its rule.
        for finding in &report.findings {
            let rule = report
                .rules
                .iter()
                .find(|r| r.rule_id == finding.rule_id)
                .unwrap();
            assert_eq!(finding.standards, rule.standards);
        }
    }
    assert_eq!(
        pdfua_ref("docx.object.alt-text").unwrap().clause,
        "7.3 Graphics · Matterhorn 13 Graphics"
    );
    assert!(pdfua_ref("xlsx.sheet.name").is_none());
}

#[test]
fn a_file_saved_by_an_editor_becomes_a_revision_that_can_be_undone() {
    let original = docx(true);
    let mut session = Session::open(&original, None).unwrap();
    let hash0 = session.package_hash().to_string();

    // The same bytes change nothing.
    let same = session.adopt(&original, 0, &hash0, None).unwrap();
    assert!(!same.committed);
    assert_eq!(session.revision(), 0);

    // An "editor" rewrites the body and adds a part of its own.
    let mut package = Package::read(&original).unwrap();
    let body = String::from_utf8(package.get("word/document.xml").unwrap().to_vec()).unwrap();
    let first_text = body
        .find("<w:t")
        .map(|at| at + body[at..].find('>').unwrap() + 1)
        .unwrap();
    let edited = format!("{}Edited in the editor. {}", &body[..first_text], &body[first_text..]);
    package
        .set("word/document.xml", edited.into_bytes())
        .unwrap();
    let saved = package.write().unwrap();

    let result = session
        .adopt(&saved, 0, &hash0, Some("Editor save"))
        .unwrap();
    assert!(result.committed);
    assert_eq!(session.revision(), 1);
    assert_eq!(result.changed_parts, vec!["word/document.xml".to_string()]);
    assert_eq!(result.operations[0].kind, "editor_save");
    assert!(part(&session.bytes().unwrap(), "word/document.xml").contains("Edited in the editor."));
    let state = session.state();
    assert_eq!(state.ledger.len(), 1);
    assert_eq!(state.ledger[0].label, "Editor save");

    // A file edited from the first state is refused now.
    let stale = session.adopt(&saved, 0, &hash0, None).unwrap_err();
    assert_eq!(stale.code, Code::RevisionStale);

    // A typed operation still works on top, and the save is undone after it is.
    let hash1 = session.package_hash().to_string();
    assert_ne!(hash1, hash0);
    session.undo().unwrap();
    assert!(
        !part(&session.bytes().unwrap(), "word/document.xml").contains("Edited in the editor.")
    );
    session.redo().unwrap();
    assert!(part(&session.bytes().unwrap(), "word/document.xml").contains("Edited in the editor."));
}

#[test]
fn an_editor_file_of_another_format_or_a_broken_one_is_refused() {
    let mut session = Session::open(&docx(true), None).unwrap();
    let hash = session.package_hash().to_string();
    assert_eq!(
        session.adopt(&pptx(), 0, &hash, None).unwrap_err().code,
        Code::UnsupportedFormat
    );
    assert_eq!(
        session
            .adopt(b"not a zip", 0, &hash, None)
            .unwrap_err()
            .code,
        Code::InvalidPackage
    );
    assert_eq!(session.revision(), 0);
}

/// A document whose lists were typed by hand: two bullets, then three
/// numbered items (one with its label split from its text and followed by a
/// tab element), with ordinary paragraphs around them.
fn docx_with_typed_lists() -> Vec<u8> {
    let p = |runs: &str| format!("<w:p>{runs}</w:p>");
    let t = |text: &str| format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#);
    let body = [
        p(&t("Shopping")),
        p(&t("• Apples")),
        p(&format!(r#"<w:pPr><w:jc w:val="left"/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">• </w:t></w:r>{}"#, t("Pears"))),
        p(&t("Steps")),
        p(&t("3. Open the file")),
        p(r#"<w:r><w:t>4.</w:t><w:tab/><w:t>Check it</w:t></w:r>"#),
        p(&t("5. Save it")),
        p(&t("Done.")),
    ]
    .concat();
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    zip(&[
        (
            "[Content_Types].xml",
            format!(r#"{CT_HEAD}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#).into_bytes(),
        ),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "word/document.xml")])),
        ("word/document.xml", document.into_bytes()),
    ])
}

#[test]
fn a_typed_list_becomes_native_numbering_and_loses_its_typed_labels() {
    let mut session = Session::open(&docx_with_typed_lists(), None).unwrap();
    let report = session.check();
    let findings: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.rule_id == "docx.list.native" && f.outcome == Outcome::NeedsReview)
        .collect();
    assert_eq!(findings.len(), 2, "one finding per typed list");
    let ops: Vec<Operation> = findings
        .iter()
        .map(|f| f.fix.operations[0].clone())
        .collect();
    assert_eq!(ops[0].value["kind"], "bullet");
    assert_eq!(ops[0].value["items"].as_array().unwrap().len(), 2);
    assert_eq!(ops[1].value["kind"], "number");
    assert_eq!(ops[1].value["items"].as_array().unwrap().len(), 3);

    let result = apply(&mut session, ops);
    assert!(result.committed, "{:?}", result.operations);
    assert!(
        result.operations.iter().all(|o| o.verified == Some(true)),
        "{:?}",
        result.operations
    );
    // The numbering part did not exist; it is added with its relationship and content type.
    for part in [
        "word/numbering.xml",
        "word/_rels/document.xml.rels",
        "[Content_Types].xml",
        "word/document.xml",
    ] {
        assert!(result.changed_parts.iter().any(|p| p == part), "{part} should have changed");
    }
    let bytes = session.bytes().unwrap();
    let numbering = part(&bytes, "word/numbering.xml");
    assert!(numbering.contains(r#"<w:numFmt w:val="bullet"/>"#));
    assert!(numbering.contains(r#"<w:numFmt w:val="decimal"/>"#));
    // The numbered list starts where the typed one did.
    assert!(numbering.contains(r#"<w:start w:val="3"/>"#));
    // Definitions come before instances.
    assert!(numbering.rfind("<w:abstractNum ").unwrap() < numbering.find("<w:num ").unwrap());
    let document = part(&bytes, "word/document.xml");
    assert_eq!(document.matches("<w:numPr>").count(), 5);
    for gone in ["• ", "3. ", "4.", "5. ", "<w:tab/>"] {
        assert!(!document.contains(gone), "the typed label {gone:?} should be gone: {document}");
    }
    for kept in [
        "Apples",
        "Pears",
        "Open the file",
        "Check it",
        "Save it",
        "Shopping",
        "Done.",
    ] {
        assert!(document.contains(kept), "{kept} should be kept");
    }
    // numPr sits where the schema puts it: before jc.
    let pears = document.find("Pears").unwrap();
    let para_start = document[..pears].rfind("<w:p>").unwrap();
    let para = &document[para_start..pears];
    assert!(para.find("<w:numPr>").unwrap() < para.find("<w:jc ").unwrap());

    // The file opens again, the items read back as two lists, and the rule passes.
    let reopened = Session::open(&bytes, None).unwrap();
    let lists: Vec<[u32; 2]> = reopened
        .snapshot()
        .nodes
        .iter()
        .filter_map(|n| n.semantics.list)
        .collect();
    assert_eq!(lists.len(), 5);
    assert_eq!(
        lists
            .iter()
            .map(|l| l[0])
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        2
    );
    assert!(
        reopened
            .check()
            .findings
            .iter()
            .all(|f| !(f.rule_id == "docx.list.native" && f.outcome == Outcome::NeedsReview))
    );

    // Undo takes all of it away again, the added part included.
    session.undo().unwrap();
    let undone = session.bytes().unwrap();
    assert!(
        Package::read(&undone)
            .unwrap()
            .get("word/numbering.xml")
            .is_none()
    );
    assert!(part(&undone, "word/document.xml").contains("• Apples"));
}

#[test]
fn a_list_is_not_made_of_headings_tables_or_existing_list_items() {
    let mut session = Session::open(&docx(true), None).unwrap();
    let paragraphs = ids(&session, NodeKind::Paragraph);
    let tables = ids(&session, NodeKind::Table);
    let refused = apply(
        &mut session,
        vec![op(
            "make_list",
            Some(&paragraphs[0]),
            json!({"items": [paragraphs[0], tables[0]], "kind": "bullet"}),
        )],
    );
    assert!(!refused.committed);
    let twice = apply(
        &mut session,
        vec![op(
            "make_list",
            Some(&paragraphs[0]),
            json!({"items": [paragraphs[0], paragraphs[0]], "kind": "bullet"}),
        )],
    );
    assert!(!twice.committed);
    let bad_kind = apply(
        &mut session,
        vec![op(
            "make_list",
            Some(&paragraphs[0]),
            json!({"items": [paragraphs[0]], "kind": "roman"}),
        )],
    );
    assert!(!bad_kind.committed);
    assert_eq!(session.revision(), 0);
}

#[test]
fn layout_regions_strengthen_and_add_suggestions_but_never_for_another_revision() {
    use office_oxide::a11y::{LayoutHints, LayoutRegion};

    let session = Session::open(&docx_with_typed_lists(), None).unwrap();
    let paragraphs = ids(&session, NodeKind::Paragraph);
    let plain = session.proposals();
    let typed: Vec<_> = plain
        .proposals
        .iter()
        .filter(|p| p.role == "list")
        .collect();
    assert_eq!(typed.len(), 2);
    assert_eq!(typed[0].operations[0].kind, "make_list");
    let before = typed[0].confidence;
    assert!(!plain.proposals.iter().any(|p| p.role == "heading"));

    let region = |label: &str, nodes: &[&str]| LayoutRegion {
        label: label.to_string(),
        score: 0.9,
        node_ids: nodes.iter().map(|s| s.to_string()).collect(),
    };
    let hints = LayoutHints {
        schema_version: SCHEMA_VERSION,
        document_id: session.document_id().to_string(),
        revision: 0,
        model: "test-layout".to_string(),
        regions: vec![
            region("Title", &[&paragraphs[0]]),
            region("List-item", &[&paragraphs[1]]),
            region("List-item", &[&paragraphs[2]]),
            // Several paragraphs in one "title" region are not a heading.
            region("Section-header", &[&paragraphs[3], &paragraphs[4]]),
            region("Table", &[&paragraphs[7]]),
        ],
    };
    let fused = session.proposals_with_layout(&hints);
    let heading = fused
        .proposals
        .iter()
        .find(|p| p.role == "heading")
        .expect("the title region suggests a heading");
    assert_eq!(heading.target, paragraphs[0]);
    assert_eq!(heading.operations[0].kind, "set_heading_level");
    assert_eq!(
        fused
            .proposals
            .iter()
            .filter(|p| p.role == "heading")
            .count(),
        1
    );
    let list = fused
        .proposals
        .iter()
        .find(|p| p.id == typed[0].id)
        .unwrap();
    assert!(list.confidence > before);
    assert!(list.evidence.iter().any(|e| e.rule == "layout.region"));
    assert_eq!(
        fused.proposals.iter().filter(|p| p.role == "list").count(),
        2,
        "the regions agree with a list already suggested; none is added"
    );
    let table = fused.proposals.iter().find(|p| p.role == "table").unwrap();
    assert!(!table.persistence.supported && table.operations.is_empty());

    let stale = session.proposals_with_layout(&LayoutHints {
        revision: 7,
        ..hints
    });
    assert_eq!(stale.proposals.len(), plain.proposals.len());
    assert!(stale.notes.iter().any(|n| n.contains("not used")));
}

#[test]
fn typed_labels_are_read_with_their_kind_start_and_length() {
    use office_oxide::a11y::check::TypedLabel::*;
    use office_oxide::a11y::check::typed_list_label;
    assert_eq!(typed_list_label("• one"), Some((Bullet, 2)));
    assert_eq!(typed_list_label("  -  two"), Some((Bullet, 5)));
    assert_eq!(
        typed_list_label("12) twelve"),
        Some((
            Decimal {
                value: 12,
                paren: true
            },
            4
        ))
    );
    assert_eq!(
        typed_list_label("b. second"),
        Some((
            LowerLetter {
                value: 2,
                paren: false
            },
            3
        ))
    );
    assert_eq!(
        typed_list_label("C)\tthird"),
        Some((
            UpperLetter {
                value: 3,
                paren: true
            },
            3
        ))
    );
    for not_a_label in [
        "",
        "Budget",
        "1999 was a year",
        "e.g. this",
        "-dash",
        "1.5 metres",
        "ab. no",
    ] {
        assert_eq!(typed_list_label(not_a_label), None, "{not_a_label:?}");
    }
}

#[test]
fn empty_paragraphs_floating_objects_and_blank_header_cells_are_reported() {
    let p = |inner: &str| format!("<w:p>{inner}</w:p>");
    let text = |t: &str| format!("<w:r><w:t>{t}</w:t></w:r>");
    let floating = r#"<w:r><w:drawing><wp:anchor><wp:docPr id="9" name="Floater"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="rId2"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"#;
    let cell = |t: &str| {
        format!("<w:tc>{}</w:tc>", p(&if t.is_empty() { String::new() } else { text(t) }))
    };
    let table = format!(
        r#"<w:tbl><w:tr><w:trPr><w:tblHeader/></w:trPr>{}{}</w:tr><w:tr>{}{}</w:tr></w:tbl>"#,
        cell("Name"),
        cell(""),
        cell("A"),
        cell("1")
    );
    let body = [
        p(&text("Start")),
        p(""),
        p(""),
        p(""),
        p(&text("After the gap")),
        p(floating),
        table,
    ]
    .concat();
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="{OFFICE_REL}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    let bytes = zip(&[
        (
            "[Content_Types].xml",
            format!(r#"{CT_HEAD}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#).into_bytes(),
        ),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "word/document.xml")])),
        ("word/document.xml", document.into_bytes()),
        ("word/_rels/document.xml.rels", rels(&[("rId2", "image", "media/image1.png")])),
        ("word/media/image1.png", PNG.to_vec()),
    ]);
    let report = Session::open(&bytes, None).unwrap().check();
    let of = |rule: &str| {
        report
            .findings
            .iter()
            .filter(|f| f.rule_id == rule && f.outcome != Outcome::Pass)
            .collect::<Vec<_>>()
    };
    let blank = of("docx.text.blank-paragraphs");
    assert_eq!(blank.len(), 1);
    assert!(blank[0].title.starts_with("3 empty"));
    assert_eq!(of("docx.object.floating").len(), 1);
    let cells = of("docx.table.header-cells");
    assert_eq!(cells.len(), 1);
    assert_eq!(cells[0].outcome, Outcome::Fail);
    assert!(cells[0].title.starts_with("1 of 2"));

    // The document used elsewhere has none of the three.
    let clean = Session::open(&docx(true), None).unwrap().check();
    for rule in [
        "docx.text.blank-paragraphs",
        "docx.object.floating",
        "docx.table.header-cells",
    ] {
        assert!(
            clean
                .findings
                .iter()
                .all(|f| f.rule_id != rule || f.outcome == Outcome::Pass),
            "{rule}"
        );
    }
}

#[test]
fn a_low_contrast_colour_is_replaced_on_the_runs_that_use_it_and_the_rule_then_passes() {
    let run = |color: &str, text: &str| {
        format!(
            r#"<w:r><w:rPr><w:color w:val="{color}" w:themeColor="accent1"/></w:rPr><w:t xml:space="preserve">{text}</w:t></w:r>"#
        )
    };
    let body = format!(
        "<w:p>{}{}{}</w:p>",
        run("BBBBBB", "Pale grey "),
        run("C00000", "dark red "),
        run("bbbbbb", "pale again")
    );
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    let bytes = zip(&[
        (
            "[Content_Types].xml",
            format!(r#"{CT_HEAD}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#).into_bytes(),
        ),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "word/document.xml")])),
        ("word/document.xml", document.into_bytes()),
    ]);
    let mut session = Session::open(&bytes, None).unwrap();
    let report = session.check();
    let finding = report
        .findings
        .iter()
        .find(|f| f.rule_id == "docx.text.contrast" && f.outcome == Outcome::Fail)
        .expect("pale grey on white fails");
    let fix = finding.fix.operations[0].clone();
    assert_eq!(fix.kind, "set_text_color");
    assert_eq!(fix.value["from"], "BBBBBB");
    let suggested = fix.value["color"].as_str().unwrap().to_string();
    assert_ne!(suggested, "000000", "the nearest passing colour, not black");

    let result = apply(&mut session, vec![fix]);
    assert!(result.committed, "{:?}", result.operations);
    assert_eq!(result.operations[0].verified, Some(true));
    let document = part(&session.bytes().unwrap(), "word/document.xml");
    assert_eq!(
        document.matches(&format!(r#"w:val="{suggested}""#)).count(),
        2,
        "both pale runs: {document}"
    );
    assert!(
        document.contains(r#"<w:color w:val="C00000" w:themeColor="accent1"/>"#),
        "the other colour is untouched"
    );
    assert_eq!(
        document.matches("themeColor").count(),
        1,
        "the theme reference is gone from the changed runs"
    );
    let after = session.verify_against(&report);
    assert!(
        after
            .findings
            .iter()
            .all(|f| !(f.rule_id == "docx.text.contrast" && f.outcome == Outcome::Fail))
    );

    // A colour that is not a colour, or one no run uses, changes nothing.
    let paragraph = ids(&session, NodeKind::Paragraph)[0].clone();
    assert!(
        !apply(
            &mut session,
            vec![op(
                "set_text_color",
                Some(&paragraph),
                json!({"color": "blue"})
            )]
        )
        .committed
    );
    assert!(
        !apply(
            &mut session,
            vec![op(
                "set_text_color",
                Some(&paragraph),
                json!({"color": "112233", "from": "ABCDEF"})
            )]
        )
        .committed
    );
}
