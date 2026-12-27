//! A native chart inside a Word document or on a slide.
//!
//! In a workbook a chart reads its numbers from the sheet it sits on. In a
//! document or a deck there is no sheet, so Office keeps the chart's data in
//! a small workbook embedded in the package, beside the chart part:
//!
//! ```text
//! word/charts/chart1.xml                      the chart (DrawingML, c:chartSpace)
//! word/charts/_rels/chart1.xml.rels           -> ../embeddings/Microsoft_Excel_Sheet1.xlsx
//! word/embeddings/Microsoft_Excel_Sheet1.xlsx categories in A2.., values in B2..
//! ```
//!
//! The chart part names the cells (`Sheet1!$B$2:$B$3`) and also carries the
//! same values as a cache, so it draws right before anything opens the
//! workbook, and "Edit data" in Word or PowerPoint opens the workbook.
//!
//! This module makes the two parts from one [`SheetChart`]: the same
//! description the workbook writer takes, so one chart is one set of numbers
//! in all three formats.

use crate::core::{Error, Result};
use crate::xlsx::write::{CellData, SheetChart, XlsxWriter};

/// Content type of a DrawingML chart part.
pub const CT_CHART: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
/// Content type of the embedded workbook.
pub const CT_WORKBOOK: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
/// The sheet of the embedded workbook that holds the chart's data.
pub const DATA_SHEET: &str = "Sheet1";

/// The two parts of one chart in a document or on a slide.
#[derive(Debug, Clone)]
pub struct ChartParts {
    /// `c:chartSpace`, with its cached values and its cell references.
    pub chart_xml: Vec<u8>,
    /// The workbook the chart's data is kept in.
    pub workbook: Vec<u8>,
}

/// Whether a chart can be written: at least one value, as many categories as
/// values, every value a finite number. A chart whose caches disagree is one
/// Office repairs or refuses, so it is not written at all.
pub fn writable(chart: &SheetChart) -> bool {
    !chart.values.is_empty() && chart.values.len() == chart.categories.len() && chart.values.iter().all(|v| v.is_finite())
}

/// Make the chart part and its workbook. `workbook_rid` is the relationship
/// id the chart part will have to the workbook (the caller adds that
/// relationship to the package).
pub fn parts(chart: &SheetChart, workbook_rid: &str) -> Result<ChartParts> {
    if !writable(chart) {
        return Err(Error::MalformedXml("a chart needs as many categories as values, and finite values".into()));
    }
    let n = chart.values.len();
    let mut book = XlsxWriter::new();
    {
        let mut sheet = book.add_sheet(DATA_SHEET);
        sheet.set_cell(0, 0, CellData::String(String::new()));
        sheet.set_cell(0, 1, CellData::String(chart.series_name.clone()));
        for (i, (label, value)) in chart.categories.iter().zip(&chart.values).enumerate() {
            sheet.set_cell(i + 1, 0, CellData::String(label.clone()));
            sheet.set_cell(i + 1, 1, CellData::Number(*value));
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    book.write_to(&mut out).map_err(|e| Error::MalformedXml(format!("the chart's workbook could not be written: {e}")))?;
    // The chart follows the cells of its own workbook, whatever cells the
    // description named for a sheet elsewhere.
    let bound = SheetChart {
        category_ref: Some(format!("{DATA_SHEET}!$A$2:$A${}", n + 1)),
        value_ref: Some(format!("{DATA_SHEET}!$B$2:$B${}", n + 1)),
        ..chart.clone()
    };
    Ok(ChartParts { chart_xml: crate::xlsx::write::chart_part_xml(&bound, Some(workbook_rid)).into_bytes(), workbook: out.into_inner() })
}

/// What a chart part says, read back: its title, its categories and its one
/// series of numbers, and the cells it names.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChartRead {
    /// The chart's title.
    pub title: String,
    /// The name of its first series.
    pub series_name: String,
    /// The cached category labels of that series.
    pub categories: Vec<String>,
    /// The cached values of that series.
    pub values: Vec<f64>,
    /// The cells the categories are read from.
    pub category_ref: Option<String>,
    /// The cells the values are read from.
    pub value_ref: Option<String>,
    /// The relationship id of the embedded workbook, when the part names one.
    pub workbook_rid: Option<String>,
}

/// Read a chart part written by [`parts`] (or by the workbook writer): the
/// cached categories and values of its first series, exactly as stored.
pub fn read(xml: &[u8]) -> Result<ChartRead> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut buf = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut out = ChartRead::default();
    let mut text = String::new();
    let mut series = 0usize;
    let inside = |stack: &[String], name: &str| stack.iter().any(|s| s == name);
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.local_name().as_ref().to_string();
                if name == "ser" {
                    series += 1;
                }
                if name == "externalData" {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == "id" {
                            out.workbook_rid = Some(a.value.to_string());
                        }
                    }
                }
                text.clear();
                stack.push(name);
            },
            Ok(Event::Empty(e)) => {
                if e.local_name().as_ref() == "externalData" {
                    for a in e.attributes().flatten() {
                        if a.key.local_name().as_ref() == "id" {
                            out.workbook_rid = Some(a.value.to_string());
                        }
                    }
                }
            },
            Ok(Event::Text(t)) => text.push_str(&crate::core::xml::unescape_text(&t).map_err(|e| Error::MalformedXml(format!("chart part: {e}")))?),
            Ok(Event::GeneralRef(ref r)) => text.push_str(&crate::core::xml::resolve_general_ref(r).map_err(|e| Error::MalformedXml(format!("chart part: {e}")))?),
            Ok(Event::End(_)) => {
                let Some(name) = stack.pop() else { continue };
                let first = series == 1 && inside(&stack, "ser");
                match name.as_str() {
                    "t" if inside(&stack, "title") && !inside(&stack, "ser") && !inside(&stack, "catAx") && !inside(&stack, "valAx") => out.title.push_str(&text),
                    "v" if first && inside(&stack, "tx") && !inside(&stack, "cat") && !inside(&stack, "val") => out.series_name = text.trim().to_string(),
                    "v" if first && inside(&stack, "cat") => out.categories.push(text.trim().to_string()),
                    "v" if first && inside(&stack, "val") => {
                        out.values.push(text.trim().parse::<f64>().map_err(|_| Error::MalformedXml(format!("chart part: {text:?} is not a number")))?);
                    },
                    "f" if first && inside(&stack, "cat") => out.category_ref = Some(text.trim().to_string()),
                    "f" if first && inside(&stack, "val") => out.value_ref = Some(text.trim().to_string()),
                    "externalData" => {},
                    _ => {},
                }
                text.clear();
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(Error::MalformedXml(format!("chart part: {e}"))),
            _ => {},
        }
        buf.clear();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart() -> SheetChart {
        SheetChart {
            title: "Monthly fee <per agreement>".into(),
            series_name: "Monthly fee".into(),
            categories: vec!["Cedar & Co".into(), "Lotus".into()],
            values: vec![1200.0, 800.5],
            category_ref: None,
            value_ref: None,
            value_format: Some("#,##0.00".into()),
            alt_text: Some("Two fees".into()),
            x_emu: 0,
            y_emu: 0,
            cx_emu: 4_500_000,
            cy_emu: 2_700_000,
        }
    }

    #[test]
    fn the_chart_part_names_the_cells_of_its_own_workbook_and_reads_back() {
        let made = parts(&chart(), "rId1").unwrap();
        let read = read(&made.chart_xml).unwrap();
        assert_eq!(read.title, "Monthly fee <per agreement>");
        assert_eq!(read.series_name, "Monthly fee");
        assert_eq!(read.categories, ["Cedar & Co", "Lotus"]);
        assert_eq!(read.values, [1200.0, 800.5]);
        assert_eq!(read.category_ref.as_deref(), Some("Sheet1!$A$2:$A$3"));
        assert_eq!(read.value_ref.as_deref(), Some("Sheet1!$B$2:$B$3"));
        assert_eq!(read.workbook_rid.as_deref(), Some("rId1"));
        // The workbook holds the same labels and numbers in those cells.
        let book = crate::xlsx::XlsxDocument::from_reader(std::io::Cursor::new(made.workbook)).unwrap();
        let text = book.plain_text();
        assert!(text.contains("Cedar & Co") && text.contains("1200") && text.contains("800.5") && text.contains("Monthly fee"), "{text}");
    }

    fn part(bytes: &[u8], name: &str) -> Vec<u8> {
        use std::io::Read;
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).unwrap();
        let mut out = Vec::new();
        zip.by_name(name).unwrap_or_else(|_| panic!("{name} is in the package")).read_to_end(&mut out).unwrap();
        out
    }

    fn text(bytes: &[u8], name: &str) -> String {
        String::from_utf8(part(bytes, name)).unwrap()
    }

    #[test]
    fn a_word_document_holds_the_chart_its_workbook_and_reads_back() {
        let mut doc = crate::docx::write::DocxWriter::new();
        doc.add_paragraph("Before the chart.");
        assert!(doc.add_chart(chart()));
        assert!(!doc.add_chart(SheetChart { values: vec![1.0], ..chart() }));
        doc.add_paragraph("After the chart.");
        let mut out = std::io::Cursor::new(Vec::new());
        doc.write_to(&mut out).unwrap();
        let bytes = out.into_inner();
        let body = text(&bytes, "word/document.xml");
        assert!(body.contains("<c:chart ") && body.contains("descr=\"Two fees\"") && body.contains("drawingml/2006/chart"), "{body}");
        let rels = text(&bytes, "word/_rels/document.xml.rels");
        assert!(rels.contains("charts/chart1.xml") && rels.contains("relationships/chart"), "{rels}");
        let chart_rels = text(&bytes, "word/charts/_rels/chart1.xml.rels");
        assert!(chart_rels.contains("../embeddings/Microsoft_Excel_Sheet1.xlsx") && chart_rels.contains("relationships/package"), "{chart_rels}");
        let types = text(&bytes, "[Content_Types].xml");
        assert!(types.contains("drawingml.chart+xml") && types.contains("spreadsheetml.sheet"), "{types}");
        let read = read(&part(&bytes, "word/charts/chart1.xml")).unwrap();
        assert_eq!((read.values.as_slice(), read.categories.len()), ([1200.0, 800.5].as_slice(), 2));
        let book = crate::xlsx::XlsxDocument::from_reader(std::io::Cursor::new(part(&bytes, "word/embeddings/Microsoft_Excel_Sheet1.xlsx"))).unwrap();
        assert!(book.plain_text().contains("800.5"));
        // The document reader finds the chart's words and numbers, in place.
        let doc = crate::Document::from_reader(std::io::Cursor::new(bytes), crate::DocumentFormat::Docx).unwrap();
        let plain = doc.plain_text();
        assert!(plain.contains("Monthly fee <per agreement>") && plain.contains("Cedar & Co") && plain.contains("1200") && plain.contains("800.5"), "{plain}");
        assert!(plain.find("Before the chart.").unwrap() < plain.find("Cedar & Co").unwrap(), "{plain}");
    }

    #[test]
    fn a_slide_holds_the_chart_its_workbook_and_reads_back() {
        let mut deck = crate::pptx::write::PptxWriter::new();
        {
            let slide = deck.add_slide();
            slide.set_title("Fees");
            assert!(slide.add_chart(SheetChart { x_emu: 838_200, y_emu: 1_825_625, cx_emu: 6_000_000, cy_emu: 3_600_000, ..chart() }));
        }
        {
            let slide = deck.add_slide();
            slide.set_title("Again");
            assert!(slide.add_chart(SheetChart { values: vec![3.0, 4.0], ..chart() }));
        }
        let mut out = std::io::Cursor::new(Vec::new());
        deck.write_to(&mut out).unwrap();
        let bytes = out.into_inner();
        let slide = text(&bytes, "ppt/slides/slide1.xml");
        assert!(slide.contains("<p:graphicFrame>") && slide.contains("descr=\"Two fees\"") && slide.contains("<a:off x=\"838200\" y=\"1825625\"/>"), "{slide}");
        assert!(slide.find("<p:graphicFrame>").unwrap() < slide.find("</p:spTree>").unwrap());
        assert!(text(&bytes, "ppt/slides/_rels/slide1.xml.rels").contains("../charts/chart1.xml"));
        assert!(text(&bytes, "ppt/slides/_rels/slide2.xml.rels").contains("../charts/chart2.xml"));
        assert!(text(&bytes, "ppt/charts/_rels/chart2.xml.rels").contains("../embeddings/Microsoft_Excel_Sheet2.xlsx"));
        assert_eq!(read(&part(&bytes, "ppt/charts/chart1.xml")).unwrap().values, [1200.0, 800.5]);
        assert_eq!(read(&part(&bytes, "ppt/charts/chart2.xml")).unwrap().values, [3.0, 4.0]);
        let doc = crate::Document::from_reader(std::io::Cursor::new(bytes), crate::DocumentFormat::Pptx).unwrap();
        let plain = doc.plain_text();
        assert!(plain.contains("Monthly fee <per agreement>") && plain.contains("Cedar & Co") && plain.contains("800.5"), "{plain}");
    }

    #[test]
    fn a_chart_whose_numbers_disagree_is_not_written() {
        assert!(parts(&SheetChart { values: vec![1.0], ..chart() }, "rId1").is_err());
        assert!(parts(&SheetChart { values: vec![1.0, f64::NAN], ..chart() }, "rId1").is_err());
        assert!(parts(&SheetChart { values: vec![], categories: vec![], ..chart() }, "rId1").is_err());
    }

    #[test]
    fn the_same_chart_is_written_byte_for_byte_the_same() {
        let (a, b) = (parts(&chart(), "rId1").unwrap(), parts(&chart(), "rId1").unwrap());
        assert_eq!(a.chart_xml, b.chart_xml);
        assert_eq!(a.workbook, b.workbook);
    }
}
