// SPDX-License-Identifier: MIT OR Apache-2.0
//! The accessibility engine for a Node or Electron process.
//!
//! The surface is the one the browser module has (`rs_office_a11y_wasm`),
//! with a numeric handle in place of the session object. [`check_host`]
//! judges the structure a live editor's adapter reports and holds no state.
//! [`open_document`] holds one OOXML package for the inspector, for a
//! snapshot, and for a corrected copy; every other call names it by handle.
//!
//! Everything crosses as JSON text or bytes. No credential, file path or
//! network address ever reaches this module, and it reads and writes no
//! file: the caller does, and passes the bytes.
//!
//! * Every call that touches a document returns a promise and runs on the
//!   libuv pool, so the JavaScript thread never parses, hashes or waits for
//!   a document another call is using. Calls on one handle run one at a
//!   time, in the order the pool takes them.
//! * A failure rejects with an `Error` whose message starts with a stable
//!   code (`LIMIT_EXCEEDED: …`): the engine's own codes, and
//!   `INTERNAL_ERROR` for a panic, which is caught in every worker and
//!   never takes the process down.
//! * At most [`MAX_DOCUMENTS`] documents are open at once. Opening one more
//!   fails; nothing is ever closed on the caller's behalf.

use std::any::Any;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use napi::bindgen_prelude::{AsyncTask, Buffer, ToNapiValue, TypeName};
use napi::{Env, Task};
use napi_derive::napi;
use rs_office_a11y::{A11yError, Limits, Session, host, inspect};
use serde::Serialize;
use serde_json::json;

/// Most documents open at once.
pub const MAX_DOCUMENTS: usize = 16;

/// A failure as the text JavaScript receives: `CODE: message`.
type Failure = String;

fn fail(code: &str, message: &str) -> Failure {
    format!("{code}: {message}")
}

fn engine_error(e: A11yError) -> Failure {
    let code = serde_json::to_value(e.code)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "ENGINE_ERROR".to_string());
    fail(&code, &e.message)
}

fn text<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

fn argument<T: serde::de::DeserializeOwned>(what: &str, json: &str) -> Result<T, Failure> {
    serde_json::from_str(json)
        .map_err(|e| fail("INVALID_ARGUMENT", &format!("{what} is not valid: {e}")))
}

fn panic_text(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message")
}

/// Run a body, turning a failure or a panic into the error JavaScript sees.
fn guard<T>(body: impl FnOnce() -> Result<T, Failure>) -> napi::Result<T> {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(failure)) => Err(napi::Error::from_reason(failure)),
        Err(payload) => Err(napi::Error::from_reason(fail(
            "INTERNAL_ERROR",
            &format!("the engine panicked: {}", panic_text(payload.as_ref())),
        ))),
    }
}

// ── The open documents ──

type Shared = Arc<Mutex<Session>>;

struct Registry {
    open: BTreeMap<u32, Shared>,
    /// Places held by documents that are being opened.
    reserved: usize,
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    open: BTreeMap::new(),
    reserved: 0,
});
static NEXT_HANDLE: AtomicU32 = AtomicU32::new(1);

/// The registry only ever inserts, removes and counts, so a panic elsewhere
/// cannot leave it half changed; a poisoned lock is still good.
fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A place in the registry, held while a document is being opened and given
/// back if opening fails or panics.
struct Place;

impl Place {
    fn reserve() -> Result<Place, Failure> {
        let mut registry = registry();
        if registry.open.len() + registry.reserved >= MAX_DOCUMENTS {
            return Err(fail(
                "LIMIT_EXCEEDED",
                &format!(
                    "{MAX_DOCUMENTS} documents are already open; close one with closeDocument before opening another"
                ),
            ));
        }
        registry.reserved += 1;
        Ok(Place)
    }

    fn fill(self, session: Session) -> u32 {
        let mut registry = registry();
        let handle = loop {
            let candidate = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);
            if candidate != 0 && !registry.open.contains_key(&candidate) {
                break candidate;
            }
        };
        registry.open.insert(handle, Arc::new(Mutex::new(session)));
        // Dropping `self` at the end of this call gives the reservation back.
        handle
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut registry = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
        registry.reserved = registry.reserved.saturating_sub(1);
    }
}

fn document(handle: u32) -> Result<Shared, Failure> {
    registry().open.get(&handle).cloned().ok_or_else(|| {
        fail("INVALID_ARGUMENT", &format!("no open document has the handle {handle}"))
    })
}

/// Run a body on the document a handle names. A document whose last call
/// panicked may be half changed, so it is refused from then on.
fn on_document<T>(
    handle: u32,
    body: impl FnOnce(&mut Session) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let shared = document(handle)?;
    let mut session = shared.lock().map_err(|_| {
        fail(
            "INTERNAL_ERROR",
            &format!(
                "an earlier call on the document {handle} panicked; close it and open the file again"
            ),
        )
    })?;
    body(&mut session)
}

// ── Work on the libuv pool ──

type Job<T> = Box<dyn FnOnce() -> Result<T, Failure> + Send>;

fn run<T>(job: &mut Option<Job<T>>) -> napi::Result<T> {
    let job = job
        .take()
        .ok_or_else(|| napi::Error::from_reason(fail("INTERNAL_ERROR", "the task ran twice")))?;
    guard(job)
}

/// A call whose result crosses as it is: JSON text, a handle, or nothing.
pub struct Work<T>(Option<Job<T>>);

impl<T> Task for Work<T>
where
    T: ToNapiValue + TypeName + Send + 'static,
{
    type Output = T;
    type JsValue = T;

    fn compute(&mut self) -> napi::Result<T> {
        run(&mut self.0)
    }

    fn resolve(&mut self, _env: Env, output: T) -> napi::Result<T> {
        Ok(output)
    }
}

/// A call whose result is the bytes of a file.
pub struct BytesWork(Option<Job<Vec<u8>>>);

impl Task for BytesWork {
    type Output = Vec<u8>;
    type JsValue = Buffer;

    fn compute(&mut self) -> napi::Result<Vec<u8>> {
        run(&mut self.0)
    }

    fn resolve(&mut self, _env: Env, output: Vec<u8>) -> napi::Result<Buffer> {
        Ok(output.into())
    }
}

fn work<T>(job: impl FnOnce() -> Result<T, Failure> + Send + 'static) -> AsyncTask<Work<T>>
where
    T: ToNapiValue + TypeName + Send + 'static,
{
    AsyncTask::new(Work(Some(Box::new(job))))
}

fn document_work<T>(
    handle: u32,
    body: impl FnOnce(&mut Session) -> Result<T, Failure> + Send + 'static,
) -> AsyncTask<Work<T>>
where
    T: ToNapiValue + TypeName + Send + 'static,
{
    work(move || on_document(handle, body))
}

// ── Exports ──

/// What this build is: versions, the rules it runs, the limits it applies
/// and the commit it was built from.
#[napi]
pub fn engine_info() -> napi::Result<String> {
    guard(|| {
        let limits = Limits::default();
        Ok(json!({
            "binding": "napi",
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
                "maxDocuments": MAX_DOCUMENTS,
            },
        })
        .to_string())
    })
}

/// Check the structure a live editor reports. `doc` and `capabilities` are
/// the adapter's `StructureDoc` and `Capabilities` as JSON; `level` is `AA`
/// or `AAA`. Resolves with the `CheckResult` as JSON.
#[napi]
pub fn check_host(doc: String, capabilities: String, level: String) -> AsyncTask<Work<String>> {
    work(move || {
        host::check_json(&doc, &capabilities, &level).map_err(|e| fail(e.code, &e.message))
    })
}

/// Open a DOCX, PPTX or XLSX file from its bytes, under the native limits of
/// [`engine_info`]. Resolves with the handle every other call takes.
#[napi]
pub fn open_document(bytes: Buffer, document_id: Option<String>) -> AsyncTask<Work<u32>> {
    // The buffer belongs to JavaScript and may be changed or collected once
    // this returns; the worker gets its own copy.
    let bytes = bytes.to_vec();
    work(move || {
        let place = Place::reserve()?;
        let session = Session::open_with(&bytes, document_id.as_deref(), &Limits::default())
            .map_err(engine_error)?;
        Ok(place.fill(session))
    })
}

/// Close a document and free what it holds. `false` when no open document
/// has the handle. A call already running on it finishes first.
#[napi]
pub fn close_document(handle: u32) -> napi::Result<bool> {
    guard(|| Ok(registry().open.remove(&handle).is_some()))
}

/// Document id, format, revision, hash and undo state.
#[napi]
pub fn state_json(handle: u32) -> AsyncTask<Work<String>> {
    document_work(handle, |s| Ok(text(&s.state())))
}

/// The structure read from the package.
#[napi]
pub fn snapshot_json(handle: u32) -> AsyncTask<Work<String>> {
    document_work(handle, |s| Ok(text(s.snapshot())))
}

/// The findings of the format's rule profile.
#[napi]
pub fn check_json(handle: u32) -> AsyncTask<Work<String>> {
    document_work(handle, |s| Ok(text(&s.check())))
}

/// Auto Tag suggestions. Suggestions, never facts about the file.
#[napi]
pub fn proposals_json(handle: u32) -> AsyncTask<Work<String>> {
    document_work(handle, |s| Ok(text(&s.proposals())))
}

/// Every entry of the package with its relationships.
#[napi]
pub fn parts_json(handle: u32) -> AsyncTask<Work<String>> {
    document_work(handle, |s| Ok(text(&inspect::parts(s.package()))))
}

/// The text of one part, up to `max_bytes`. `null` when the part is absent
/// or is not text.
#[napi]
pub fn part_text(handle: u32, name: String, max_bytes: u32) -> AsyncTask<Work<Option<String>>> {
    document_work(handle, move |s| {
        Ok(inspect::part_text(s.package(), &name, max_bytes as usize).map(|p| text(&p)))
    })
}

/// Where the look of one node comes from, level by level.
#[napi]
pub fn style_trace_json(handle: u32, node_id: String) -> AsyncTask<Work<String>> {
    document_work(handle, move |s| {
        s.style_trace(&node_id)
            .map(|t| text(&t))
            .map_err(engine_error)
    })
}

/// The style chain of one cell of a sheet (zero-based sheet, A1 reference).
#[napi]
pub fn style_trace_cell_json(
    handle: u32,
    sheet: u32,
    reference: String,
) -> AsyncTask<Work<String>> {
    document_work(handle, move |s| {
        s.style_trace_cell(sheet, &reference)
            .map(|t| text(&t))
            .map_err(engine_error)
    })
}

/// The document's reusable styles and its theme.
#[napi]
pub fn style_sheet_json(handle: u32) -> AsyncTask<Work<String>> {
    document_work(handle, |s| s.style_sheet().map(|t| text(&t)).map_err(engine_error))
}

/// The positions the file states, per slide, in EMU and points.
#[napi]
pub fn geometry_json(handle: u32) -> AsyncTask<Work<String>> {
    document_work(handle, |s| Ok(text(&s.geometry())))
}

/// What differs between the file as opened and as it now stands.
#[napi]
pub fn diff_json(handle: u32) -> AsyncTask<Work<String>> {
    document_work(handle, |s| {
        let original = s.original_package().map_err(engine_error)?;
        Ok(text(&inspect::diff(&original, s.package())))
    })
}

/// Wrap operations in a change set for the current revision.
#[napi]
pub fn change_set(handle: u32, operations: String) -> AsyncTask<Work<String>> {
    document_work(handle, move |s| {
        Ok(text(&s.change_set(argument("the operations", &operations)?)))
    })
}

/// Apply a change set to the copy held here. The file it came from is never
/// touched.
#[napi]
pub fn apply(handle: u32, change_set: String) -> AsyncTask<Work<String>> {
    document_work(handle, move |s| {
        let set = argument("the change set", &change_set)?;
        s.apply(&set).map(|r| text(&r)).map_err(engine_error)
    })
}

/// Undo the last change.
#[napi]
pub fn undo(handle: u32) -> AsyncTask<Work<String>> {
    document_work(handle, |s| s.undo().map(|r| text(&r)).map_err(engine_error))
}

/// Redo the change last undone.
#[napi]
pub fn redo(handle: u32) -> AsyncTask<Work<String>> {
    document_work(handle, |s| s.redo().map(|r| text(&r)).map_err(engine_error))
}

/// Where a source reference recorded elsewhere is in this package.
/// `recorded_package_hash` is the hash of the package it was recorded
/// against, when known.
#[napi]
pub fn relocate(
    handle: u32,
    source: String,
    recorded_package_hash: Option<String>,
) -> AsyncTask<Work<String>> {
    document_work(handle, move |s| {
        let source = argument("the source reference", &source)?;
        Ok(text(&s.relocate(&source, recorded_package_hash.as_deref())))
    })
}

/// Why this document is never rewritten, when it is not: `{code, reason}` as
/// JSON, or `null` when it can be.
#[napi]
pub fn write_block(handle: u32) -> AsyncTask<Work<Option<String>>> {
    document_work(handle, |s| {
        Ok(s.write_block()
            .map(|(code, reason)| json!({"code": code, "reason": reason}).to_string()))
    })
}

/// The package as it now stands, as the bytes of a file. Unchanged since
/// opening, these are the bytes that were opened.
#[napi]
pub fn bytes(handle: u32) -> AsyncTask<BytesWork> {
    AsyncTask::new(BytesWork(Some(Box::new(move || {
        on_document(handle, |s| s.bytes().map_err(engine_error))
    }))))
}
