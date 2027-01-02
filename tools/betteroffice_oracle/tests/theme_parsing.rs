// SPDX-License-Identifier: MIT OR Apache-2.0
//! Comparison 2: both implementations read the same theme part.

use betteroffice_oracle::{fixtures, print_table, themes};
use rs_office_a11y::Package;

fn differing(rows: &[Vec<String>]) -> Vec<String> {
    rows.iter()
        .filter(|r| r[3] == "DIFFER")
        .map(|r| format!("{}: ours {} / BetterOffice {}", r[0], r[1], r[2]))
        .collect()
}

#[test]
fn the_twelve_scheme_colours_and_both_latin_fonts_agree() {
    for (label, bytes, part) in [
        ("DOCX", fixtures::style_docx(), "word/theme/theme1.xml"),
        ("PPTX", fixtures::style_pptx(), "ppt/theme/theme1.xml"),
        ("XLSX", fixtures::style_xlsx(), "xl/theme/theme1.xml"),
    ] {
        let package = Package::read(&bytes).unwrap();
        assert_eq!(themes::parts(&package), [part]);
        let rows = themes::compare(&package, part).unwrap();
        print_table(
            &format!("2. Theme part of the synthetic {label} ({part})"),
            &["slot", "rs_office_a11y", "BetterOffice docx-parse", "verdict"],
            &rows,
        );
        assert_eq!(rows.len(), 14);
        assert!(rows.iter().all(|r| r[3] == "agree"), "{:?}", differing(&rows));
    }

    // The presentation parser has its own theme reader: a third reading.
    let bytes = fixtures::style_pptx();
    let ours = rs_office_a11y::style::theme(&Package::read(&bytes).unwrap(), "ppt/theme/theme1.xml");
    let deck = pptx_parse::parse_pptx(&bytes).unwrap();
    let theirs = &deck.themes[0].theme;
    let mut rows = Vec::new();
    for slot in themes::SLOTS {
        let (a, b) = (ours.colors.get(slot).cloned(), theirs.color_scheme.get(slot).map(str::to_uppercase));
        rows.push(vec![
            slot.to_string(),
            a.clone().unwrap_or_default(),
            b.clone().unwrap_or_default(),
            betteroffice_oracle::verdict(&a, &b).to_string(),
        ]);
    }
    for (slot, a, b) in [
        ("majorFont latin", &ours.major_font, &theirs.font_scheme.major_font.latin),
        ("minorFont latin", &ours.minor_font, &theirs.font_scheme.minor_font.latin),
    ] {
        let b = Some(b.clone());
        rows.push(vec![slot.into(), a.clone().unwrap_or_default(), b.clone().unwrap_or_default(), betteroffice_oracle::verdict(a, &b).into()]);
    }
    print_table(
        "2. Theme part of the synthetic PPTX, BetterOffice pptx-parse",
        &["slot", "rs_office_a11y", "BetterOffice pptx-parse", "verdict"],
        &rows,
    );
    assert!(rows.iter().all(|r| r[3] == "agree"), "{:?}", differing(&rows));
}

/// A theme that is not tidy: a system colour with no `lastClr`, lower-case
/// hex, a slot that is missing, and an empty typeface. The two agree on all
/// of it but the missing slot: we report it absent, BetterOffice fills in
/// the Office default.
#[test]
fn an_untidy_theme_shows_where_the_two_fill_gaps_differently() {
    let a = fixtures::A;
    let theme = format!(
        r#"<a:theme xmlns:a="{a}" name="Untidy"><a:themeElements><a:clrScheme name="c"><a:dk1><a:sysClr val="windowText"/></a:dk1><a:lt1><a:srgbClr val="ffffff"/></a:lt1><a:dk2><a:srgbClr val="1F497D"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="f"><a:majorFont><a:latin typeface="Georgia"/></a:majorFont><a:minorFont><a:latin typeface=""/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#
    );
    let bytes = fixtures::zip(&[
        (
            "[Content_Types].xml",
            format!(r#"{}<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#, fixtures::CT).into_bytes(),
        ),
        ("_rels/.rels", fixtures::rels(&[("rId1", "officeDocument", "word/document.xml")]).into_bytes()),
        ("word/document.xml", format!(r#"<w:document xmlns:w="{}"><w:body><w:p/></w:body></w:document>"#, fixtures::W).into_bytes()),
        ("word/_rels/document.xml.rels", fixtures::rels(&[("rId1", "theme", "theme/theme1.xml")]).into_bytes()),
        ("word/theme/theme1.xml", theme.into_bytes()),
    ]);
    let package = Package::read(&bytes).unwrap();
    let rows = themes::compare(&package, "word/theme/theme1.xml").unwrap();
    print_table(
        "2b. An untidy theme part",
        &["slot", "rs_office_a11y", "BetterOffice docx-parse", "verdict"],
        &rows,
    );
    let pick = |slot: &str| {
        let r = rows.iter().find(|r| r[0] == slot).unwrap();
        (r[1].clone(), r[2].clone(), r[3].clone())
    };
    println!("\n-- untidy theme, as pinned:");
    for slot in ["dk1", "lt1", "accent6", "minorFont latin"] {
        println!("    {slot}: {:?}", pick(slot));
    }
    // Pinned as observed; see docs/a11y/betteroffice-oracle.md for which is right.
    assert_eq!(pick("lt1"), ("FFFFFF".into(), "FFFFFF".into(), "agree".into()));
    assert_eq!(pick("accent6"), ("(absent)".into(), "70AD47".into(), "DIFFER".into()));
    // A system colour with no lastClr: both give the colour the name means
    // by default (windowText is black). Until commit abf6d2a we reported it
    // absent; this oracle found that.
    assert_eq!(pick("dk1"), ("000000".into(), "000000".into(), "agree".into()));
    assert_eq!(rows.iter().filter(|r| r[3] == "DIFFER").count(), 1, "accent6 is the one difference");
    assert_eq!(
        pick("minorFont latin"),
        ("(absent)".into(), "(absent)".into(), "agree (absent in both)".into())
    );
}
