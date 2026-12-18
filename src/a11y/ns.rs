// SPDX-License-Identifier: MIT OR Apache-2.0
//! Namespace URIs of the markup this module reads and writes.
//!
//! The transitional (ECMA-376 1st edition onwards) URIs are listed; a strict
//! package uses `http://purl.oclc.org/ooxml/…` instead and is reported as a
//! coverage gap rather than misread.

/// WordprocessingML main.
pub const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// Word 2010 extensions (`w14:paraId`).
pub const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
/// DrawingML main.
pub const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
/// DrawingML wordprocessing drawing.
pub const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
/// DrawingML picture.
pub const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
/// DrawingML chart.
pub const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
/// DrawingML spreadsheet drawing.
pub const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
/// PresentationML main.
pub const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
/// SpreadsheetML main.
pub const S: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
/// Relationship attributes inside parts (`r:id`, `r:embed`).
pub const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// Markup compatibility.
pub const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
/// Office 2019 decorative-object extension element.
pub const ADEC: &str = "http://schemas.microsoft.com/office/drawing/2017/decorative";
/// URI of the `a:ext` that carries `adec:decorative`.
pub const ADEC_EXT_URI: &str = "{C183D7F6-B498-43B3-948B-1728B52AA6E4}";
/// Core properties.
pub const CP: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
/// Dublin Core elements.
pub const DC: &str = "http://purl.org/dc/elements/1.1/";
/// VML.
pub const V: &str = "urn:schemas-microsoft-com:vml";
/// The `xml:` namespace.
pub const XML: &str = "http://www.w3.org/XML/1998/namespace";
/// Prefix of every strict-conformance namespace.
pub const STRICT_PREFIX: &str = "http://purl.oclc.org/ooxml/";
