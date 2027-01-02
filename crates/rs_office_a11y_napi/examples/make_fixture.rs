// SPDX-License-Identifier: MIT OR Apache-2.0
//! Writes the document the Node smoke test opens: a synthetic DOCX with one
//! paragraph of text and the same picture placed twice, neither with
//! alternative text.
//!
//! ```text
//! cargo run -p rs_office_a11y_napi --example make_fixture -- <out.docx>
//! ```

use std::io::{Cursor, Write};
use std::process::ExitCode;

const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 1, 2, 3, 0xff, 0xfe,
];

fn picture(doc_pr_id: u32) -> String {
    format!(
        r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="914400"/><wp:docPr id="{doc_pr_id}" name="Picture"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="Picture"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId1"/></pic:blipFill><pic:spPr/></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
    )
}

fn docx() -> zip::result::ZipResult<Vec<u8>> {
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_string();
    let package_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}"><Relationship Id="rId1" Type="{OFFICE_REL}/officeDocument" Target="word/document.xml"/></Relationships>"#
    );
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="{OFFICE_REL}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body><w:p><w:r><w:t>The same picture appears twice below.</w:t></w:r></w:p>{first}{second}<w:sectPr/></w:body></w:document>"#,
        first = picture(1),
        second = picture(2),
    );
    let document_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="{REL_NS}"><Relationship Id="rId1" Type="{OFFICE_REL}/image" Target="media/image1.png"/></Relationships>"#
    );
    let parts: [(&str, Vec<u8>); 5] = [
        ("[Content_Types].xml", content_types.into_bytes()),
        ("_rels/.rels", package_rels.into_bytes()),
        ("word/document.xml", document.into_bytes()),
        ("word/_rels/document.xml.rels", document_rels.into_bytes()),
        ("word/media/image1.png", PNG.to_vec()),
    ];
    let mut writer = zip::write::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in &parts {
        writer.start_file(*name, options)?;
        writer.write_all(data)?;
    }
    Ok(writer.finish()?.into_inner())
}

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        eprintln!("usage: make_fixture <out.docx>");
        return ExitCode::from(2);
    };
    let bytes = match docx() {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("could not build the document: {e}");
            return ExitCode::FAILURE;
        },
    };
    if let Err(e) = std::fs::write(&path, &bytes) {
        eprintln!("could not write {}: {e}", path.to_string_lossy());
        return ExitCode::FAILURE;
    }
    println!("{} bytes written to {}", bytes.len(), path.to_string_lossy());
    ExitCode::SUCCESS
}
