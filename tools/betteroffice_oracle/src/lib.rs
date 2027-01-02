// SPDX-License-Identifier: MIT OR Apache-2.0
//! Test-only oracle: what `rs_office_a11y` reports for theme, colour and
//! style resolution, and what its patcher leaves behind, cross-checked
//! against the independent BetterOffice implementation.
//!
//! Nothing in this crate is shipped. BetterOffice is read through its
//! parsers and its fidelity tools only; its writers are exercised in one
//! place, `tests/serializer_defects.rs`, to record why they are not used
//! for remediation.
//!
//! The synthetic packages below are copies of the builders in
//! `crates/rs_office_a11y/tests/style.rs` and `tests/a11y.rs`, so both
//! implementations read byte-identical input whose every value is known.

use std::io::{Cursor, Write};

pub mod fixtures {
    use super::*;

    pub const CT: &str = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#;
    pub const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    pub const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    pub const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    pub const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
    pub const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
    pub const PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 1, 2, 3, 0xff, 0xfe,
    ];

    pub fn zip(parts: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut w = zip::write::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        for (name, data) in parts {
            w.start_file(*name, options).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    fn zip_text(parts: &[(&str, String)]) -> Vec<u8> {
        let owned: Vec<(&str, Vec<u8>)> = parts
            .iter()
            .map(|(n, d)| (*n, d.clone().into_bytes()))
            .collect();
        zip(&owned)
    }

    pub fn rels(entries: &[(&str, &str, &str)]) -> String {
        let body: String = entries
            .iter()
            .map(|(id, kind, target)| {
                format!(r#"<Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"/>"#)
            })
            .collect();
        format!(r#"<Relationships xmlns="{REL_NS}">{body}</Relationships>"#)
    }

    /// The theme part of `tests/style.rs`: the 2013 Office palette with the
    /// older dk2/lt2 pair, so a parser that falls back to its built-in
    /// defaults for those two slots is caught.
    pub fn theme() -> String {
        format!(
            r#"<a:theme xmlns:a="{A}" name="T"><a:themeElements><a:clrScheme name="c"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F497D"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="f"><a:majorFont><a:latin typeface="Calibri Light"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#
        )
    }

    /// `docx()` of `tests/style.rs`: a Heading1 paragraph with a direct 20 pt
    /// run, a plain paragraph and a patterned-shading run.
    pub fn style_docx() -> Vec<u8> {
        let document = format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:rPr><w:sz w:val="40"/></w:rPr><w:t>Annual report</w:t></w:r></w:p><w:p><w:r><w:t>Plain body text.</w:t></w:r></w:p><w:p><w:r><w:rPr><w:shd w:val="pct25" w:fill="FFFF00"/></w:rPr><w:t>Patterned</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#
        );
        let styles = format!(
            r#"<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi"/><w:sz w:val="22"/><w:lang w:val="en-GB"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:pPr><w:jc w:val="left"/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/><w:spacing w:before="240" w:after="0"/></w:pPr><w:rPr><w:rFonts w:asciiTheme="majorHAnsi"/><w:b/><w:color w:val="2F5496" w:themeColor="accent1" w:themeShade="BF"/><w:sz w:val="32"/></w:rPr></w:style></w:styles>"#
        );
        zip_text(&[
            (
                "[Content_Types].xml",
                format!(
                    r#"{CT}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#
                ),
            ),
            ("_rels/.rels", rels(&[("rId1", "officeDocument", "word/document.xml")])),
            ("word/document.xml", document),
            (
                "word/_rels/document.xml.rels",
                rels(&[
                    ("rId1", "styles", "styles.xml"),
                    ("rId2", "theme", "theme/theme1.xml"),
                ]),
            ),
            ("word/styles.xml", styles),
            ("word/theme/theme1.xml", theme()),
        ])
    }

    fn sp(
        id: u32,
        name: &str,
        ph: &str,
        frame: [i64; 4],
        rot: i64,
        body: &str,
        extra: &str,
    ) -> String {
        let rot = if rot == 0 {
            String::new()
        } else {
            format!(r#" rot="{rot}""#)
        };
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"/><p:cNvSpPr/><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:spPr><a:xfrm{rot}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm>{extra}</p:spPr>{body}</p:sp>"#,
            frame[0], frame[1], frame[2], frame[3]
        )
    }

    /// `pptx()` of `tests/style.rs`: a title placeholder whose look comes from
    /// the layout (40 pt, centred) and the master (bold, `tx2`, `+mj-lt`), a
    /// text box with a `tx1` colour adjusted by lumMod/lumOff, a turned box
    /// and a group.
    pub fn style_pptx() -> Vec<u8> {
        let text = |rpr: &str, t: &str| {
            format!(
                r#"<p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"{rpr}</a:rPr><a:t>{t}</a:t></a:r></a:p></p:txBody>"#
            )
        };
        let title = sp(
            2,
            "Title 1",
            r#"<p:ph type="title"/>"#,
            [457200, 274638, 8229600, 1143000],
            0,
            &text(">", "Results"),
            "",
        );
        let boxed = sp(
            3,
            "Box",
            "",
            [1270000, 2540000, 2540000, 1270000],
            0,
            &text(
                r#" sz="1400"><a:solidFill><a:schemeClr val="tx1"><a:lumMod val="50000"/><a:lumOff val="50000"/></a:schemeClr></a:solidFill>"#,
                "Grey note",
            ),
            r#"<a:gradFill/>"#,
        );
        let over = sp(
            4,
            "Over",
            "",
            [2540000, 2540000, 2540000, 1270000],
            5400000,
            &text(">", "Turned"),
            r#"<a:solidFill><a:srgbClr val="FFC000"/></a:solidFill>"#,
        );
        let group = format!(
            r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="5" name="Group"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="6350000" y="5842000"/><a:ext cx="2540000" cy="1270000"/><a:chOff x="0" y="0"/><a:chExt cx="5080000" cy="2540000"/></a:xfrm></p:grpSpPr>{}</p:grpSp>"#,
            sp(
                6,
                "Inner",
                "",
                [2540000, 1270000, 2540000, 1270000],
                0,
                &text(">", "Inside"),
                ""
            )
        );
        let tree = |shapes: &str| {
            format!(
                r#"<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld>"#
            )
        };
        let ns = format!(r#"xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{REL}""#);
        let layout_title = sp(
            2,
            "Title",
            r#"<p:ph type="title"/>"#,
            [457200, 274638, 8229600, 1143000],
            0,
            r#"<p:txBody><a:bodyPr/><a:lstStyle><a:lvl1pPr algn="ctr"><a:defRPr sz="4000"/></a:lvl1pPr></a:lstStyle><a:p/></p:txBody>"#,
            "",
        );
        let master = format!(
            r#"<p:sldMaster {ns}>{}<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:txStyles><p:titleStyle><a:lvl1pPr algn="l"><a:defRPr sz="4400" b="1"><a:solidFill><a:schemeClr val="tx2"/></a:solidFill><a:latin typeface="+mj-lt"/></a:defRPr></a:lvl1pPr></p:titleStyle><p:bodyStyle><a:lvl1pPr><a:defRPr sz="3200"/></a:lvl1pPr></p:bodyStyle><p:otherStyle><a:lvl1pPr><a:defRPr sz="1800"><a:latin typeface="+mn-lt"/></a:defRPr></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>"#,
            tree(&sp(
                2,
                "Title",
                r#"<p:ph type="title"/>"#,
                [457200, 274638, 8229600, 1143000],
                0,
                r#"<p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody>"#,
                ""
            ))
        );
        zip_text(&[
            (
                "[Content_Types].xml",
                format!(
                    r#"{CT}<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/></Types>"#
                ),
            ),
            ("_rels/.rels", rels(&[("rId1", "officeDocument", "ppt/presentation.xml")])),
            (
                "ppt/presentation.xml",
                format!(
                    r#"<p:presentation {ns}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId2"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/><p:defaultTextStyle><a:lvl1pPr><a:defRPr sz="1200" lang="en-GB"/></a:lvl1pPr></p:defaultTextStyle></p:presentation>"#
                ),
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                rels(&[
                    ("rId1", "slide", "slides/slide1.xml"),
                    ("rId2", "slideMaster", "slideMasters/slideMaster1.xml"),
                ]),
            ),
            (
                "ppt/slides/slide1.xml",
                format!(r#"<p:sld {ns}>{}</p:sld>"#, tree(&format!("{boxed}{over}{title}{group}"))),
            ),
            (
                "ppt/slides/_rels/slide1.xml.rels",
                rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml")]),
            ),
            (
                "ppt/slideLayouts/slideLayout1.xml",
                format!(r#"<p:sldLayout {ns}>{}</p:sldLayout>"#, tree(&layout_title)),
            ),
            (
                "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
                rels(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")]),
            ),
            ("ppt/slideMasters/slideMaster1.xml", master),
            (
                "ppt/slideMasters/_rels/slideMaster1.xml.rels",
                rels(&[("rId1", "theme", "../theme/theme1.xml")]),
            ),
            ("ppt/theme/theme1.xml", theme()),
        ])
    }

    /// `xlsx()` of `tests/style.rs`: three formatted cells, a styles part
    /// and the same theme part.
    pub fn style_xlsx() -> Vec<u8> {
        const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        let styles = format!(
            r#"<styleSheet xmlns="{S}"><numFmts count="1"><numFmt numFmtId="164" formatCode="0.0%"/></numFmts><fonts count="2"><font><sz val="11"/><color theme="1"/><name val="Calibri"/></font><font><b/><sz val="14"/><color theme="4" tint="-0.249977111117893"/><name val="Calibri"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFF2CC"/></patternFill></fill></fills><borders count="1"><border><left/><right/><top/><bottom style="thin"/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="164" fontId="1" fillId="2" borderId="0" xfId="0" applyFont="1"><alignment horizontal="center" wrapText="1"/></xf><xf numFmtId="0" fontId="0" fillId="1" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#
        );
        let sheet = format!(
            r#"<worksheet xmlns="{S}"><sheetData><row r="1"><c r="A1" s="1" t="inlineStr"><is><t>Share</t></is></c><c r="B1" t="inlineStr"><is><t>Plain</t></is></c><c r="C1" s="2" t="inlineStr"><is><t>Dotted</t></is></c></row></sheetData><conditionalFormatting sqref="A1:A9"><cfRule type="cellIs" priority="1" operator="greaterThan"><formula>1</formula></cfRule></conditionalFormatting></worksheet>"#
        );
        zip_text(&[
            (
                "[Content_Types].xml",
                format!(
                    r#"{CT}<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#
                ),
            ),
            ("_rels/.rels", rels(&[("rId1", "officeDocument", "xl/workbook.xml")])),
            (
                "xl/workbook.xml",
                format!(
                    r#"<workbook xmlns="{S}" xmlns:r="{REL}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#
                ),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                rels(&[
                    ("rId1", "worksheet", "worksheets/sheet1.xml"),
                    ("rId2", "styles", "styles.xml"),
                    ("rId3", "theme", "theme/theme1.xml"),
                ]),
            ),
            ("xl/worksheets/sheet1.xml", sheet),
            ("xl/styles.xml", styles),
            ("xl/theme/theme1.xml", theme()),
        ])
    }

    const CT_HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Default Extension="bin" ContentType="application/octet-stream"/>"#;

    fn rels_bytes(entries: &[(&str, &str, &str)]) -> Vec<u8> {
        let body: String = entries
            .iter()
            .map(|(id, kind, target)| {
                format!(r#"<Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"/>"#)
            })
            .collect();
        format!(r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}">{body}</Relationships>"#).into_bytes()
    }

    fn picture(doc_pr_id: u32, name: &str) -> String {
        format!(
            r#"<w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><wp:docPr id="{doc_pr_id}" name="{name}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="{name}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId2"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
        )
    }

    /// `docx(heading_style)` of `tests/a11y.rs`: repeated text, one image
    /// placed four times, mixed run formatting, a table, markup the engine
    /// does not model (`x:unknown`, `x:keep`), and parts it does not read.
    pub fn a11y_docx(heading_style: bool) -> Vec<u8> {
        let body = format!(
            r#"<w:p><w:r><w:t>Repeated line</w:t></w:r>{p1}</w:p><w:p><w:r><w:t>Repeated line</w:t></w:r>{p2}</w:p><w:p x:keep="yes"><w:r><w:rPr><w:b/><w:sz w:val="36"/></w:rPr><w:t>Budget overview</w:t></w:r><x:unknown mode="1"><x:inner>kept</x:inner></x:unknown></w:p><w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Hello </w:t></w:r><w:r><w:rPr><w:i/><w:color w:val="C00000"/></w:rPr><w:t>world</w:t></w:r></w:p><w:p>{p7}{p7b}</w:p><w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tr><w:tc><w:p><w:r><w:t>Name</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Total</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>1</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:sectPr/>"#,
            p1 = picture(1, "Picture 1"),
            p2 = picture(2, "Picture 2"),
            p7 = picture(7, "Twin"),
            p7b = picture(7, "Twin"),
        );
        let document = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{W}" xmlns:r="{REL}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="{A}" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:x="urn:example:extension"><w:body>{body}</w:body></w:document>"#
        );
        let heading = if heading_style {
            r#"<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:color w:val="2F5496"/><w:sz w:val="26"/></w:rPr></w:style>"#
        } else {
            ""
        };
        let styles = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:sz w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>{heading}</w:styles>"#
        );
        zip(&[
            (
                "[Content_Types].xml",
                format!(r#"{CT_HEAD}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#).into_bytes(),
            ),
            ("_rels/.rels", rels_bytes(&[("rId1", "officeDocument", "word/document.xml")])),
            ("word/document.xml", document.into_bytes()),
            ("word/_rels/document.xml.rels", rels_bytes(&[("rId1", "styles", "styles.xml"), ("rId2", "image", "media/image1.png"), ("rId3", "customXml", "../customXml/item1.xml")])),
            ("word/styles.xml", styles.into_bytes()),
            ("word/media/image1.png", PNG.to_vec()),
            ("customXml/item1.xml", br#"<?xml version="1.0"?><root xmlns="urn:example:data"><!-- not read --><v a='1'>x</v></root>"#.to_vec()),
            ("word/embeddings/blob.bin", vec![0, 159, 146, 150, 255, 0, 13, 10]),
        ])
    }

    pub const DECORATIVE_URI: &str = "{C183D7F6-B498-43B3-948B-1728B52AA6E4}";
    pub const ADEC: &str = "http://schemas.microsoft.com/office/drawing/2017/decorative";

    /// A document written for the serializer tests: one picture whose
    /// `wp:docPr` carries both `descr` and `title`, and one marked
    /// decorative the way Word 2019+ writes it (the `adec:decorative`
    /// extension; no `hidden` attribute, so the picture is visible).
    pub fn pictures_docx() -> Vec<u8> {
        let pic = |id: u32, doc_pr: &str| {
            format!(
                r#"<w:p><w:r><w:t>Before {id}</w:t></w:r><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="914400" cy="914400"/>{doc_pr}<wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{id}" name="Picture {id}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId2"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
            )
        };
        let described =
            r#"<wp:docPr id="1" name="Picture 1" descr="A bar chart of revenue" title="Revenue chart"/>"#;
        let decorative = format!(
            r#"<wp:docPr id="2" name="Picture 2"><a:extLst><a:ext uri="{DECORATIVE_URI}"><adec:decorative xmlns:adec="{ADEC}" val="1"/></a:ext></a:extLst></wp:docPr>"#
        );
        let document = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="{W}" xmlns:r="{REL}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="{A}" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>{}{}<w:sectPr/></w:body></w:document>"#,
            pic(1, described),
            pic(2, &decorative)
        );
        zip(&[
            (
                "[Content_Types].xml",
                format!(r#"{CT_HEAD}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#).into_bytes(),
            ),
            ("_rels/.rels", rels_bytes(&[("rId1", "officeDocument", "word/document.xml")])),
            ("word/document.xml", document.into_bytes()),
            ("word/_rels/document.xml.rels", rels_bytes(&[("rId2", "image", "media/image1.png")])),
            ("word/media/image1.png", PNG.to_vec()),
        ])
    }
}

/// A small fixed-width table on stdout, so a run shows what was compared.
pub fn print_table(title: &str, header: &[&str], rows: &[Vec<String>]) {
    let mut widths: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i < widths.len() {
                widths[i] = widths[i].max(cell.chars().count());
            }
        }
    }
    let line = |cells: Vec<String>| {
        cells
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{c:<w$}", w = widths.get(i).copied().unwrap_or(0)))
            .collect::<Vec<_>>()
            .join(" | ")
    };
    println!("\n== {title}");
    println!("{}", line(header.iter().map(|h| (*h).to_string()).collect()));
    println!(
        "{}",
        widths
            .iter()
            .map(|w| "-".repeat(*w))
            .collect::<Vec<_>>()
            .join("-+-")
    );
    for row in rows {
        println!("{}", line(row.clone()));
    }
}

/// The verdict of one comparison.
pub fn verdict<T: PartialEq>(ours: &Option<T>, theirs: &Option<T>) -> &'static str {
    match (ours, theirs) {
        (None, None) => "agree (absent in both)",
        (_, None) => "not covered",
        (Some(a), Some(b)) if a == b => "agree",
        _ => "DIFFER",
    }
}

pub mod colour {
    use ooxml_drawingml::{ColorTransform, ColorValue, resolve_color_value_to_hex_with_theme};

    /// Parse `RRGGBB` (with or without `#`).
    pub fn rgb(hex: &str) -> [i32; 3] {
        let h = hex.trim_start_matches('#');
        let c = |i: usize| i32::from_str_radix(&h[i..i + 2], 16).unwrap();
        [c(0), c(2), c(4)]
    }

    /// The largest per-channel difference between two colours.
    pub fn distance(a: &str, b: &str) -> i32 {
        let (a, b) = (rgb(a), rgb(b));
        (0..3).map(|i| (a[i] - b[i]).abs()).max().unwrap()
    }

    /// Our engine: `style::adjust`, transforms as fractions of one.
    pub fn ours(hex: &str, transforms: &[(&str, f64)]) -> String {
        let list: Vec<(String, f64)> = transforms
            .iter()
            .map(|(n, v)| ((*n).to_string(), *v))
            .collect();
        let (out, unknown) = rs_office_a11y::style::adjust(hex, &list).expect("a six-digit colour");
        assert!(unknown.is_empty(), "our engine does not know {unknown:?}");
        out
    }

    /// BetterOffice, DrawingML path: an `a:srgbClr` with ordered child
    /// transforms, built through the same `ColorTransform::from_xml` its
    /// parsers call (values in 1000ths of a percent), resolved by
    /// `resolve_color_value_to_hex_with_theme`.
    pub fn theirs_drawingml(hex: &str, transforms: &[(&str, f64)]) -> Option<String> {
        let mut list = Vec::new();
        for (name, fraction) in transforms {
            let raw = format!("{}", (fraction * 100_000.0).round() as i64);
            list.push(ColorTransform::from_xml(name, Some(&raw))?);
        }
        let color = ColorValue {
            rgb: Some(hex.to_string()),
            transforms: list,
            ..ColorValue::default()
        };
        resolve_color_value_to_hex_with_theme(Some(&color), None)
            .map(|h| h.trim_start_matches('#').to_string())
    }

    /// BetterOffice, WordprocessingML path: `w:themeTint` / `w:themeShade`
    /// as the two-digit hex byte Word writes.
    pub fn theirs_wordprocessing(hex: &str, name: &str, byte: u8) -> Option<String> {
        let modifier = format!("{byte:02X}");
        let color = ColorValue {
            rgb: Some(hex.to_string()),
            theme_tint: (name == "tint").then(|| modifier.clone()),
            theme_shade: (name == "shade").then(|| modifier.clone()),
            ..ColorValue::default()
        };
        resolve_color_value_to_hex_with_theme(Some(&color), None)
            .map(|h| h.trim_start_matches('#').to_string())
    }
}

pub mod themes {
    use docx_parse::{ParseBudget, ParseLimits};

    pub const SLOTS: [&str; 12] = [
        "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "hlink", "folHlink",
    ];

    /// BetterOffice reading one theme part (`docx_parse::parse_theme`; a
    /// theme part is the same DrawingML in all three formats).
    pub fn theirs(xml: &[u8], part: &str) -> Result<ooxml_drawingml::Theme, String> {
        let limits = ParseLimits::default();
        let mut budget = ParseBudget::new(&limits);
        docx_parse::parse_theme(Some(xml), part, &mut budget).map_err(|e| e.to_string())
    }

    /// Every theme part of a package, in name order.
    pub fn parts(package: &rs_office_a11y::Package) -> Vec<String> {
        let mut names: Vec<String> = package
            .names()
            .filter(|n| n.contains("/theme/") && n.ends_with(".xml") && !n.contains("_rels"))
            .map(str::to_string)
            .collect();
        names.sort();
        names
    }

    /// One row per slot and font: `[what, ours, theirs, verdict]`.
    pub fn compare(package: &rs_office_a11y::Package, part: &str) -> Result<Vec<Vec<String>>, String> {
        let ours = rs_office_a11y::style::theme(package, part);
        let bytes = package.get(part).ok_or_else(|| format!("no part {part}"))?;
        let theirs = theirs(bytes, part)?;
        let mut rows = Vec::new();
        for slot in SLOTS {
            let a = ours.colors.get(slot).cloned();
            let b = theirs.color_scheme.get(slot).map(str::to_uppercase);
            rows.push(vec![
                slot.to_string(),
                a.clone().unwrap_or_else(|| "(absent)".into()),
                b.clone().unwrap_or_else(|| "(absent)".into()),
                super::verdict(&a, &b).to_string(),
            ]);
        }
        for (label, a, b) in [
            ("majorFont latin", ours.major_font.clone(), theirs.font_scheme.major_font.latin.clone()),
            ("minorFont latin", ours.minor_font.clone(), theirs.font_scheme.minor_font.latin.clone()),
        ] {
            // An empty typeface states no font: the same as none at all.
            let b = Some(b).filter(|t| !t.is_empty());
            rows.push(vec![
                label.to_string(),
                a.clone().unwrap_or_else(|| "(absent)".into()),
                b.clone().unwrap_or_else(|| "(absent)".into()),
                super::verdict(&a, &b).to_string(),
            ]);
        }
        Ok(rows)
    }
}
