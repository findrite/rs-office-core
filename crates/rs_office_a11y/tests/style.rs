// SPDX-License-Identifier: MIT OR Apache-2.0
//! The style chain and the position report, on synthetic packages whose
//! every value is known: what is in effect, which level states it, what it
//! overrides, what is a theme reference, and what is honestly not known.

use std::io::{Cursor, Write};

use rs_office_a11y::{NodeKind, Session, geometry, style};
use serde_json::{Value, json};

const CT: &str = r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#;
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

fn zip(parts: &[(&str, String)]) -> Vec<u8> {
    let mut w = zip::write::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in parts {
        w.start_file(*name, options).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn rels(entries: &[(&str, &str, &str)]) -> String {
    let body: String = entries
        .iter()
        .map(|(id, kind, target)| {
            format!(r#"<Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"/>"#)
        })
        .collect();
    format!(r#"<Relationships xmlns="{REL_NS}">{body}</Relationships>"#)
}

fn theme() -> String {
    format!(
        r#"<a:theme xmlns:a="{A}" name="T"><a:themeElements><a:clrScheme name="c"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F497D"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="f"><a:majorFont><a:latin typeface="Calibri Light"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#
    )
}

fn prop<'a>(trace: &'a style::StyleTrace, name: &str) -> &'a style::Computed {
    trace
        .properties
        .iter()
        .find(|p| p.name == name)
        .unwrap_or_else(|| {
            panic!(
                "no {name} in {:?}",
                trace.properties.iter().map(|p| &p.name).collect::<Vec<_>>()
            )
        })
}

fn docx() -> Vec<u8> {
    let document = format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:rPr><w:sz w:val="40"/></w:rPr><w:t>Annual report</w:t></w:r></w:p><w:p><w:r><w:t>Plain body text.</w:t></w:r></w:p><w:p><w:r><w:rPr><w:shd w:val="pct25" w:fill="FFFF00"/></w:rPr><w:t>Patterned</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#
    );
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi"/><w:sz w:val="22"/><w:lang w:val="en-GB"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:pPr><w:jc w:val="left"/></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/><w:spacing w:before="240" w:after="0"/></w:pPr><w:rPr><w:rFonts w:asciiTheme="majorHAnsi"/><w:b/><w:color w:val="2F5496" w:themeColor="accent1" w:themeShade="BF"/><w:sz w:val="32"/></w:rPr></w:style></w:styles>"#
    );
    zip(&[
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

#[test]
fn a_word_paragraph_reports_each_value_with_the_level_that_states_it() {
    let session = Session::open(&docx(), None).unwrap();
    let paragraphs: Vec<_> = session
        .snapshot()
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Paragraph)
        .collect();
    let heading = style::trace(session.package(), session.snapshot(), &paragraphs[0].id).unwrap();
    assert_eq!(
        heading.levels,
        [
            "direct",
            "paragraphStyle:Heading1",
            "paragraphStyle:Normal",
            "documentDefaults"
        ]
    );

    // Stated on the run; the style's 16 pt and the default 11 pt are what it overrides.
    let size = prop(&heading, "font.sizePt");
    assert_eq!(
        (size.state.as_str(), size.value.clone(), size.unit),
        ("explicit", Some(json!(20.0)), Some("pt"))
    );
    assert_eq!(
        size.overrides
            .iter()
            .map(|o| (o.level.as_str(), o.value.clone()))
            .collect::<Vec<_>>(),
        [
            ("paragraphStyle", json!(16.0)),
            ("documentDefaults", json!(11.0))
        ]
    );

    // From the style, by theme reference, with the colour Word itself stored for it.
    let color = prop(&heading, "font.color");
    assert_eq!(color.state, "inherited");
    let source = color.source.as_ref().unwrap();
    assert_eq!(
        (source.level.as_str(), source.style.as_deref(), source.part.as_str()),
        ("paragraphStyle", Some("Heading1"), "word/styles.xml")
    );
    let reference = source.theme.as_ref().expect("the theme reference is kept");
    assert_eq!((reference.name.as_str(), reference.slot.as_str()), ("accent1", "accent1"));
    assert_eq!(reference.transforms, [("wordShade".to_string(), 191.0 / 255.0)]);
    assert_eq!(color.value, Some(json!("2F5496")));

    let family = prop(&heading, "font.family");
    assert_eq!(family.value, Some(json!("Calibri Light")));
    assert_eq!(family.source.as_ref().unwrap().theme.as_ref().unwrap().slot, "majorFont");
    assert_eq!(family.overrides[0].value, json!("Calibri"));

    assert_eq!(prop(&heading, "font.bold").value, Some(json!(true)));
    assert_eq!(prop(&heading, "paragraph.outlineLevel").value, Some(json!(1)));
    assert_eq!(
        prop(&heading, "paragraph.alignment")
            .source
            .as_ref()
            .unwrap()
            .style
            .as_deref(),
        Some("Normal")
    );
    assert_eq!(prop(&heading, "paragraph.spacingBeforePt").value, Some(json!(12.0)));
    assert_eq!(prop(&heading, "paragraph.spacingAfterPt").value, Some(json!(0.0)));
    assert_eq!(
        prop(&heading, "paragraph.lineSpacing").value,
        Some(json!({"multiple": 259.0 / 240.0}))
    );
    assert_eq!(prop(&heading, "language").value, Some(json!("en-GB")));

    // The body paragraph names no style: the default one applies and says so.
    let body = style::trace(session.package(), session.snapshot(), &paragraphs[1].id).unwrap();
    assert_eq!(body.levels, ["direct", "paragraphStyle:Normal", "documentDefaults"]);
    assert_eq!(prop(&body, "font.sizePt").state, "inherited");
    assert!(
        body.notes
            .iter()
            .any(|n| n.contains("default paragraph style 'Normal'"))
    );
    // Nothing in the file states a colour or bold for it.
    assert_eq!(prop(&body, "font.color").state, "absent");
    assert_eq!(prop(&body, "font.bold").value, None);
}

#[test]
fn a_value_in_a_form_that_is_not_resolved_is_unknown_and_never_the_next_level_down() {
    let session = Session::open(&docx(), None).unwrap();
    let patterned = session
        .snapshot()
        .nodes
        .iter()
        .find(|n| n.text.as_deref() == Some("Patterned"))
        .unwrap();
    let trace = style::trace(session.package(), session.snapshot(), &patterned.id).unwrap();
    let shading = prop(&trace, "text.shading");
    assert_eq!(
        (shading.state.as_str(), shading.value.clone(), shading.confidence),
        ("unknown", None, "low")
    );
    assert!(trace.notes.iter().any(|n| n.contains("pct25")), "{:?}", trace.notes);
}

#[test]
fn the_style_sheet_lists_each_style_with_what_it_states_itself() {
    let sheet = style::sheet(&rs_office_a11y::Package::read(&docx()).unwrap()).unwrap();
    assert_eq!(sheet.theme.colors["accent1"], "4472C4");
    assert_eq!(sheet.theme.minor_font.as_deref(), Some("Calibri"));
    let heading = sheet.styles.iter().find(|s| s.id == "Heading1").unwrap();
    assert_eq!(
        (heading.name.as_str(), heading.based_on.as_deref(), heading.default),
        ("heading 1", Some("Normal"), false)
    );
    // Its own statements only: the alignment it inherits from Normal is not among them.
    assert!(
        heading
            .properties
            .iter()
            .all(|p| p.raw != r#"<w:jc w:val="left"/>"#)
    );
    assert!(
        sheet
            .styles
            .iter()
            .find(|s| s.id == "Normal")
            .unwrap()
            .default
    );
    assert_eq!(
        sheet
            .defaults
            .iter()
            .filter(|d| d.value == json!(11.0))
            .count(),
        1
    );
}

fn sp(id: u32, name: &str, ph: &str, frame: [i64; 4], rot: i64, body: &str, extra: &str) -> String {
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

fn pptx() -> Vec<u8> {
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
    zip(&[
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

fn by_text<'a>(session: &'a Session, text: &str) -> &'a rs_office_a11y::Node {
    session
        .snapshot()
        .nodes
        .iter()
        .find(|n| n.text.as_deref() == Some(text) && n.kind != NodeKind::Paragraph)
        .unwrap_or_else(|| panic!("no node with the text {text}"))
}

#[test]
fn a_slide_title_takes_its_look_from_layout_then_master() {
    let session = Session::open(&pptx(), None).unwrap();
    let title =
        style::trace(session.package(), session.snapshot(), &by_text(&session, "Results").id)
            .unwrap();
    assert_eq!(
        title.levels,
        [
            "direct",
            "layoutPlaceholder:title",
            "masterPlaceholder:title",
            "masterTextStyles:titleStyle",
            "presentationDefaults"
        ]
    );
    // The layout's 40 pt is nearer than the master's 44 pt and the presentation's 12 pt.
    let size = prop(&title, "font.sizePt");
    assert_eq!((size.state.as_str(), size.value.clone()), ("inherited", Some(json!(40.0))));
    assert_eq!(size.source.as_ref().unwrap().part, "ppt/slideLayouts/slideLayout1.xml");
    assert_eq!(
        size.overrides
            .iter()
            .map(|o| o.value.clone())
            .collect::<Vec<_>>(),
        [json!(44.0), json!(12.0)]
    );
    assert_eq!(prop(&title, "paragraph.alignment").value, Some(json!("ctr")));
    // tx2 goes through the master's colour map to dk2.
    let color = prop(&title, "font.color");
    assert_eq!(color.value, Some(json!("1F497D")));
    assert_eq!(color.source.as_ref().unwrap().theme.as_ref().unwrap().slot, "dk2");
    assert_eq!(prop(&title, "font.family").value, Some(json!("Calibri Light")));
    assert_eq!(prop(&title, "font.bold").value, Some(json!(true)));
    // The run's own language wins over the presentation default.
    let language = prop(&title, "language");
    assert_eq!(
        (language.state.as_str(), language.value.clone()),
        ("explicit", Some(json!("en-US")))
    );
}

#[test]
fn a_text_box_resolves_a_theme_colour_with_its_adjustments_and_admits_a_gradient() {
    let session = Session::open(&pptx(), None).unwrap();
    let trace =
        style::trace(session.package(), session.snapshot(), &by_text(&session, "Grey note").id)
            .unwrap();
    // tx1 is black; 50% of its lightness plus 50% is mid grey.
    let color = prop(&trace, "font.color");
    assert_eq!(color.value, Some(json!("808080")));
    let reference = color.source.as_ref().unwrap().theme.as_ref().unwrap();
    assert_eq!(
        (reference.name.as_str(), reference.slot.as_str(), reference.transforms.len()),
        ("tx1", "dk1", 2)
    );
    assert_eq!(prop(&trace, "font.sizePt").value, Some(json!(14.0)));
    let fill = prop(&trace, "fill.color");
    assert_eq!((fill.state.as_str(), fill.value.clone()), ("unknown", None));
    // The family comes from far up the chain, where two levels could apply.
    let family = prop(&trace, "font.family");
    assert_eq!((family.value.clone(), family.confidence), (Some(json!("Calibri")), "medium"));
    assert!(trace.notes.iter().any(|n| n.contains("otherStyle")));
}

#[test]
fn positions_are_reported_in_emu_and_points_with_rotation_groups_and_overlaps() {
    let session = Session::open(&pptx(), None).unwrap();
    let report = geometry::report(session.snapshot());
    assert_eq!(report.coverage, "frames");
    let slide = &report.slides[0];
    assert_eq!(slide.size_pt, Some([720.0, 540.0]));
    let find = |label: &str| {
        slide
            .objects
            .iter()
            .find(|o| o.label == label)
            .unwrap_or_else(|| panic!("no {label}"))
    };

    let note = find("Grey note");
    assert_eq!(note.source_unit, "EMU");
    assert_eq!((note.frame.x, note.frame.width), (1_270_000.0, 2_540_000.0));
    assert_eq!(
        (note.frame_pt.x, note.frame_pt.y, note.frame_pt.width, note.frame_pt.height),
        (100.0, 200.0, 200.0, 100.0)
    );

    // A quarter turn: 200 x 100 pt occupies 100 x 200 pt about the same centre.
    let turned = find("Turned");
    assert_eq!(turned.rotation_deg, Some(90.0));
    assert_eq!(
        (
            turned.bounds_pt.x,
            turned.bounds_pt.y,
            turned.bounds_pt.width,
            turned.bounds_pt.height
        ),
        (250.0, 150.0, 100.0, 200.0)
    );
    assert_eq!(note.overlaps.len(), 1);
    assert!((note.overlaps[0].share - 0.25).abs() < 1e-9 && note.overlaps[0].above);

    // Inside a group that halves its children and moves them.
    let inner = find("Inside");
    assert!(inner.in_group);
    assert_eq!(
        (inner.frame_pt.x, inner.frame_pt.y, inner.frame_pt.width, inner.frame_pt.height),
        (600.0, 510.0, 100.0, 50.0)
    );
    // The group's own frame runs past the bottom edge of the slide.
    let group = slide
        .objects
        .iter()
        .find(|o| o.kind == NodeKind::Group)
        .unwrap();
    assert!((group.outside_slide - 0.2).abs() < 1e-9, "{}", group.outside_slide);

    // Drawn first, the title is read last; the layout says it comes first.
    let title = find("Results");
    assert_eq!(title.visual_index, 0);
    assert!(title.stack_index > 0);
    assert!(slide.order_differs);
    // The turned box reaches higher than the note it overlaps, so layout order puts it first:
    // the two would swap, and the one on top would end up underneath.
    assert_eq!(slide.visual_order.len(), 4);
    assert!(slide.reorder_changes_picture);

    let word = Session::open(&docx(), None).unwrap();
    let none = geometry::report(word.snapshot());
    assert_eq!((none.coverage, none.slides.len()), ("none", 0));
    assert!(none.note.unwrap().contains("no position"));
}

fn xlsx() -> Vec<u8> {
    let styles = format!(
        r#"<styleSheet xmlns="{S}"><numFmts count="1"><numFmt numFmtId="164" formatCode="0.0%"/></numFmts><fonts count="2"><font><sz val="11"/><color theme="1"/><name val="Calibri"/></font><font><b/><sz val="14"/><color theme="4" tint="-0.249977111117893"/><name val="Calibri"/></font></fonts><fills count="3"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill><fill><patternFill patternType="solid"><fgColor rgb="FFFFF2CC"/></patternFill></fill></fills><borders count="1"><border><left/><right/><top/><bottom style="thin"/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="3"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="164" fontId="1" fillId="2" borderId="0" xfId="0" applyFont="1"><alignment horizontal="center" wrapText="1"/></xf><xf numFmtId="0" fontId="0" fillId="1" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#
    );
    let sheet = format!(
        r#"<worksheet xmlns="{S}"><sheetData><row r="1"><c r="A1" s="1" t="inlineStr"><is><t>Share</t></is></c><c r="B1" t="inlineStr"><is><t>Plain</t></is></c><c r="C1" s="2" t="inlineStr"><is><t>Dotted</t></is></c></row></sheetData><conditionalFormatting sqref="A1:A9"><cfRule type="cellIs" priority="1" operator="greaterThan"><formula>1</formula></cfRule></conditionalFormatting></worksheet>"#
    );
    zip(&[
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

#[test]
fn a_cell_reports_its_format_against_its_named_style() {
    let session = Session::open(&xlsx(), None).unwrap();
    let cell = |reference: &str| {
        session
            .cell(0, reference)
            .unwrap_or_else(|| panic!("no cell {reference}"))
    };
    let mut snapshot = session.snapshot().clone();
    for r in ["A1", "B1", "C1"] {
        if snapshot.node(&cell(r).id).is_none() {
            snapshot.nodes.push(cell(r));
        }
    }
    let a1 = style::trace(session.package(), &snapshot, &cell("A1").id).unwrap();
    assert_eq!(a1.levels, ["cellFormat:1", "cellStyle:Normal"]);
    let size = prop(&a1, "font.sizePt");
    assert_eq!(
        (size.state.as_str(), size.value.clone(), size.overrides[0].value.clone()),
        ("explicit", Some(json!(14.0)), json!(11.0))
    );
    assert_eq!(prop(&a1, "font.bold").value, Some(json!(true)));
    assert_eq!(prop(&a1, "numberFormat").value, Some(json!("0.0%")));
    assert_eq!(prop(&a1, "fill.color").value, Some(json!("FFF2CC")));
    assert_eq!(prop(&a1, "alignment.horizontal").value, Some(json!("center")));
    assert_eq!(prop(&a1, "border.bottom").value, Some(json!("thin")));
    // Theme colour 4 is accent1, darkened by a quarter: a reference, with what it comes to.
    let color = prop(&a1, "font.color");
    let reference = color.source.as_ref().unwrap().theme.as_ref().unwrap();
    assert_eq!(reference.slot, "accent1");
    let hex = color.value.as_ref().and_then(Value::as_str).unwrap();
    assert_eq!(hex, "2F5597", "accent1 at -0.25 lightness");
    // Conditional formatting covers A1, so colour and fill may differ by value.
    assert_eq!((color.confidence, prop(&a1, "fill.color").confidence), ("low", "low"));
    assert!(
        a1.not_consulted
            .iter()
            .any(|n| n.contains("Conditional formatting"))
    );

    // B1 has the format the style gives: nothing of its own.
    let b1 = style::trace(session.package(), &snapshot, &cell("B1").id).unwrap();
    assert_eq!(prop(&b1, "font.sizePt").state, "inherited");
    assert_eq!(prop(&b1, "fill.color").value, Some(json!("none")));
    assert_eq!(prop(&b1, "font.color").value, Some(json!("000000")));

    // A two-colour pattern is not one colour.
    let c1 = style::trace(session.package(), &snapshot, &cell("C1").id).unwrap();
    assert_eq!(prop(&c1, "fill.color").state, "unknown");
}

#[test]
fn tint_and_shade_give_the_colours_the_applications_themselves_show() {
    let one = |name: &str, v: f64| vec![(name.to_string(), v)];
    // PowerPoint's default outline for each accent is the accent at shade 50%.
    for (accent, outline) in [
        ("4472C4", "2F528F"),
        ("ED7D31", "AE5A21"),
        ("5B9BD5", "41719C"),
        ("70AD47", "507E32"),
    ] {
        assert_eq!(
            style::adjust(accent, &one("shade", 0.5)).unwrap().0,
            outline,
            "{accent} at shade 50%"
        );
    }
    // Mixed in linear light, so half black is not half the stored value.
    assert_eq!(style::adjust("FFFFFF", &one("shade", 0.5)).unwrap().0, "BCBCBC");
    assert_eq!(style::adjust("000000", &one("tint", 0.4)).unwrap().0, "CBCBCB");
    // Word's themeShade scales lightness: the value Word stores for Heading 1.
    assert_eq!(
        style::adjust("4472C4", &one("wordShade", 191.0 / 255.0))
            .unwrap()
            .0,
        "2F5496"
    );
    assert_eq!(style::adjust("000000", &one("wordTint", 0.5)).unwrap().0, "808080");
    // An adjustment that is not known is handed back, not ignored.
    assert_eq!(style::adjust("4472C4", &one("hueMod", 0.5)).unwrap().1, ["hueMod"]);
}
