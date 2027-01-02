// SPDX-License-Identifier: MIT OR Apache-2.0
//! What the deterministic mutation test (`tests/mutation.rs`) and the
//! cargo-fuzz targets (`fuzz/fuzz_targets/`) share: three valid packages to
//! start from, the ways one is damaged, a ZIP writer that writes what a
//! well-behaved writer refuses to (two entries of one name, a size that is
//! not the size), and the one routine that drives the engine over the result.
//!
//! Every choice a mutation makes is drawn from a [`Choose`], so the same
//! code runs from a seeded generator in the test and from the fuzzer's bytes
//! in a target.

// Each user of this module calls a different part of it.
#![allow(dead_code)]

use std::io::{Cursor, Write};

use rs_office_a11y::{Code, Limits, Package, Session, host};
use serde_json::Value;

/// A source of choices.
pub trait Choose {
    /// A number below `n`; zero when `n` is zero.
    fn below(&mut self, n: usize) -> usize;

    /// One byte.
    fn byte(&mut self) -> u8 {
        self.below(256) as u8
    }
}

/// xorshift64*: small, fast, and the same on every platform.
pub struct XorShift(pub u64);

impl XorShift {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

impl Choose for XorShift {
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

/// Choices read from a fuzzer's input, two bytes at a time; zero once the
/// input is used up, so every input ends.
pub struct FromBytes<'a>(pub &'a [u8]);

impl FromBytes<'_> {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Choose for FromBytes<'_> {
    fn below(&mut self, n: usize) -> usize {
        let take = self.0.len().min(2);
        let (head, rest) = self.0.split_at(take);
        self.0 = rest;
        let value = head
            .iter()
            .fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
        if n == 0 { 0 } else { value % n }
    }
}

/// The parts of a package, in order.
pub type Parts = Vec<(String, Vec<u8>)>;

const CT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#;
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 1, 2, 3, 0xff, 0xfe,
];

fn rels(entries: &[(&str, &str, &str)]) -> Vec<u8> {
    let body: String = entries
        .iter()
        .map(|(id, kind, target)| {
            let kind = if *kind == "core-properties" {
                format!("{REL_NS}/metadata/core-properties")
            } else {
                format!("{REL}/{kind}")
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

fn parts(list: Vec<(&str, Vec<u8>)>) -> Parts {
    list.into_iter()
        .map(|(name, data)| (name.to_string(), data))
        .collect()
}

fn core() -> Vec<u8> {
    br#"<?xml version="1.0" encoding="UTF-8"?><cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Annual report</dc:title><dc:language>en-GB</dc:language></cp:coreProperties>"#.to_vec()
}

/// A Word document with headings, a typed list, a native list item, a link,
/// an inline and a floating picture, run colours and a table with a merge.
pub fn docx() -> Parts {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let drawing = |holder: &str, id: u32| {
        format!(
            r#"<w:r><w:drawing><wp:{holder}><wp:extent cx="914400" cy="914400"/><wp:docPr id="{id}" name="Picture {id}"/><a:graphic><a:graphicData uri="{A}/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="Picture {id}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId2"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:{holder}></w:drawing></w:r>"#
        )
    };
    let body = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Annual report</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Heading3"/></w:pPr><w:r><w:t>Revenue</w:t></w:r></w:p><w:p><w:r><w:rPr><w:b/><w:sz w:val="36"/></w:rPr><w:t>Budget overview</w:t></w:r></w:p><w:p><w:r><w:t>1. First point</w:t></w:r></w:p><w:p><w:r><w:t>2. Second point</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>A native item</w:t></w:r></w:p><w:p><w:r><w:rPr><w:color w:val="BBBBBB"/><w:lang w:val="fr-FR"/></w:rPr><w:t xml:space="preserve">Pale words </w:t></w:r><w:hyperlink r:id="rId3" w:tooltip="The site"><w:r><w:t>click here</w:t></w:r></w:hyperlink>{inline}</w:p><w:p>{floating}</w:p><w:p/><w:p/><w:p/><w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/><w:tblW w:w="0" w:type="auto"/><w:tblLook w:val="04A0" w:firstRow="1"/></w:tblPr><w:tr><w:trPr><w:tblHeader/></w:trPr><w:tc><w:tcPr><w:gridSpan w:val="2"/><w:shd w:val="clear" w:fill="1F3864"/></w:tcPr><w:p><w:r><w:rPr><w:color w:val="FFFFFF"/></w:rPr><w:t>Totals</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>North</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>12</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:sectPr/>"#,
        inline = drawing("inline", 4),
        floating = drawing("anchor", 5),
    );
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{w}" xmlns:r="{REL}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="{A}" xmlns:pic="{A}/picture"><w:body>{body}</w:body></w:document>"#
    );
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="{w}"><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/><w:lang w:val="en-GB"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:color w:val="2F5496"/><w:sz w:val="32"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Heading1"/><w:pPr><w:outlineLvl w:val="2"/></w:pPr></w:style></w:styles>"#
    );
    parts(vec![
        (
            "[Content_Types].xml",
            format!(r#"{CT}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#).into_bytes(),
        ),
        (
            "_rels/.rels",
            rels(&[("rId1", "officeDocument", "word/document.xml"), ("rId2", "core-properties", "docProps/core.xml")]),
        ),
        ("docProps/core.xml", core()),
        ("word/document.xml", document.into_bytes()),
        (
            "word/_rels/document.xml.rels",
            rels(&[("rId1", "styles", "styles.xml"), ("rId2", "image", "media/image1.png"), ("rId3", "hyperlink", "https://example.org/")]),
        ),
        ("word/styles.xml", styles.into_bytes()),
        ("word/media/image1.png", PNG.to_vec()),
    ])
}

/// A one-slide deck: a title, overlapping text boxes with stated colours, a
/// link, a picture in a group and a table with a merge.
pub fn pptx() -> Parts {
    let p = "http://schemas.openxmlformats.org/presentationml/2006/main";
    let sp = |id: u32, x: i64, y: i64, fill: &str, color: &str, text: &str| {
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Box {id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm rot="600000"><a:off x="{x}" y="{y}"/><a:ext cx="2000000" cy="1000000"/></a:xfrm><a:solidFill><a:srgbClr val="{fill}"/></a:solidFill></p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="en-US" b="1" sz="1800"><a:solidFill><a:srgbClr val="{color}"/></a:solidFill><a:hlinkClick r:id="rId3"/></a:rPr><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"#
        )
    };
    let cell = |attributes: &str, text: &str| {
        format!(
            r#"<a:tc{attributes}><a:txBody><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></a:txBody></a:tc>"#
        )
    };
    let tree = format!(
        r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{a}{b}<p:sp><p:nvSpPr><p:cNvPr id="2" name="Title 1"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="9000000" cy="900000"/></a:xfrm></p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:t>Sales</a:t></a:r></a:p></p:txBody></p:sp><p:grpSp><p:nvGrpSpPr><p:cNvPr id="6" name="Group 5"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="1000000" y="5000000"/><a:ext cx="2000000" cy="1000000"/><a:chOff x="0" y="0"/><a:chExt cx="4000000" cy="2000000"/></a:xfrm></p:grpSpPr><p:pic><p:nvPicPr><p:cNvPr id="7" name="Picture 6"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId2"/></p:blipFill><p:spPr><a:xfrm><a:off x="2000000" y="1000000"/><a:ext cx="2000000" cy="1000000"/></a:xfrm></p:spPr></p:pic></p:grpSp><p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="8" name="Table 7"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="5000000" y="3000000"/><a:ext cx="3000000" cy="800000"/></p:xfrm><a:graphic><a:graphicData uri="{A}/table"><a:tbl><a:tblPr firstRow="0"/><a:tblGrid><a:gridCol w="1500000"/><a:gridCol w="1500000"/></a:tblGrid><a:tr h="400000">{c1}{c2}</a:tr><a:tr h="400000">{c3}{c4}</a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#,
        a = sp(3, 1_000_000, 2_000_000, "FFFFFF", "BBBBBB", "click here"),
        b = sp(4, 2_000_000, 2_500_000, "1F3864", "FFFFFF", "Same words"),
        c1 = cell(r#" gridSpan="2""#, "Year"),
        c2 = cell(r#" hMerge="1""#, ""),
        c3 = cell("", "2026"),
        c4 = cell("", "12"),
    );
    let slide = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><p:sld xmlns:p="{p}" xmlns:a="{A}" xmlns:r="{REL}"><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="F2F2F2"/></a:solidFill></p:bgPr></p:bg><p:spTree>{tree}</p:spTree></p:cSld></p:sld>"#
    );
    let presentation = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><p:presentation xmlns:p="{p}" xmlns:a="{A}" xmlns:r="{REL}"><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/></p:presentation>"#
    );
    parts(vec![
        (
            "[Content_Types].xml",
            format!(r#"{CT}<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/></Types>"#).into_bytes(),
        ),
        (
            "_rels/.rels",
            rels(&[("rId1", "officeDocument", "ppt/presentation.xml"), ("rId2", "core-properties", "docProps/core.xml")]),
        ),
        ("docProps/core.xml", core()),
        ("ppt/presentation.xml", presentation.into_bytes()),
        ("ppt/_rels/presentation.xml.rels", rels(&[("rId1", "slide", "slides/slide1.xml")])),
        ("ppt/slides/slide1.xml", slide.into_bytes()),
        (
            "ppt/slides/_rels/slide1.xml.rels",
            rels(&[("rId2", "image", "../media/image1.png"), ("rId3", "hyperlink", "https://example.org/")]),
        ),
        ("ppt/media/image1.png", PNG.to_vec()),
    ])
}

/// A workbook of two sheets: styled cells, shared strings, a formula, a
/// merge, hidden rows and columns, a link, a defined table and a picture.
pub fn xlsx() -> Parts {
    let s = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let workbook = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="{s}" xmlns:r="{REL}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/><sheet name="Data" sheetId="2" r:id="rId2"/></sheets><definedNames><definedName name="Total">Sheet1!$A$3</definedName></definedNames></workbook>"#
    );
    let sheet1 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="{s}" xmlns:r="{REL}"><dimension ref="A1:C3"/><cols><col min="2" max="3" hidden="1"/></cols><sheetData><row r="1"><c r="A1" t="s" s="1"><v>0</v></c><c r="B1" t="s" s="2"><v>1</v></c></row><row r="2" hidden="1"><c r="A2"><v>5</v></c><c r="B2" t="inlineStr"><is><t>https://example.org/</t></is></c></row><row r="3"><c r="A3"><f>Data!A1+A2</f><v>12</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="B3:C3"/></mergeCells><hyperlinks><hyperlink ref="B2" r:id="rId3" tooltip="The site"/></hyperlinks><drawing r:id="rId1"/><tableParts count="1"><tablePart r:id="rId2"/></tableParts></worksheet>"#
    );
    let sheet2 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="{s}"><sheetData><row r="1"><c r="A1"><v>7</v></c><c r="B1"><f>Sheet1!A2*2</f><v>10</v></c></row></sheetData></worksheet>"#
    );
    let strings = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><sst xmlns="{s}" count="2" uniqueCount="2"><si><t>Region</t></si><si><r><t>To</t></r><r><t>tal</t></r></si></sst>"#
    );
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="{s}"><fonts count="3"><font><sz val="11"/><color theme="1"/></font><font><b/><color rgb="FFBBBBBB"/></font><font><color theme="4" tint="0.4"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FF1F3864"/></patternFill></fill></fills><cellXfs count="3"><xf fontId="0" fillId="0"/><xf fontId="1" fillId="0"/><xf fontId="2" fillId="2"/></cellXfs></styleSheet>"#
    );
    let theme = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><a:theme xmlns:a="{A}" name="Office"><a:themeElements><a:clrScheme name="Office"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="44546A"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#
    );
    let table = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><table xmlns="{s}" id="1" name="Regions" displayName="Regions" ref="A1:B2" headerRowCount="0"><tableColumns count="2"><tableColumn id="1" name="Column1"/><tableColumn id="2" name="Column2"/></tableColumns></table>"#
    );
    let drawing = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="{A}" xmlns:r="{REL}"><xdr:twoCellAnchor><xdr:from><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>6</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="Picture 1"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/></xdr:blipFill><xdr:spPr/></xdr:pic><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#
    );
    let ws = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
    parts(vec![
        (
            "[Content_Types].xml",
            format!(r#"{CT}<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{ws}"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="{ws}"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/><Override PartName="/xl/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/xl/tables/table1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.table+xml"/><Override PartName="/xl/drawings/drawing1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/></Types>"#).into_bytes(),
        ),
        (
            "_rels/.rels",
            rels(&[("rId1", "officeDocument", "xl/workbook.xml"), ("rId2", "core-properties", "docProps/core.xml")]),
        ),
        ("docProps/core.xml", core()),
        ("xl/workbook.xml", workbook.into_bytes()),
        (
            "xl/_rels/workbook.xml.rels",
            rels(&[("rId1", "worksheet", "worksheets/sheet1.xml"), ("rId2", "worksheet", "worksheets/sheet2.xml"), ("rId3", "sharedStrings", "sharedStrings.xml"), ("rId4", "styles", "styles.xml"), ("rId5", "theme", "theme/theme1.xml")]),
        ),
        ("xl/worksheets/sheet1.xml", sheet1.into_bytes()),
        (
            "xl/worksheets/_rels/sheet1.xml.rels",
            rels(&[("rId1", "drawing", "../drawings/drawing1.xml"), ("rId2", "table", "../tables/table1.xml"), ("rId3", "hyperlink", "https://example.org/")]),
        ),
        ("xl/worksheets/sheet2.xml", sheet2.into_bytes()),
        ("xl/sharedStrings.xml", strings.into_bytes()),
        ("xl/styles.xml", styles.into_bytes()),
        ("xl/theme/theme1.xml", theme.into_bytes()),
        ("xl/tables/table1.xml", table.into_bytes()),
        ("xl/drawings/drawing1.xml", drawing.into_bytes()),
        ("xl/drawings/_rels/drawing1.xml.rels", rels(&[("rId1", "image", "../media/image1.png")])),
        ("xl/media/image1.png", PNG.to_vec()),
    ])
}

/// The three valid packages every mutation starts from.
pub fn seeds() -> [Parts; 3] {
    [docx(), pptx(), xlsx()]
}

/// A ZIP file of the parts, written as an Office application writes one.
pub fn zip(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut w = zip::write::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts {
        // A name the writer refuses (a second entry of one name) is left out
        // here; `raw_zip` is how such a file is written.
        if w.start_file(name.as_str(), options).is_ok() {
            w.write_all(data).unwrap();
        }
    }
    w.finish().unwrap().into_inner()
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// One entry of a hand-written ZIP file.
pub struct RawEntry {
    pub name: String,
    pub data: Vec<u8>,
    /// The uncompressed size the headers state, when it is not the truth.
    pub declared: Option<u32>,
}

/// A ZIP file of stored entries, written field by field: nothing stops two
/// entries sharing a name or a header stating a size the data does not have.
pub fn raw_zip(entries: &[RawEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let offset = out.len() as u32;
        let crc = crc32(&entry.data);
        let stored = entry.data.len() as u32;
        let declared = entry.declared.unwrap_or(stored);
        let name = entry.name.as_bytes();
        // version, flags, method (stored), time, date (1 January 1980)
        let common: [u8; 10] = [20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0];
        let sizes = [
            crc.to_le_bytes(),
            stored.to_le_bytes(),
            declared.to_le_bytes(),
        ]
        .concat();
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&common);
        out.extend_from_slice(&sizes);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(&entry.data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&common);
        central.extend_from_slice(&sizes);
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        // extra, comment, disk, internal attributes, external attributes
        central.extend_from_slice(&[0u8; 12]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let directory = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&directory.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// The parts as stored entries that say the truth about themselves.
pub fn raw_entries(parts: &[(String, Vec<u8>)]) -> Vec<RawEntry> {
    parts
        .iter()
        .map(|(name, data)| RawEntry {
            name: name.clone(),
            data: data.clone(),
            declared: None,
        })
        .collect()
}

/// Markup and values that have broken readers before: unbalanced tags,
/// entities, numbers at and past the edge of every integer width, and text
/// whose bytes and characters do not line up.
const TOKENS: &[&str] = &[
    "<w:tbl>",
    "</w:p>",
    "<w:p>",
    "<a:p/>",
    "</",
    "<![CDATA[",
    "]]>",
    "<!--",
    "-->",
    "<?xml version=\"1.0\"?>",
    "<!DOCTYPE x [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]>",
    "&b;",
    "&amp;",
    "&#0;",
    "&#x110000;",
    "&#xD800;",
    "&unknown;",
    " xmlns:w=\"\"",
    " xmlns=\"urn:other\"",
    " r:id=\"rId999\"",
    " r:id=\"\"",
    " w:val=\"-1\"",
    " val=\"aé12345\"",
    " rgb=\"aé12345\"",
    " rgb=\"éaaaa\"",
    " ref=\"A0:XFE1048577\"",
    " ref=\"$:$\"",
    " ref=\"é1\"",
    " r=\"ZZZZ99999999999\"",
    " gridSpan=\"4294967295\"",
    " x=\"9223372036854775807\" y=\"9223372036854775807\"",
    " cx=\"-9223372036854775808\" cy=\"9223372036854775807\"",
    " sz=\"4294967295\"",
    " tint=\"NaN\"",
    " tint=\"1e999\"",
    "\u{0}",
    "\u{feff}",
    "\u{1F600}",
    "\u{202e}",
    "é",
    "\r\n",
    "\"",
    "'",
    ">",
    "<",
];

const NUMBERS: &[&str] = &[
    "0",
    "-0",
    "-1",
    "1",
    "255",
    "256",
    "65535",
    "65536",
    "2147483647",
    "2147483648",
    "-2147483649",
    "4294967295",
    "4294967296",
    "9223372036854775807",
    "9223372036854775808",
    "-9223372036854775808",
    "18446744073709551615",
    "99999999999999999999999999",
    "1e308",
    "-1e308",
    "1e-400",
    "NaN",
    "Infinity",
    "0x10",
    "1.5",
    "",
];

const VALUES: &[&str] = &[
    "",
    " ",
    "aé12345",
    "éaaaa",
    "\u{1F600}\u{1F600}\u{1F600}",
    "#",
    "######",
    "auto",
    "GGGGGG",
    "+1+2+3",
    "rId1",
    "rId2",
    "../../../../etc/passwd",
    "/",
    "A1",
    "A1:A1:A1",
    "XFD1048576",
    "$A$1:$XFD$1048576",
    "Sheet1!$A$3",
    "title",
    "ctrTitle",
    "true",
    "0",
    "1",
];

fn span(choose: &mut impl Choose, len: usize, most: usize) -> (usize, usize) {
    let start = choose.below(len + 1);
    let size = choose.below((len - start).min(most) + 1);
    (start, start + size)
}

/// Damage the bytes of one part in one of ten ways.
pub fn mutate_bytes(data: &mut Vec<u8>, choose: &mut impl Choose) {
    match choose.below(10) {
        // Flip up to eight bytes.
        0 => {
            for _ in 0..=choose.below(8) {
                if !data.is_empty() {
                    let at = choose.below(data.len());
                    data[at] ^= 1 << choose.below(8);
                }
            }
        },
        // Overwrite a byte with one of the bytes markup is made of.
        1 => {
            if !data.is_empty() {
                let at = choose.below(data.len());
                data[at] = *b"<>/\"'=& \0\xff:;#".get(choose.below(14)).unwrap_or(&b'<');
            }
        },
        // Cut the part short.
        2 => data.truncate(choose.below(data.len() + 1)),
        // Take a stretch out.
        3 => {
            let (from, to) = span(choose, data.len(), 64);
            data.drain(from..to);
        },
        // Say a stretch twice.
        4 => {
            let (from, to) = span(choose, data.len(), 256);
            let copy = data[from..to].to_vec();
            let at = choose.below(data.len() + 1);
            data.splice(at..at, copy);
        },
        // Put in markup or a value that has broken readers before.
        5 => {
            let token = TOKENS[choose.below(TOKENS.len())].as_bytes();
            let at = choose.below(data.len() + 1);
            data.splice(at..at, token.iter().copied());
        },
        // Replace a number with one from the edge of an integer width.
        6 => {
            let digits: Vec<usize> = (0..data.len())
                .filter(|i| {
                    data[*i].is_ascii_digit() && (*i == 0 || !data[*i - 1].is_ascii_digit())
                })
                .collect();
            if !digits.is_empty() {
                let from = digits[choose.below(digits.len())];
                let to = (from..data.len())
                    .find(|i| !data[*i].is_ascii_digit())
                    .unwrap_or(data.len());
                let number = NUMBERS[choose.below(NUMBERS.len())].as_bytes();
                data.splice(from..to, number.iter().copied());
            }
        },
        // Replace the value of an attribute.
        7 => {
            let quotes: Vec<usize> = (0..data.len())
                .filter(|i| data[*i] == b'"' && *i > 0 && data[*i - 1] == b'=')
                .collect();
            if !quotes.is_empty() {
                let from = quotes[choose.below(quotes.len())] + 1;
                let to = (from..data.len())
                    .find(|i| data[*i] == b'"')
                    .unwrap_or(data.len());
                let pool = if choose.below(2) == 0 {
                    VALUES
                } else {
                    NUMBERS
                };
                let value = pool[choose.below(pool.len())].as_bytes();
                data.splice(from..to, value.iter().copied());
            }
        },
        // Say a stretch many times over: the part grows towards the limits.
        8 => {
            let (from, to) = span(choose, data.len(), 512);
            let copy = data[from..to].to_vec();
            let times = 1 + choose.below(400);
            let at = to;
            let grown: Vec<u8> = copy
                .iter()
                .copied()
                .cycle()
                .take(copy.len() * times)
                .collect();
            data.splice(at..at, grown);
        },
        // Nest an element far deeper than any document does.
        _ => {
            let depth = 1 + choose.below(600);
            let (open, close) = [
                ("<w:tbl><w:tr><w:tc>", "</w:tc></w:tr></w:tbl>"),
                ("<p:grpSp>", "</p:grpSp>"),
                ("<a>", "</a>"),
            ][choose.below(3)];
            let at = choose.below(data.len() + 1);
            let nested = format!("{}{}", open.repeat(depth), close.repeat(depth));
            data.splice(at..at, nested.into_bytes());
        },
    }
}

/// Damage a package: most often the bytes of one part, sometimes its
/// structure (a part gone, renamed, swapped with another or emptied).
pub fn mutate_parts(parts: &mut Parts, choose: &mut impl Choose) {
    if parts.is_empty() {
        return;
    }
    let at = choose.below(parts.len());
    match choose.below(16) {
        0 => {
            parts.remove(at);
        },
        1 => {
            let other = choose.below(parts.len());
            let data = parts[other].1.clone();
            parts[at].1 = data;
        },
        2 => parts[at].1.clear(),
        3 => {
            let other = choose.below(parts.len());
            parts.swap(at, other);
        },
        4 => {
            let name = [
                "",
                "/",
                "../x.xml",
                "word/document.xml",
                "[Content_Types].xml",
                "a\\b.xml",
                "é.xml",
            ][choose.below(7)];
            parts[at].0 = name.to_string();
        },
        _ => mutate_bytes(&mut parts[at].1, choose),
    }
}

/// Limits small enough for a mutated seed to reach, so that they are seen
/// to hold and not only to exist.
pub fn tight_limits() -> Limits {
    Limits {
        max_input_bytes: 96 << 10,
        max_entries: 18,
        max_total_bytes: 160 << 10,
        max_entry_bytes: 64 << 10,
        max_ratio: 40,
        ratio_floor_bytes: 48 << 10,
    }
}

/// What became of one input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// The package was opened and checked.
    Opened,
    /// It was refused, with this code.
    Refused(Code),
}

/// Whether a package is within the limits it was read under.
pub fn within(package: &Package, input_len: usize, limits: &Limits) -> Result<(), String> {
    let sizes: Vec<(String, u64)> = package
        .names()
        .map(|n| (n.to_string(), package.get(n).map_or(0, |d| d.len() as u64)))
        .collect();
    let total: u64 = sizes.iter().map(|s| s.1).sum();
    let budget = (input_len as u64)
        .saturating_mul(limits.max_ratio)
        .max(limits.ratio_floor_bytes);
    if input_len as u64 > limits.max_input_bytes {
        return Err(format!("a file of {input_len} bytes was read"));
    }
    if sizes.len() > limits.max_entries {
        return Err(format!("{} entries were read", sizes.len()));
    }
    if let Some((name, size)) = sizes.iter().find(|s| s.1 > limits.max_entry_bytes) {
        return Err(format!("the entry {name} was read at {size} bytes"));
    }
    if total > limits.max_total_bytes {
        return Err(format!("{total} bytes were unpacked"));
    }
    if total > budget {
        return Err(format!("{total} bytes were unpacked from a file of {input_len}"));
    }
    let mut names: Vec<&str> = sizes.iter().map(|s| s.0.as_str()).collect();
    names.sort_unstable();
    if names.windows(2).any(|w| w[0] == w[1]) {
        return Err("two entries share a name".to_string());
    }
    Ok(())
}

/// How far an opened package is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// Opened, held to its limits, checked, and asked for its proposals,
    /// geometry and styles.
    Check,
    /// All of that, then the look of its nodes traced, the fixes its report
    /// offers applied, saved, opened again and undone.
    Fix,
}

/// Open the bytes as a package under `limits` and take the engine through
/// what a caller can ask of an opened document. Nothing here may panic,
/// whatever the bytes are; an `Err` is a limit or a contract seen broken.
pub fn drive(bytes: &[u8], limits: &Limits, depth: Depth) -> Result<Fate, String> {
    let mut session = match Session::open_with(bytes, None, limits) {
        Ok(session) => session,
        Err(error) => {
            if error.message.is_empty() {
                return Err(format!("{:?} was refused without a reason", error.code));
            }
            return Ok(Fate::Refused(error.code));
        },
    };
    within(session.package(), bytes.len(), limits)?;

    let report = session.check();
    serde_json::to_string(&report).map_err(|e| format!("the report is not JSON: {e}"))?;
    serde_json::to_string(session.snapshot())
        .map_err(|e| format!("the snapshot is not JSON: {e}"))?;
    let _ = session.proposals();
    let _ = session.geometry();
    let _ = session.style_sheet();
    let _ = session.state();
    let _ = session.write_block();
    let _ = session.package().problems();
    if depth == Depth::Check {
        return Ok(Fate::Opened);
    }
    let ids: Vec<String> = session
        .snapshot()
        .nodes
        .iter()
        .take(24)
        .map(|n| n.id.clone())
        .collect();
    for id in &ids {
        let _ = session.style_trace(id);
    }
    for reference in ["A1", "B1", "B2", "A3"] {
        let _ = session.cell(0, reference);
        let _ = session.style_trace_cell(0, reference);
    }

    // Up to three of the fixes the report offers, with a value where the
    // fix waits for one.
    let offered: Vec<_> = report
        .findings
        .iter()
        .flat_map(|f| f.fix.operations.iter())
        .take(3)
        .cloned()
        .collect();
    for mut operation in offered {
        if let Some(value) = operation.value.as_object_mut() {
            for (key, slot) in value.iter_mut() {
                if slot.as_str() == Some("") {
                    *slot = Value::String(
                        if key == "language" { "en-GB" } else { "Report" }.to_string(),
                    );
                }
            }
        }
        let set = session.change_set(vec![operation]);
        if let Ok(result) = session.apply(&set) {
            if result.committed {
                let saved = session
                    .bytes()
                    .map_err(|e| format!("a committed change could not be saved: {e:?}"))?;
                // What was saved is a package this reader opens again.
                Session::open(&saved, None)
                    .map_err(|e| format!("a saved package was refused: {e:?}"))?;
                let _ = session.check();
            }
        }
    }
    let _ = session.undo();
    let _ = session.redo();
    Ok(Fate::Opened)
}

/// A value of a type the schema does not expect at that place, or at the
/// edge of what it does.
fn odd_value(choose: &mut impl Choose) -> Value {
    match choose.below(14) {
        0 => Value::Null,
        1 => Value::Bool(choose.below(2) == 0),
        2 => serde_json::json!(-1),
        3 => serde_json::json!(0),
        4 => serde_json::json!(u64::MAX),
        5 => serde_json::json!(i64::MIN),
        6 => serde_json::json!(1e308),
        7 => serde_json::json!(-1e-308),
        8 => Value::String(String::new()),
        9 => Value::String(VALUES[choose.below(VALUES.len())].to_string()),
        10 => Value::String("\u{1F600}".repeat(1 + choose.below(40))),
        11 => Value::String("a\u{0301}\u{d7ff}\u{10000}é ".repeat(1 + choose.below(300))),
        12 => Value::Array(Vec::new()),
        _ => serde_json::json!({}),
    }
}

fn count(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(count).sum(),
        Value::Object(map) => map.values().map(count).sum(),
        _ => 0,
    }
}

fn visit(value: &mut Value, at: &mut usize, choose: &mut impl Choose) -> bool {
    if *at == 0 {
        match (choose.below(6), &mut *value) {
            // Take a member away, or say an item twice.
            (0, Value::Object(map)) if !map.is_empty() => {
                let key = map.keys().nth(choose.below(map.len())).cloned();
                if let Some(key) = key {
                    map.remove(&key);
                }
            },
            (0 | 1, Value::Array(items)) if !items.is_empty() => {
                let item = items[choose.below(items.len())].clone();
                let times = 1 + choose.below(40);
                items.extend(std::iter::repeat_n(item, times));
            },
            (2, Value::Array(items)) => items.clear(),
            (2, Value::Number(n)) => {
                let f = n.as_f64().unwrap_or(0.0);
                *value = serde_json::json!(-f * 1e9);
            },
            (3, Value::String(s)) => {
                let cut = choose.below(s.chars().count() + 1);
                *s = s.chars().take(cut).collect();
            },
            _ => *value = odd_value(choose),
        }
        return true;
    }
    *at -= 1;
    match value {
        Value::Array(items) => items.iter_mut().any(|v| visit(v, at, choose)),
        Value::Object(map) => map.values_mut().any(|v| visit(v, at, choose)),
        _ => false,
    }
}

/// Change one value somewhere in a JSON document: its type, its size, or
/// whether it is there at all.
pub fn mutate_json(value: &mut Value, choose: &mut impl Choose) {
    let mut at = choose.below(count(value));
    visit(value, &mut at, choose);
}

/// Hand a document and capabilities to the host rules. Whatever the text
/// is, the answer is JSON or an error with a code and a sentence.
pub fn drive_host(doc: &str, capabilities: &str, level: &str) -> Result<bool, String> {
    match host::check_json(doc, capabilities, level) {
        Ok(text) => {
            let result: Value =
                serde_json::from_str(&text).map_err(|e| format!("the result is not JSON: {e}"))?;
            if !result["findings"].is_array() || !result["rules"].is_array() {
                return Err("the result has no findings or no rules".to_string());
            }
            Ok(true)
        },
        Err(error) => {
            if error.code.is_empty() || error.message.is_empty() {
                return Err("an error without a code or a sentence".to_string());
            }
            Ok(false)
        },
    }
}
