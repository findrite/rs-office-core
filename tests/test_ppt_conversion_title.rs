//! A legacy `.ppt` slide that has no title placeholder must not gain a
//! title when the deck is converted to `.pptx`.

use std::io::Cursor;

use office_oxide::{Document, DocumentFormat};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/wps_downrev.ppt");

fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn a_slide_without_a_title_is_converted_without_one() {
    let source = Document::open(FIXTURE).expect("the fixture opens");
    // The reader labels each untitled slide for rendered output.
    assert!(source.to_markdown().contains("Slide 1"));
    assert!(!source.plain_text().contains("Slide 1"));

    let mut out = Cursor::new(Vec::new());
    source
        .convert_to(DocumentFormat::Pptx, &mut out)
        .expect("the deck converts");
    out.set_position(0);
    let converted = Document::from_reader(out, DocumentFormat::Pptx).expect("the result opens");

    // The label is not written into the new file as slide text.
    assert!(!converted.plain_text().contains("Slide 1"));
    assert!(!converted.plain_text().contains("Slide 2"));
    for expected in [
        "Quarterly results",
        "Revenue up 12% year over year",
        "Outlook",
        "Steady growth expected",
    ] {
        assert!(converted.plain_text().contains(expected), "missing {expected:?}");
    }
    // The slide keeps its own first line where the reader put it: as body
    // text, not behind an invented title.
    let text = flat(&converted.plain_text());
    assert!(
        text.starts_with("Quarterly results"),
        "the converted deck starts with {:?}",
        &text[..text.len().min(40)]
    );
}

#[test]
fn save_as_uses_the_same_rule() {
    let source = Document::open(FIXTURE).expect("the fixture opens");
    let dir = std::env::temp_dir().join(format!("office_oxide_ppt_title_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("converted.pptx");
    source.save_as(&path).expect("the deck is saved");
    let converted = Document::open(&path).expect("the result opens");
    std::fs::remove_dir_all(&dir).ok();
    assert!(!converted.plain_text().contains("Slide 1"));
}
