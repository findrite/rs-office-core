// SPDX-License-Identifier: MIT OR Apache-2.0
use std::io::Cursor;

use wasm_bindgen::prelude::*;

use crate::Document;
use crate::format::DocumentFormat;

/// Options for one document: limits, which text is kept, and whether an
/// incomplete result is an error. `new WasmParseOptions(true)` starts from
/// tighter limits and makes an incomplete result throw; `set(name, value)`
/// sets any option by name (see `WasmParseOptions.names()`).
#[wasm_bindgen]
pub struct WasmParseOptions {
    inner: crate::options::ParseOptions,
}

#[wasm_bindgen]
impl WasmParseOptions {
    /// Options holding the defaults, or the strict ones when `strict` is true.
    #[wasm_bindgen(constructor)]
    pub fn new(strict: Option<bool>) -> WasmParseOptions {
        WasmParseOptions {
            inner: if strict.unwrap_or(false) {
                crate::options::ParseOptions::strict()
            } else {
                crate::options::ParseOptions::default()
            },
        }
    }

    /// Set an option by name. `value` is a number (`Infinity` for no bound), a
    /// boolean, or for `on_incomplete` the string `"report"` or `"error"`.
    pub fn set(&mut self, name: &str, value: JsValue) -> Result<(), JsValue> {
        let bad = |why: &str| JsValue::from_str(&format!("{name}: {why}"));
        let number = if let Some(flag) = value.as_bool() {
            u64::from(flag)
        } else if let Some(text) = value.as_string() {
            // Words mean one thing for one option each.
            match (name, text.as_str()) {
                ("on_incomplete", "report") => 0,
                ("on_incomplete", "error") => 1,
                ("on_incomplete", _) => return Err(bad("expected \"report\" or \"error\"")),
                (_, "max") => u64::MAX,
                _ => return Err(bad("a string is only accepted as \"max\", or for on_incomplete")),
            }
        } else if let Some(n) = value.as_f64() {
            if n == f64::INFINITY {
                u64::MAX
            } else if n.is_nan() || n < 0.0 || n.fract() != 0.0 || n >= 18_446_744_073_709_551_616.0
            {
                return Err(bad("expected a non-negative whole number, or Infinity for no bound"));
            } else {
                n as u64
            }
        } else {
            return Err(bad("expected a number, boolean or string"));
        };
        self.inner
            .set_option(name, number)
            .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// `{limits, derived}`: every limit these options read under, by name,
    /// and every bound derived from them, as the other bindings show them.
    /// A value is a number, a `BigInt` from 2^53 on (past
    /// `Number.MAX_SAFE_INTEGER`) so none is rounded, and `Infinity` for no
    /// bound.
    pub fn limits(&self) -> Result<JsValue, JsValue> {
        use serde::Serialize;
        #[derive(Serialize)]
        #[serde(untagged)]
        enum Bound {
            Number(f64),
            Exact(u64),
        }
        let bound = |v: &serde_json::Value| match v.as_u64() {
            Some(u64::MAX) => Bound::Number(f64::INFINITY),
            // Number.MAX_SAFE_INTEGER, as the Node binding switches.
            Some(v) if v < 1 << 53 => Bound::Number(v as f64),
            Some(v) => Bound::Exact(v),
            None => Bound::Number(f64::NAN),
        };
        let json: serde_json::Value = serde_json::from_str(&self.inner.limits.introspection_json())
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        let table = |key: &str| -> std::collections::BTreeMap<String, Bound> {
            json[key]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(name, v)| (name.clone(), bound(v)))
                .collect()
        };
        let shown = std::collections::BTreeMap::from([
            ("limits", table("limits")),
            ("derived", table("derived")),
        ]);
        shown
            .serialize(
                &serde_wasm_bindgen::Serializer::new()
                    .serialize_maps_as_objects(true)
                    .serialize_large_number_types_as_bigints(true),
            )
            .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// The names of every option.
    pub fn names() -> Vec<String> {
        crate::options::ParseOptions::names()
            .into_iter()
            .map(str::to_string)
            .collect()
    }
}

/// A parsed Office document for use in JavaScript/WASM.
#[wasm_bindgen]
pub struct WasmDocument {
    inner: Document,
}

#[wasm_bindgen]
impl WasmDocument {
    /// Create a new document from raw bytes and a format string ("docx", "xlsx", "pptx").
    #[wasm_bindgen(constructor)]
    pub fn new(data: &[u8], format: &str) -> Result<WasmDocument, JsValue> {
        Self::open(data, format, None)
    }

    /// Create a document under `options` (a `WasmParseOptions`, which is only
    /// borrowed: the same object can open any number of documents).
    #[wasm_bindgen(js_name = "openWith")]
    pub fn open_with(
        data: &[u8],
        format: &str,
        options: &WasmParseOptions,
    ) -> Result<WasmDocument, JsValue> {
        Self::open(data, format, Some(options))
    }

    fn open(
        data: &[u8],
        format: &str,
        options: Option<&WasmParseOptions>,
    ) -> Result<WasmDocument, JsValue> {
        let fmt = DocumentFormat::from_extension(format)
            .ok_or_else(|| JsValue::from_str(&format!("unsupported format: {format}")))?;
        let cursor = Cursor::new(data.to_vec());
        let inner = match options {
            Some(o) => Document::from_reader_with(cursor, fmt, &o.inner),
            None => Document::from_reader(cursor, fmt),
        }
        .map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(WasmDocument { inner })
    }

    /// What is wrong with the document: an array of `{kind, part, detail}`
    /// (`kind` is `unreadable_part`, `truncated` or `recovered`); empty for a
    /// sound document. Converts the document once.
    pub fn damage(&self) -> Result<JsValue, JsValue> {
        use serde::Serialize;
        // `part` is null, not undefined, when unknown.
        let serializer = serde_wasm_bindgen::Serializer::new().serialize_missing_as_null(true);
        self.inner
            .damage()
            .serialize(&serializer)
            .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// The document as `kind` (`"text"`, `"markdown"`, `"markdown_images"`,
    /// `"html"` or `"ir_json"`) in UTF-8 bytes, for output too large to hand
    /// over as a string.
    #[wasm_bindgen(js_name = "toBuffer")]
    pub fn to_buffer(&self, kind: &str) -> Result<Vec<u8>, JsValue> {
        let mut out = Vec::new();
        match self.inner.write_output(kind, &mut out) {
            Some(Ok(())) => Ok(out),
            Some(Err(e)) => Err(JsValue::from_str(&e.to_string())),
            None => Err(JsValue::from_str(&format!(
                "unknown output kind {kind:?}; the kinds are: {}",
                Document::OUTPUT_KINDS.join(", ")
            ))),
        }
    }

    /// Return the format name: "docx", "xlsx", or "pptx".
    #[wasm_bindgen(js_name = "formatName")]
    pub fn format_name(&self) -> String {
        format!("{:?}", self.inner.format()).to_lowercase()
    }

    /// Extract plain text from the document.
    #[wasm_bindgen(js_name = "plainText")]
    pub fn plain_text(&self) -> String {
        self.inner.plain_text()
    }

    /// Convert the document to markdown.
    #[wasm_bindgen(js_name = "toMarkdown")]
    pub fn to_markdown(&self) -> String {
        self.inner.to_markdown()
    }

    /// Convert to markdown, embedding each image inline as
    /// `[image-base64:<data>]` at its position in the document flow.
    ///
    /// Images are otherwise dropped from markdown entirely, which loses
    /// both their content and their position.
    #[wasm_bindgen(js_name = toMarkdownWithImages)]
    pub fn to_markdown_with_images(&self) -> String {
        use crate::ir_render::{ImageEmbed, MarkdownOptions};
        self.inner.to_markdown_with(MarkdownOptions {
            image_embed: ImageEmbed::Base64,
        })
    }

    /// Convert the document to an HTML fragment.
    #[wasm_bindgen(js_name = "toHtml")]
    pub fn to_html(&self) -> String {
        self.inner.to_html()
    }

    /// The document converted to `format` ("docx", "xlsx" or "pptx"), as the
    /// bytes of the new file. A legacy `.doc`, `.xls` or `.ppt` becomes its
    /// OOXML sibling this way. The conversion goes through the intermediate
    /// representation: text, headings, lists, tables and pictures are
    /// carried over; page layout and most formatting are not.
    #[wasm_bindgen(js_name = "convertTo")]
    pub fn convert_to(&self, format: &str) -> Result<Vec<u8>, JsValue> {
        let fmt = DocumentFormat::from_extension(format)
            .ok_or_else(|| JsValue::from_str(&format!("unsupported format: {format}")))?;
        let mut buf = Cursor::new(Vec::new());
        self.inner
            .convert_to(fmt, &mut buf)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(buf.into_inner())
    }

    /// Convert the document to a JSON IR representation.
    #[wasm_bindgen(js_name = "toIr")]
    pub fn to_ir(&self) -> Result<JsValue, JsValue> {
        let ir = self.inner.to_ir();
        serde_wasm_bindgen::to_value(&ir).map_err(|e| JsValue::from_str(&e.to_string()))
    }
}

/// An Office document opened for editing from JavaScript/WASM.
///
/// WASM had no file-editing API at all, so an agent could read a document
/// but never change one. The document is held in memory with every OPC part
/// preserved, so parts this crate does not model (images, charts, custom
/// XML) survive the round-trip untouched.
///
/// Supports `replaceText` (DOCX/PPTX), `setCell` (XLSX) and `toBytes`. The
/// document builders, `createFromMarkdown` and `saveAs` are native-binding
/// only.
#[wasm_bindgen]
pub struct WasmEditableDocument {
    inner: crate::edit::EditableDocument,
}

#[wasm_bindgen]
impl WasmEditableDocument {
    /// Open a document for editing from raw bytes and a format string
    /// ("docx", "xlsx", "pptx").
    #[wasm_bindgen(constructor)]
    pub fn new(data: &[u8], format: &str) -> Result<WasmEditableDocument, JsValue> {
        let fmt = DocumentFormat::from_extension(format)
            .ok_or_else(|| JsValue::from_str(&format!("unsupported format: {format}")))?;
        let cursor = Cursor::new(data.to_vec());
        let inner = crate::edit::EditableDocument::from_reader(cursor, fmt)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(WasmEditableDocument { inner })
    }

    /// Replace every occurrence of `find` with `replace` in the document's
    /// text, returning how many replacements were made.
    #[wasm_bindgen(js_name = replaceText)]
    pub fn replace_text(&mut self, find: &str, replace: &str) -> Result<usize, JsValue> {
        self.inner
            .replace_text(find, replace)
            .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// Set a cell in an XLSX document. `value` is `null`/`undefined`
    /// (empty), a string, a number or a boolean; anything else throws.
    /// Throws for a non-XLSX document or a bad cell reference.
    #[wasm_bindgen(js_name = setCell)]
    pub fn set_cell(
        &mut self,
        sheet_index: usize,
        cell_ref: &str,
        value: JsValue,
    ) -> Result<(), JsValue> {
        use crate::xlsx::edit::CellValue;
        let cv = if value.is_null() || value.is_undefined() {
            CellValue::Empty
        } else if let Some(b) = value.as_bool() {
            CellValue::Boolean(b)
        } else if let Some(s) = value.as_string() {
            CellValue::String(s)
        } else if let Some(n) = value.as_f64() {
            CellValue::Number(n)
        } else {
            return Err(JsValue::from_str(
                "setCell: value must be null, a string, a number or a boolean",
            ));
        };
        self.inner
            .set_cell(sheet_index, cell_ref, cv)
            .map_err(|e| JsValue::from_str(&e.to_string()))
    }

    /// Serialise the edited document back to bytes.
    #[wasm_bindgen(js_name = toBytes)]
    pub fn to_bytes(&self) -> Result<Vec<u8>, JsValue> {
        let mut buf = Cursor::new(Vec::new());
        self.inner
            .write_to(&mut buf)
            .map_err(|e| JsValue::from_str(&e.to_string()))?;
        Ok(buf.into_inner())
    }
}

/// The accessibility workflow for one DOCX, PPTX or XLSX document: native
/// structure, checks, proposals, typed change sets, undo and redo, and the
/// patched file. Every method takes and returns JSON text in the contracts of
/// `office_oxide::a11y::model`; a failure throws an `Error` whose message is
/// `{"code","message","detail"}`.
#[cfg(feature = "a11y")]
#[wasm_bindgen]
pub struct WasmA11ySession {
    inner: crate::a11y::Session,
}

#[cfg(feature = "a11y")]
fn a11y_err(e: crate::a11y::A11yError) -> JsError {
    JsError::new(&e.to_json())
}

#[cfg(feature = "a11y")]
fn a11y_json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

#[cfg(feature = "a11y")]
fn a11y_arg<T: serde::de::DeserializeOwned>(what: &str, text: &str) -> Result<T, JsError> {
    serde_json::from_str(text).map_err(|e| {
        a11y_err(crate::a11y::A11yError::new(
            crate::a11y::Code::InvalidArgument,
            format!("{what} is not valid: {e}"),
        ))
    })
}

#[cfg(feature = "a11y")]
#[wasm_bindgen]
impl WasmA11ySession {
    /// Open a document from the bytes of a file. The format is read from the
    /// package, not from a file name.
    #[wasm_bindgen(constructor)]
    pub fn new(data: &[u8], document_id: Option<String>) -> Result<WasmA11ySession, JsError> {
        crate::a11y::Session::open(data, document_id.as_deref())
            .map(|inner| WasmA11ySession { inner })
            .map_err(a11y_err)
    }

    /// `docx`, `pptx` or `xlsx`.
    #[wasm_bindgen(js_name = formatName)]
    pub fn format_name(&self) -> String {
        self.inner.format().extension().to_string()
    }

    /// Session state and revision history.
    #[wasm_bindgen(js_name = stateJson)]
    pub fn state_json(&self) -> String {
        a11y_json(&self.inner.state())
    }

    /// The snapshot of the current revision.
    #[wasm_bindgen(js_name = snapshotJson)]
    pub fn snapshot_json(&self) -> String {
        a11y_json(self.inner.snapshot())
    }

    /// Run the format's checker profile on the current revision.
    #[wasm_bindgen(js_name = checkJson)]
    pub fn check_json(&self) -> String {
        a11y_json(&self.inner.check())
    }

    /// Check the current revision and mark which findings of an earlier
    /// report are now fixed.
    #[wasm_bindgen(js_name = verifyJson)]
    pub fn verify_json(&self, earlier_report: &str) -> Result<String, JsError> {
        Ok(a11y_json(
            &self
                .inner
                .verify_against(&a11y_arg("the report", earlier_report)?),
        ))
    }

    /// Auto tag proposals for the current revision.
    #[wasm_bindgen(js_name = proposalsJson)]
    pub fn proposals_json(&self) -> String {
        a11y_json(&self.inner.proposals())
    }

    /// Auto tag proposals with the regions a layout model found as further
    /// evidence (`LayoutHints` JSON).
    #[wasm_bindgen(js_name = proposalsWithLayoutJson)]
    pub fn proposals_with_layout_json(&self, hints: &str) -> Result<String, JsError> {
        let hints = a11y_arg("layout hints", hints)?;
        Ok(a11y_json(&self.inner.proposals_with_layout(&hints)))
    }

    /// Map renderer fragments to nodes of the current revision.
    #[wasm_bindgen(js_name = mapLayoutJson)]
    pub fn map_layout_json(&self, evidence: &str) -> Result<String, JsError> {
        Ok(a11y_json(
            &self
                .inner
                .map_layout(&a11y_arg("the layout evidence", evidence)?),
        ))
    }

    /// One cell as a node, or `undefined` when the sheet has no element for it.
    #[wasm_bindgen(js_name = cellJson)]
    pub fn cell_json(&self, sheet: u32, reference: &str) -> Option<String> {
        self.inner.cell(sheet, reference).map(|n| a11y_json(&n))
    }

    /// Wrap a JSON list of operations in a change set for the current revision.
    #[wasm_bindgen(js_name = changeSetJson)]
    pub fn change_set_json(&self, operations: &str) -> Result<String, JsError> {
        Ok(a11y_json(
            &self
                .inner
                .change_set(a11y_arg("the operations", operations)?),
        ))
    }

    /// Apply a change set and return the patch result.
    #[wasm_bindgen(js_name = applyJson)]
    pub fn apply_json(&mut self, change_set: &str) -> Result<String, JsError> {
        self.inner.apply_json(change_set).map_err(a11y_err)
    }

    /// Undo the most recent applied change.
    #[wasm_bindgen(js_name = undoJson)]
    pub fn undo_json(&mut self) -> Result<String, JsError> {
        self.inner.undo().map(|r| a11y_json(&r)).map_err(a11y_err)
    }

    /// Undo one earlier change by its ledger sequence number.
    #[wasm_bindgen(js_name = undoEntryJson)]
    pub fn undo_entry_json(&mut self, seq: u32) -> Result<String, JsError> {
        self.inner
            .undo_entry(u64::from(seq))
            .map(|r| a11y_json(&r))
            .map_err(a11y_err)
    }

    /// Redo the most recently undone change.
    #[wasm_bindgen(js_name = redoJson)]
    pub fn redo_json(&mut self) -> Result<String, JsError> {
        self.inner.redo().map(|r| a11y_json(&r)).map_err(a11y_err)
    }

    /// The current revision as a file.
    #[wasm_bindgen(js_name = toBytes)]
    pub fn to_bytes(&self) -> Result<Vec<u8>, JsError> {
        self.inner.bytes().map_err(a11y_err)
    }

    /// The bytes first opened, unchanged.
    #[wasm_bindgen(js_name = originalBytes)]
    pub fn original_bytes(&self) -> Vec<u8> {
        self.inner.original_bytes().to_vec()
    }

    /// Operation kinds with a native writer for this document's format.
    #[wasm_bindgen(js_name = supportedOperationsJson)]
    pub fn supported_operations_json(&self) -> String {
        a11y_json(&crate::a11y::patch::supported_operations(self.inner.format()))
    }

    /// Take a whole file saved by an editor as the next revision. The file
    /// must have been edited from `base_revision` and `base_package_hash`,
    /// or it is refused. Returns a patch result.
    #[wasm_bindgen(js_name = adoptJson)]
    pub fn adopt_json(
        &mut self,
        data: &[u8],
        base_revision: u32,
        base_package_hash: &str,
        label: Option<String>,
    ) -> Result<String, JsError> {
        self.inner
            .adopt(data, u64::from(base_revision), base_package_hash, label.as_deref())
            .map(|r| a11y_json(&r))
            .map_err(a11y_err)
    }

    /// The bytes of one part of the current revision, exactly as they will
    /// be written; `undefined` when the package has no such part.
    #[wasm_bindgen(js_name = partBytes)]
    pub fn part_bytes(&self, name: &str) -> Option<Vec<u8>> {
        self.inner.package().get(name).map(<[u8]>::to_vec)
    }

    /// Every relationship in the package of the current revision:
    /// `[{source, id, type, target, resolved, external}]`. `source` is empty
    /// for the package's own relationships; `resolved` is the part an
    /// internal target names.
    #[wasm_bindgen(js_name = relationshipsJson)]
    pub fn relationships_json(&self) -> String {
        use crate::a11y::package::{Package, rels_source};
        let package = self.inner.package();
        let mut out = Vec::new();
        for name in package.names().filter(|n| n.ends_with(".rels")) {
            let source = rels_source(name);
            for rel in package.rels(&source) {
                let resolved = (!rel.external).then(|| Package::resolve(&source, &rel.target));
                out.push(serde_json::json!({
                    "source": source,
                    "id": rel.id,
                    "type": rel.rel_type,
                    "target": rel.target,
                    "resolved": resolved,
                    "external": rel.external,
                }));
            }
        }
        serde_json::Value::Array(out).to_string()
    }
}
