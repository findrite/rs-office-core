// SPDX-License-Identifier: MIT OR Apache-2.0
//! The accessibility engine for a browser worker.
//!
//! Two things are exported. [`check_host`] judges the structure a live
//! editor's adapter reports and holds no state. [`OfficeSession`] holds one
//! OOXML package, for the inspector, for a snapshot that fills in what a
//! host could not tell, and for a corrected copy. Everything crosses as JSON
//! text or bytes; a failure is thrown as an `Error` whose message starts
//! with a stable code (`LIMIT_EXCEEDED: …`).
//!
//! No credential, host object or network address ever reaches this module,
//! and it fetches nothing: an external relationship is listed, never
//! followed.

use rs_office_a11y::{A11yError, Limits, Session, host, inspect};
use serde::Serialize;
use serde_json::json;
use wasm_bindgen::prelude::*;

fn fail(code: &str, message: &str) -> JsError {
    JsError::new(&format!("{code}: {message}"))
}

fn engine_error(e: A11yError) -> JsError {
    let code = serde_json::to_value(e.code)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "ENGINE_ERROR".to_string());
    fail(&code, &e.message)
}

fn text<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

fn argument<T: serde::de::DeserializeOwned>(what: &str, json: &str) -> Result<T, JsError> {
    serde_json::from_str(json)
        .map_err(|e| fail("INVALID_ARGUMENT", &format!("{what} is not valid: {e}")))
}

/// What this build is: versions, the rules it runs, the limits it applies
/// and the commit it was built from.
#[wasm_bindgen(js_name = engineInfo)]
pub fn engine_info() -> String {
    let limits = Limits::browser();
    json!({
        "engineVersion": rs_office_a11y::ENGINE_VERSION,
        "crateVersion": env!("CARGO_PKG_VERSION"),
        "sourceCommit": env!("RS_OFFICE_SOURCE_COMMIT"),
        "sourceDirty": env!("RS_OFFICE_SOURCE_DIRTY") == "true",
        "hostSchema": host::SCHEMA_VERSION,
        "packageSchema": rs_office_a11y::SCHEMA_VERSION,
        "hostRules": host::rule_ids(),
        "limits": {
            "maxInputBytes": limits.max_input_bytes,
            "maxEntries": limits.max_entries,
            "maxTotalBytes": limits.max_total_bytes,
            "maxEntryBytes": limits.max_entry_bytes,
            "maxRatio": limits.max_ratio,
            "maxXmlDepth": rs_office_a11y::xml::MAX_DEPTH,
        },
    })
    .to_string()
}

/// Check the structure a live editor reports. `doc` and `capabilities` are
/// the adapter's `StructureDoc` and `Capabilities` as JSON; `level` is `AA`
/// or `AAA`. Returns the `CheckResult` as JSON.
#[wasm_bindgen(js_name = checkHost)]
pub fn check_host(doc: &str, capabilities: &str, level: &str) -> Result<String, JsError> {
    host::check_json(doc, capabilities, level).map_err(|e| fail(e.code, &e.message))
}

/// One OOXML package held in memory.
#[wasm_bindgen]
pub struct OfficeSession {
    inner: Session,
}

#[wasm_bindgen]
impl OfficeSession {
    /// Open a DOCX, PPTX or XLSX file from its bytes, under the browser
    /// limits of [`engine_info`].
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: &[u8], document_id: Option<String>) -> Result<OfficeSession, JsError> {
        Session::open_with(bytes, document_id.as_deref(), &Limits::browser())
            .map(|inner| OfficeSession { inner })
            .map_err(engine_error)
    }

    /// Document id, format, revision, hash and undo state.
    #[wasm_bindgen(js_name = stateJson)]
    pub fn state_json(&self) -> String {
        text(&self.inner.state())
    }

    /// The structure read from the package.
    #[wasm_bindgen(js_name = snapshotJson)]
    pub fn snapshot_json(&self) -> String {
        text(self.inner.snapshot())
    }

    /// The findings of the format's rule profile.
    #[wasm_bindgen(js_name = checkJson)]
    pub fn check_json(&self) -> String {
        text(&self.inner.check())
    }

    /// Auto Tag suggestions. Suggestions, never facts about the file.
    #[wasm_bindgen(js_name = proposalsJson)]
    pub fn proposals_json(&self) -> String {
        text(&self.inner.proposals())
    }

    /// Every entry of the package with its relationships.
    #[wasm_bindgen(js_name = partsJson)]
    pub fn parts_json(&self) -> String {
        text(&inspect::parts(self.inner.package()))
    }

    /// The text of one part, up to `max_bytes`. `undefined` when the part is
    /// absent or is not text.
    #[wasm_bindgen(js_name = partText)]
    pub fn part_text(&self, name: &str, max_bytes: u32) -> Option<String> {
        inspect::part_text(self.inner.package(), name, max_bytes as usize).map(|p| text(&p))
    }

    /// Where the look of one node comes from, level by level.
    #[wasm_bindgen(js_name = styleTraceJson)]
    pub fn style_trace_json(&self, node_id: &str) -> Result<String, JsError> {
        self.inner
            .style_trace(node_id)
            .map(|t| text(&t))
            .map_err(engine_error)
    }

    /// The style chain of one cell of a sheet (zero-based sheet, A1 reference).
    #[wasm_bindgen(js_name = styleTraceCellJson)]
    pub fn style_trace_cell_json(&self, sheet: u32, reference: &str) -> Result<String, JsError> {
        self.inner
            .style_trace_cell(sheet, reference)
            .map(|t| text(&t))
            .map_err(engine_error)
    }

    /// The document's reusable styles and its theme.
    #[wasm_bindgen(js_name = styleSheetJson)]
    pub fn style_sheet_json(&self) -> Result<String, JsError> {
        self.inner
            .style_sheet()
            .map(|t| text(&t))
            .map_err(engine_error)
    }

    /// The positions the file states, per slide, in EMU and points.
    #[wasm_bindgen(js_name = geometryJson)]
    pub fn geometry_json(&self) -> String {
        text(&self.inner.geometry())
    }

    /// What differs between the file as opened and as it now stands.
    #[wasm_bindgen(js_name = diffJson)]
    pub fn diff_json(&self) -> Result<String, JsError> {
        let original = self.inner.original_package().map_err(engine_error)?;
        Ok(text(&inspect::diff(&original, self.inner.package())))
    }

    /// Wrap operations in a change set for the current revision.
    #[wasm_bindgen(js_name = changeSet)]
    pub fn change_set(&self, operations: &str) -> Result<String, JsError> {
        Ok(text(
            &self
                .inner
                .change_set(argument("the operations", operations)?),
        ))
    }

    /// Apply a change set to the copy held here. The file it came from is
    /// never touched.
    pub fn apply(&mut self, change_set: &str) -> Result<String, JsError> {
        let set = argument("the change set", change_set)?;
        self.inner
            .apply(&set)
            .map(|r| text(&r))
            .map_err(engine_error)
    }

    /// Undo the last change.
    pub fn undo(&mut self) -> Result<String, JsError> {
        self.inner.undo().map(|r| text(&r)).map_err(engine_error)
    }

    /// Redo the change last undone.
    pub fn redo(&mut self) -> Result<String, JsError> {
        self.inner.redo().map(|r| text(&r)).map_err(engine_error)
    }

    /// Where a source reference recorded elsewhere is in this package.
    /// `recorded_package_hash` is the hash of the package it was recorded
    /// against, when known.
    pub fn relocate(
        &self,
        source: &str,
        recorded_package_hash: Option<String>,
    ) -> Result<String, JsError> {
        let source = argument("the source reference", source)?;
        Ok(text(
            &self
                .inner
                .relocate(&source, recorded_package_hash.as_deref()),
        ))
    }

    /// Why this document is never rewritten, when it is not.
    #[wasm_bindgen(js_name = writeBlock)]
    pub fn write_block(&self) -> Option<String> {
        self.inner
            .write_block()
            .map(|(code, reason)| json!({"code": code, "reason": reason}).to_string())
    }

    /// The package as it now stands, as the bytes of a file. Unchanged since
    /// opening, these are the bytes that were opened.
    pub fn bytes(&self) -> Result<Vec<u8>, JsError> {
        self.inner.bytes().map_err(engine_error)
    }
}
