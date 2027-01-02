/*
 * rs_office_a11y_napi — the accessibility engine for a Node or Electron
 * process.
 *
 * Hand-written; mirrors `src/lib.rs`. The surface is the one the browser
 * module has (`rs_office_a11y_wasm`), with a numeric handle in place of the
 * `OfficeSession` object.
 *
 * Payloads are JSON text or bytes. Nothing here takes a file path, a
 * credential or a network address: the caller reads the file and passes its
 * bytes, and writes the bytes `bytes()` returns.
 *
 * Threads: every call that takes a handle, and `checkHost`, runs on the
 * libuv pool and returns a promise, so the JavaScript thread never parses or
 * hashes a document. Calls on one handle run one at a time. `engineInfo` and
 * `closeDocument` are synchronous and do no work on a document.
 *
 * Errors: a failure rejects (or, for the two synchronous calls, throws) with
 * an `Error` whose `message` is `CODE: message`. `CODE` is one of
 * `EngineCode` below; take it with `message.slice(0, message.indexOf(':'))`.
 *
 * Documents: at most 16 are open at once (`engineInfo().limits.maxDocuments`).
 * `openDocument` past that rejects with `LIMIT_EXCEEDED`; no document is
 * ever closed on the caller's behalf, so call `closeDocument` when done.
 */

/** The codes a rejection's message can start with. */
export type EngineCode =
  | 'INVALID_PACKAGE'
  | 'UNSUPPORTED_FORMAT'
  | 'INVALID_XML'
  | 'UNSUPPORTED_ENCODING'
  | 'LIMIT_EXCEEDED'
  | 'INVALID_ARGUMENT'
  | 'SCHEMA_MISMATCH'
  | 'DOCUMENT_MISMATCH'
  | 'REVISION_STALE'
  | 'TARGET_NOT_FOUND'
  | 'TARGET_STALE'
  | 'TARGET_AMBIGUOUS'
  | 'PRECONDITION_FAILED'
  | 'OPERATION_UNSUPPORTED'
  | 'OPERATION_BLOCKED'
  | 'PATCH_CONFLICT'
  | 'PATCH_INVALID'
  | 'NOTHING_TO_UNDO'
  | 'UNDO_BLOCKED'
  /** Only from this binding: a panic in the engine, caught. A handle whose call panicked is refused from then on; close it and open the file again. */
  | 'INTERNAL_ERROR';

/** What `JSON.parse(engineInfo())` gives. */
export interface EngineInfo {
  binding: 'napi';
  engineVersion: string;
  crateVersion: string;
  /** The commit the addon was built from, or `unknown`. */
  sourceCommit: string;
  /** Whether tracked files differed from that commit when it was built. */
  sourceDirty: boolean;
  hostSchema: number;
  packageSchema: number;
  hostRules: string[];
  limits: {
    maxInputBytes: number;
    maxEntries: number;
    maxTotalBytes: number;
    maxEntryBytes: number;
    maxRatio: number;
    maxXmlDepth: number;
    maxDocuments: number;
  };
}

/** An open document. A positive integer, never reused while the process lives. */
export type DocumentHandle = number;

/** What this build is, as JSON: see `EngineInfo`. */
export function engineInfo(): string;

/**
 * Check the structure a live editor reports. `doc` and `capabilities` are
 * the adapter's `StructureDoc` and `Capabilities` as JSON; `level` is `AA`
 * or `AAA`. Resolves with the `CheckResult` as JSON. Holds no state.
 */
export function checkHost(doc: string, capabilities: string, level: string): Promise<string>;

/**
 * Open a DOCX, PPTX or XLSX file from its bytes, under the native limits of
 * `engineInfo()`. The bytes are copied before this returns. `documentId`
 * names the document in every contract; without it an id is derived from
 * the file's hash.
 */
export function openDocument(bytes: Buffer, documentId?: string | null): Promise<DocumentHandle>;

/**
 * Close a document and free what it holds. `false` when no open document has
 * the handle. A call already running on it finishes first.
 */
export function closeDocument(handle: DocumentHandle): boolean;

/** `SessionState` as JSON: document id, format, revision, hashes, undo state and history. */
export function stateJson(handle: DocumentHandle): Promise<string>;

/** `DocumentSnapshot` as JSON: the structure read from the package. */
export function snapshotJson(handle: DocumentHandle): Promise<string>;

/** `CheckReport` as JSON: the findings of the format's rule profile. */
export function checkJson(handle: DocumentHandle): Promise<string>;

/** `ProposalSet` as JSON: Auto Tag suggestions. Suggestions, never facts about the file. */
export function proposalsJson(handle: DocumentHandle): Promise<string>;

/** `PartView[]` as JSON: every entry of the package with its relationships. */
export function partsJson(handle: DocumentHandle): Promise<string>;
/** Where the look of one node comes from, level by level (JSON of StyleTrace). */
export function styleTraceJson(handle: DocumentHandle, nodeId: string): Promise<string>;
/** The style chain of one cell: zero-based sheet, A1 reference. */
export function styleTraceCellJson(handle: DocumentHandle, sheet: number, reference: string): Promise<string>;
/** The document's reusable styles and its theme. */
export function styleSheetJson(handle: DocumentHandle): Promise<string>;
/** The positions the file states, per slide, in EMU and points. */
export function geometryJson(handle: DocumentHandle): Promise<string>;

/**
 * `PartText` as JSON: the text of one part, up to `maxBytes` (an unsigned
 * 32-bit integer). `null` when the part is absent or is not UTF-8 text.
 */
export function partText(handle: DocumentHandle, name: string, maxBytes: number): Promise<string | null>;

/** `PartDiff[]` as JSON: what differs between the file as opened and as it now stands. */
export function diffJson(handle: DocumentHandle): Promise<string>;

/** Wrap `Operation[]` (as JSON) in a `ChangeSet` (as JSON) for the current revision. */
export function changeSet(handle: DocumentHandle, operationsJson: string): Promise<string>;

/**
 * Apply a `ChangeSet` (as JSON) to the copy held under the handle. Resolves
 * with the `PatchResult` as JSON, which says per operation whether it was
 * applied and verified; read `committed`. Rejects when the set as a whole is
 * not admissible (`SCHEMA_MISMATCH`, `DOCUMENT_MISMATCH`, `REVISION_STALE`).
 */
export function apply(handle: DocumentHandle, changeSetJson: string): Promise<string>;

/** Undo the last change. Resolves with the `PatchResult` as JSON. */
export function undo(handle: DocumentHandle): Promise<string>;

/** Redo the change last undone. Resolves with the `PatchResult` as JSON. */
export function redo(handle: DocumentHandle): Promise<string>;

/**
 * Where a `SourceRef` (as JSON) recorded elsewhere is in this package.
 * `recordedPackageHash` is the hash of the package it was recorded against,
 * when known. Resolves with the `Relocation` as JSON.
 */
export function relocate(
  handle: DocumentHandle,
  sourceJson: string,
  recordedPackageHash?: string | null,
): Promise<string>;

/**
 * Why this document is never rewritten, when it is not: `{"code","reason"}`
 * as JSON for a signed or strict-conformance document, else `null`.
 */
export function writeBlock(handle: DocumentHandle): Promise<string | null>;

/**
 * The package as it now stands, as the bytes of a file. Unchanged since
 * opening, these are exactly the bytes that were opened.
 */
export function bytes(handle: DocumentHandle): Promise<Buffer>;
