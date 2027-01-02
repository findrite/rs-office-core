// SPDX-License-Identifier: MIT OR Apache-2.0
//! Writes three synthetic sample files and, for each, what the engine makes
//! of it: the snapshot, the findings, a style trace, positions, one scoped
//! fix, the difference the fix made to the package, and the corrected copy.
//!
//! ```text
//! cargo run -p rs_office_a11y --example samples -- <output directory>
//! ```
//!
//! Everything is made here, in code: no file comes from a customer or from
//! an Office installation. That also means the samples are tidy in a way
//! real files are not; they demonstrate the model, they do not prove
//! fidelity on what Office writes.

use std::fs;
use std::io::{Cursor, Write};
use std::path::Path;

use rs_office_a11y::{NodeKind, Operation, Outcome, Session, inspect};
use serde_json::{Value, json};

const CT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>"#;
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";

/// A one-pixel PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0, 0,
    0, 0, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn zip(parts: Vec<(&str, Vec<u8>)>) -> Vec<u8> {
    let mut w = zip::write::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts {
        w.start_file(name, options).expect("a zip entry");
        w.write_all(&data).expect("zip data");
    }
    w.finish().expect("a zip").into_inner()
}

fn rels(entries: &[(&str, &str, &str)]) -> Vec<u8> {
    let body: String = entries
        .iter()
        .map(|(id, kind, target)| {
            format!(r#"<Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"/>"#)
        })
        .collect();
    format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}">{body}</Relationships>"#).into_bytes()
}

fn theme() -> Vec<u8> {
    format!(r#"<?xml version="1.0" encoding="UTF-8"?><a:theme xmlns:a="{A}" name="PREP sample"><a:themeElements><a:clrScheme name="Sample"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F497D"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Sample"><a:majorFont><a:latin typeface="Calibri Light"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme><a:fmtScheme name="Sample"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#).into_bytes()
}

fn core() -> Vec<u8> {
    br#"<?xml version="1.0" encoding="UTF-8"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:creator>PREP sample generator</dc:creator></cp:coreProperties>"#.to_vec()
}

fn inline_picture(id: u32, rel: &str) -> String {
    format!(
        r#"<w:p><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="1828800" cy="1371600"/><wp:docPr id="{id}" name="Picture {id}"/><a:graphic xmlns:a="{A}"><a:graphicData uri="{PIC}"><pic:pic xmlns:pic="{PIC}"><pic:nvPicPr><pic:cNvPr id="0" name="chart.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rel}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="1371600"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
    )
}

/// A report: a title that only looks like a heading, a real heading that
/// skips a level, pale text, two placements of one picture with no
/// description, a table with no header row, a list typed by hand, a vague
/// link. No title or language in the file properties.
fn docx() -> Vec<u8> {
    let p = |text: &str| format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#);
    let cell = |text: &str| format!(r#"<w:tc><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"#);
    let row = |cells: [&str; 3]| format!("<w:tr>{}</w:tr>", cells.map(cell).concat());
    let body = [
        r#"<w:p><w:r><w:rPr><w:b/><w:sz w:val="52"/></w:rPr><w:t>Library Annual Report</w:t></w:r></w:p>"#.to_string(),
        p("The Riverside library service reopened two branches this year. This report gives a short summary of how many people visited, when the branches are open and how to book a room."),
        r#"<w:p><w:pPr><w:pStyle w:val="Heading3"/></w:pPr><w:r><w:t>Visits this spring</w:t></w:r></w:p>"#.to_string(),
        inline_picture(1, "rId3"),
        r#"<w:p><w:r><w:rPr><w:color w:val="9AA3AD"/></w:rPr><w:t>Figure 1. Monthly visits counted at the entrance gates of both branches.</w:t></w:r></w:p>"#.to_string(),
        inline_picture(2, "rId3"),
        r#"<w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Opening hours</w:t></w:r></w:p>"#.to_string(),
        format!("<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid>{}{}{}</w:tbl>", row(["Branch", "Weekdays", "Saturday"]), row(["Central", "9 to 20", "10 to 17"]), row(["Riverside", "10 to 18", "10 to 14"])),
        p("- Bring your library card."),
        p("- Arrive ten minutes early."),
        r#"<w:p><w:r><w:t xml:space="preserve">To book a study room, </w:t></w:r><w:hyperlink r:id="rId4"><w:r><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr><w:t>click here</w:t></w:r></w:hyperlink><w:r><w:t>.</w:t></w:r></w:p>"#.to_string(),
    ]
    .concat();
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{W}" xmlns:r="{REL}" xmlns:wp="{WP}"><w:body>{body}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr></w:body></w:document>"#
    );
    let heading = |n: u8, size: u32| {
        format!(
            r#"<w:style w:type="paragraph" w:styleId="Heading{n}"><w:name w:val="heading {n}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="0"/><w:outlineLvl w:val="{}"/></w:pPr><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:hAnsiTheme="majorHAnsi"/><w:color w:val="2F5496" w:themeColor="accent1" w:themeShade="BF"/><w:sz w:val="{size}"/></w:rPr></w:style>"#,
            n - 1
        )
    };
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi" w:hAnsiTheme="minorHAnsi"/><w:sz w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>{}{}{}</w:styles>"#,
        heading(1, 32),
        heading(2, 26),
        heading(3, 24)
    );
    zip(vec![
        ("[Content_Types].xml", format!(r#"{CT}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/></Types>"#).into_bytes()),
        ("_rels/.rels", format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#).into_bytes()),
        ("docProps/core.xml", core()),
        ("word/document.xml", document.into_bytes()),
        ("word/_rels/document.xml.rels", format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}"><Relationship Id="rId1" Type="{REL}/styles" Target="styles.xml"/><Relationship Id="rId2" Type="{REL}/theme" Target="theme/theme1.xml"/><Relationship Id="rId3" Type="{REL}/image" Target="media/image1.png"/><Relationship Id="rId4" Type="{REL}/hyperlink" Target="https://example.org/rooms" TargetMode="External"/></Relationships>"#).into_bytes()),
        ("word/styles.xml", styles.into_bytes()),
        ("word/theme/theme1.xml", theme()),
        ("word/media/image1.png", PNG.to_vec()),
    ])
}

fn pic(id: u32, x: i64) -> String {
    format!(
        r#"<p:pic><p:nvPicPr><p:cNvPr id="{id}" name="Picture {id}"/><p:cNvPicPr><a:picLocks noChangeAspect="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId2"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="{x}" y="1905000"/><a:ext cx="3810000" cy="2857500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>"#
    )
}

fn text_shape(id: u32, name: &str, ph: &str, frame: [i64; 4], run: &str, text: &str) -> String {
    let xfrm = if ph.is_empty() || frame[2] > 0 {
        format!(
            r#"<a:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm>"#,
            frame[0], frame[1], frame[2], frame[3]
        )
    } else {
        String::new()
    };
    let content = if text.is_empty() {
        "<a:p><a:endParaRPr lang=\"en-US\"/></a:p>".to_string()
    } else {
        format!(r#"<a:p><a:r><a:rPr lang="en-US"{run}</a:rPr><a:t>{text}</a:t></a:r></a:p>"#)
    };
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"/><p:cNvSpPr/><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:spPr>{xfrm}</p:spPr><p:txBody><a:bodyPr/><a:lstStyle/>{content}</p:txBody></p:sp>"#
    )
}

/// A deck: slide 1 has two identical pictures (A on the left, B on the
/// right) with no description, drawn before the title, and pale text;
/// slide 2 has an empty title.
fn pptx() -> Vec<u8> {
    let ns = format!(r#"xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{REL}""#);
    let tree = |shapes: &str| {
        format!(
            r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>{shapes}</p:spTree></p:cSld>"#
        )
    };
    let title_frame = [762000, 508000, 10668000, 1016000];
    let slide1 = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sld {ns}>{}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#,
        tree(
            &[
                pic(4, 762000),
                pic(5, 7620000),
                text_shape(
                    6,
                    "Note",
                    "",
                    [762000, 5080000, 10668000, 762000],
                    r#" sz="1400"><a:solidFill><a:srgbClr val="A0A8B0"/></a:solidFill>"#,
                    "Visits rose by half from April to May across both branches."
                ),
                text_shape(
                    2,
                    "Title 1",
                    r#"<p:ph type="title"/>"#,
                    [0, 0, 0, 0],
                    ">",
                    "Spring visitor trends"
                ),
            ]
            .concat()
        )
    );
    let slide2 = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sld {ns}>{}<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#,
        tree(&text_shape(2, "Title 1", r#"<p:ph type="title"/>"#, [0, 0, 0, 0], ">", ""))
    );
    let placeholder = text_shape(
        2,
        "Title Placeholder 1",
        r#"<p:ph type="title"/>"#,
        title_frame,
        ">",
        "Click to edit the title",
    );
    let layout = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sldLayout {ns} type="titleOnly"><p:cSld name="Title Only"><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{placeholder}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#
    );
    let master = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:sldMaster {ns}><p:cSld><p:bg><p:bgPr><a:solidFill><a:schemeClr val="bg1"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{placeholder}</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle><a:lvl1pPr algn="l"><a:defRPr sz="4400"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mj-lt"/></a:defRPr></a:lvl1pPr></p:titleStyle><p:bodyStyle><a:lvl1pPr><a:defRPr sz="2800"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/></a:defRPr></a:lvl1pPr></p:bodyStyle><p:otherStyle><a:lvl1pPr><a:defRPr sz="1800"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mn-lt"/></a:defRPr></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>"#
    );
    let presentation = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><p:presentation {ns}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId3"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId1"/><p:sldId id="257" r:id="rId2"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#
    );
    let slide_ct = |n: u8| {
        format!(
            r#"<Override PartName="/ppt/slides/slide{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#
        )
    };
    zip(vec![
        ("[Content_Types].xml", format!(r#"{CT}<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/>{}{}<Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/><Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/></Types>"#, slide_ct(1), slide_ct(2)).into_bytes()),
        ("_rels/.rels", format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="ppt/presentation.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#).into_bytes()),
        ("docProps/core.xml", core()),
        ("ppt/presentation.xml", presentation.into_bytes()),
        ("ppt/_rels/presentation.xml.rels", rels(&[("rId1", "slide", "slides/slide1.xml"), ("rId2", "slide", "slides/slide2.xml"), ("rId3", "slideMaster", "slideMasters/slideMaster1.xml"), ("rId4", "theme", "theme/theme1.xml")])),
        ("ppt/slides/slide1.xml", slide1.into_bytes()),
        ("ppt/slides/_rels/slide1.xml.rels", rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"), ("rId2", "image", "../media/image1.png")])),
        ("ppt/slides/slide2.xml", slide2.into_bytes()),
        ("ppt/slides/_rels/slide2.xml.rels", rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml")])),
        ("ppt/slideLayouts/slideLayout1.xml", layout.into_bytes()),
        ("ppt/slideLayouts/_rels/slideLayout1.xml.rels", rels(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")])),
        ("ppt/slideMasters/slideMaster1.xml", master.into_bytes()),
        ("ppt/slideMasters/_rels/slideMaster1.xml.rels", rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"), ("rId2", "theme", "../theme/theme1.xml")])),
        ("ppt/theme/theme1.xml", theme()),
        ("ppt/media/image1.png", PNG.to_vec()),
    ])
}

/// A workbook: a sheet with its default name, a merged title row, a styled
/// header row, a formula, a picture with no description; and an empty sheet.
fn xlsx() -> Vec<u8> {
    let text = |r: &str, s: u8, t: &str| {
        format!(r#"<c r="{r}" s="{s}" t="inlineStr"><is><t>{t}</t></is></c>"#)
    };
    let number = |r: &str, v: u32| format!(r#"<c r="{r}"><v>{v}</v></c>"#);
    let sheet1 = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="{S}" xmlns:r="{REL}"><dimension ref="A1:C5"/><sheetData><row r="1">{}</row><row r="2">{}{}{}</row><row r="3">{}{}{}</row><row r="4">{}{}{}</row><row r="5">{}<c r="B5"><f>SUM(B3:B4)</f><v>2450</v></c><c r="C5"><f>SUM(C3:C4)</f><v>3675</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A1:C1"/></mergeCells><drawing r:id="rId1"/></worksheet>"#,
        text("A1", 1, "Visits by branch"),
        text("A2", 1, "Branch"),
        text("B2", 1, "April"),
        text("C2", 1, "May"),
        text("A3", 0, "Central"),
        number("B3", 1500),
        number("C3", 2250),
        text("A4", 0, "Riverside"),
        number("B4", 950),
        number("C4", 1425),
        text("A5", 0, "Total"),
    );
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><styleSheet xmlns="{S}"><fonts count="2"><font><sz val="11"/><color theme="1"/><name val="Calibri"/></font><font><b/><sz val="12"/><color theme="0"/><name val="Calibri"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor theme="4" tint="0.39997558519241921"/><bgColor indexed="64"/></patternFill></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="0" fontId="1" fillId="2" borderId="0" xfId="0" applyFont="1" applyFill="1"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#
    );
    let drawing = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{A}" xmlns:r="{REL}"><xdr:twoCellAnchor><xdr:from><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>8</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>12</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="Picture 1"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#
    );
    zip(vec![
        ("[Content_Types].xml", format!(r#"{CT}<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/><Override PartName="/xl/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/xl/drawings/drawing1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/></Types>"#).into_bytes()),
        ("_rels/.rels", format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#).into_bytes()),
        ("docProps/core.xml", core()),
        ("xl/workbook.xml", format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><workbook xmlns="{S}" xmlns:r="{REL}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/><sheet name="Sheet2" sheetId="2" r:id="rId2"/></sheets></workbook>"#).into_bytes()),
        ("xl/_rels/workbook.xml.rels", rels(&[("rId1", "worksheet", "worksheets/sheet1.xml"), ("rId2", "worksheet", "worksheets/sheet2.xml"), ("rId3", "styles", "styles.xml"), ("rId4", "theme", "theme/theme1.xml")])),
        ("xl/worksheets/sheet1.xml", sheet1.into_bytes()),
        ("xl/worksheets/_rels/sheet1.xml.rels", rels(&[("rId1", "drawing", "../drawings/drawing1.xml")])),
        ("xl/worksheets/sheet2.xml", format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="{S}"><sheetData/></worksheet>"#).into_bytes()),
        ("xl/drawings/drawing1.xml", drawing.into_bytes()),
        ("xl/drawings/_rels/drawing1.xml.rels", rels(&[("rId1", "image", "../media/image1.png")])),
        ("xl/styles.xml", styles.into_bytes()),
        ("xl/theme/theme1.xml", theme()),
        ("xl/media/image1.png", PNG.to_vec()),
    ])
}

fn write(dir: &Path, name: &str, value: &impl serde::Serialize) {
    let text = serde_json::to_string_pretty(value).expect("JSON");
    fs::write(dir.join(name), text + "\n").expect("a writable output directory");
}

/// Everything about one sample: returns a summary line for the index.
fn record(
    out: &Path,
    stem: &str,
    ext: &str,
    bytes: Vec<u8>,
    style_of: impl Fn(&Session) -> Value,
    fix: impl Fn(&Session) -> (String, Vec<Operation>),
) -> Value {
    let dir = out.join(stem);
    fs::create_dir_all(&dir).expect("an output directory");
    let original = format!("{stem}.{ext}");
    fs::write(out.join(&original), &bytes).expect("a writable output directory");
    let mut session = Session::open(&bytes, Some(stem)).expect("the sample opens");
    write(&dir, "01-parts.json", &inspect::parts(session.package()));
    write(&dir, "02-snapshot.json", session.snapshot());
    let before = session.check();
    write(&dir, "03-findings-before.json", &before);
    write(&dir, "04-style-sheet.json", &session.style_sheet().expect("a style sheet"));
    write(&dir, "05-style-trace.json", &style_of(&session));
    write(&dir, "06-positions.json", &session.geometry());
    write(&dir, "07-auto-tag-proposals.json", &session.proposals());
    let (what, operations) = fix(&session);
    let set = session.change_set(operations);
    write(&dir, "08-change-set.json", &set);
    let result = session.apply(&set).expect("an admissible change set");
    write(&dir, "09-patch-result.json", &result);
    let diff =
        inspect::diff(&session.original_package().expect("the opened bytes"), session.package());
    write(&dir, "10-package-diff.json", &diff);
    let after = session.check();
    write(&dir, "11-findings-after.json", &after);
    let corrected = format!("{stem}.corrected.{ext}");
    fs::write(out.join(&corrected), session.bytes().expect("the corrected copy"))
        .expect("a writable output directory");
    let count = |report: &rs_office_a11y::CheckReport, outcome: Outcome| {
        report
            .findings
            .iter()
            .filter(|f| f.outcome == outcome)
            .count()
    };
    json!({
        "sample": original, "correctedCopy": corrected, "folder": stem, "fix": what,
        "committed": result.committed,
        "verified": result.operations.iter().all(|o| o.verified == Some(true)),
        "partsChanged": diff.iter().map(|d| d.name.clone()).collect::<Vec<_>>(),
        "partsUnchanged": result.unchanged_parts,
        "before": {"fail": count(&before, Outcome::Fail), "needsReview": count(&before, Outcome::NeedsReview), "pass": count(&before, Outcome::Pass)},
        "after": {"fail": count(&after, Outcome::Fail), "needsReview": count(&after, Outcome::NeedsReview), "pass": count(&after, Outcome::Pass)},
    })
}

fn nodes(session: &Session, kind: NodeKind) -> Vec<&rs_office_a11y::Node> {
    session
        .snapshot()
        .nodes
        .iter()
        .filter(|n| n.kind == kind)
        .collect()
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .expect("usage: samples <output directory>");
    let out = Path::new(&out);
    fs::create_dir_all(out).expect("an output directory");
    let trace = |session: &Session, id: &str| {
        serde_json::to_value(session.style_trace(id).expect("a style trace")).expect("JSON")
    };
    let index = vec![
        record(
            out,
            "sample-report",
            "docx",
            docx(),
            |s| {
                let heading = s
                    .snapshot()
                    .nodes
                    .iter()
                    .find(|n| n.text.as_deref() == Some("Opening hours"))
                    .expect("the heading");
                json!({"headingStyle": trace(s, &heading.id), "paleCaption": trace(s, &s.snapshot().nodes.iter().find(|n| n.text.as_deref().is_some_and(|t| t.starts_with("Figure 1"))).expect("the caption").id)})
            },
            |s| {
                // The SECOND of the two placements of one picture, and nothing else.
                let second = nodes(s, NodeKind::Image)[1];
                (
                    "Describe the second of two identical pictures; give the file a title"
                        .to_string(),
                    vec![
                        Operation::new(
                            "set_alt_text",
                            Some(&second.id),
                            Some(json!({"description": null})),
                            json!({"description": "Bar chart: visits rose from 2,450 in April to 3,675 in May."}),
                        ),
                        Operation::new(
                            "set_title",
                            None,
                            None,
                            json!({"title": "Library annual report"}),
                        ),
                    ],
                )
            },
        ),
        record(
            out,
            "sample-deck",
            "pptx",
            pptx(),
            |s| {
                let title = s
                    .snapshot()
                    .nodes
                    .iter()
                    .find(|n| {
                        n.text.as_deref() == Some("Spring visitor trends")
                            && n.kind == NodeKind::Shape
                    })
                    .expect("the title");
                let note = s
                    .snapshot()
                    .nodes
                    .iter()
                    .find(|n| {
                        n.kind == NodeKind::Shape
                            && n.text
                                .as_deref()
                                .is_some_and(|t| t.starts_with("Visits rose"))
                    })
                    .expect("the note");
                json!({"titleFromLayoutAndMaster": trace(s, &title.id), "paleTextColour": trace(s, &note.id)})
            },
            |s| {
                let b = nodes(s, NodeKind::Image)[1];
                (
                    "Describe picture B (the right-hand one of two identical pictures)".to_string(),
                    vec![Operation::new(
                        "set_alt_text",
                        Some(&b.id),
                        Some(json!({"description": null})),
                        json!({"description": "Bar chart: sales rose 40%"}),
                    )],
                )
            },
        ),
        record(
            out,
            "sample-workbook",
            "xlsx",
            xlsx(),
            |s| json!({"headerCell": serde_json::to_value(s.style_trace_cell(0, "B2").expect("a cell trace")).expect("JSON"), "plainCell": serde_json::to_value(s.style_trace_cell(0, "A3").expect("a cell trace")).expect("JSON")}),
            |s| {
                let sheet = nodes(s, NodeKind::Sheet)[0];
                let picture = nodes(s, NodeKind::Image)[0];
                (
                    "Rename the sheet with a default name; describe its picture".to_string(),
                    vec![
                        Operation::new(
                            "rename_sheet",
                            Some(&sheet.id),
                            None,
                            json!({"name": "Visits by branch"}),
                        ),
                        Operation::new(
                            "set_alt_text",
                            Some(&picture.id),
                            None,
                            json!({"description": "Bar chart of visits by branch, April and May."}),
                        ),
                    ],
                )
            },
        ),
    ];
    write(
        out,
        "index.json",
        &json!({"engine": rs_office_a11y::ENGINE_VERSION, "samples": index}),
    );
    for entry in &index {
        println!("{}", entry);
    }
}
