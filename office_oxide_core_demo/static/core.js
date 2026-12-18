// Shared state and the two engines' clients.
//
// The office_oxide session in the worker is the only owner of the document:
// its package, its revision, its history. The page keeps light state here —
// the parsed snapshot, the last report, what is selected — and asks the
// worker for everything else. BetterOffice is handed the bytes of the
// current revision each time the revision changes, so both engines always
// work on the same package.

export const SCHEMA_VERSION = 1;

// ---------- small DOM helpers ----------

export const $ = (id) => document.getElementById(id);

export function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === false || value == null) continue;
    if (key === 'class') node.className = value;
    else if (key === 'text') node.textContent = value;
    else if (key === 'html') node.innerHTML = value;
    else if (key.startsWith('on')) node.addEventListener(key.slice(2), value);
    else if (key === 'dataset') Object.assign(node.dataset, value);
    else if (value === true) node.setAttribute(key, '');
    else node.setAttribute(key, value);
  }
  for (const child of children.flat()) {
    if (child == null || child === false) continue;
    node.append(child.nodeType ? child : document.createTextNode(String(child)));
  }
  return node;
}

/** Replace an element's children, leaving out null and false. */
export function fill(target, ...children) {
  target.replaceChildren(...children.flat().filter((c) => c != null && c !== false).map((c) => (c.nodeType ? c : document.createTextNode(String(c)))));
  return target;
}

export function esc(text) {
  return String(text ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

export function clip(text, n = 80) {
  const s = String(text ?? '').replace(/\s+/g, ' ').trim();
  return s.length > n ? `${s.slice(0, n - 1)}…` : s;
}

export function formatBytes(n) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(2)} MB`;
}

let toastTimer = null;
export function toast(message, isError = false) {
  const t = $('toast');
  t.textContent = message;
  t.classList.toggle('error', isError);
  t.classList.add('show');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.remove('show'), isError ? 7000 : 3500);
}

/** JSON as coloured HTML, cut at `limit` characters. */
export function jsonHtml(value, limit = 200000) {
  let text = typeof value === 'string' ? value : JSON.stringify(value, null, 2);
  let cut = false;
  if (text.length > limit) { text = text.slice(0, limit); cut = true; }
  const html = esc(text).replace(/(&quot;(?:\\.|[^\\&]|&(?!quot;))*?&quot;)(\s*:)?|\b(true|false)\b|\b(null)\b|(-?\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b)/g,
    (m, str, colon, bool, nul, num) => {
      if (str) return colon ? `<span class="json-key">${str}</span>${colon}` : `<span class="json-string">${str}</span>`;
      if (bool) return `<span class="json-bool">${bool}</span>`;
      if (nul) return `<span class="json-null">${nul}</span>`;
      return `<span class="json-number">${num}</span>`;
    });
  return cut ? `${html}\n<span class="json-null">… cut at ${limit.toLocaleString()} characters; download for the whole document</span>` : html;
}

export function download(name, data, type = 'application/json') {
  const blob = data instanceof Blob ? data : new Blob([typeof data === 'string' || data instanceof ArrayBuffer || ArrayBuffer.isView(data) ? data : JSON.stringify(data, null, 2)], { type });
  const url = URL.createObjectURL(blob);
  const a = el('a', { href: url, download: name });
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 5000);
}

// ---------- store ----------

const listeners = new Set();
export const state = {
  doc: null,            // {name, size, format, documentId, revision, packageHash, canUndo, canRedo, ledger}
  snapshot: null,
  nodes: new Map(),     // id -> node
  report: null,
  proposals: null,
  reviews: new Map(),   // proposal id -> 'accepted' | 'rejected'
  selection: { ids: [], source: null, note: null },
  finding: null,        // id of the finding in focus
  lastChangeSet: null,
  lastResult: null,
  layoutEvidence: null,
  sourceMap: null,
  renderNote: null,
  supported: [],
  layoutRegions: [],    // regions the layout model found, one entry per analysed view of the current revision
  conversion: null,     // {sourceName, sourceBytes, report} when the upload was a legacy file
  tab: 'preview',
};

export function on(fn) { listeners.add(fn); return () => listeners.delete(fn); }

export function set(patch, what = Object.keys(patch)) {
  Object.assign(state, patch);
  if (patch.snapshot !== undefined) state.nodes = new Map((patch.snapshot?.nodes ?? []).map((n) => [n.id, n]));
  for (const fn of listeners) {
    try { fn(what); } catch (e) { console.error(e); }
  }
}

export const node = (id) => state.nodes.get(id);

/** Select native nodes. `source` says where the selection came from so the place that made it does not react to itself. */
export function select(ids, source, note = null) {
  set({ selection: { ids: [...new Set(ids)].filter((id) => state.nodes.has(id)), source, note } }, ['selection']);
}

// ---------- engine client ----------

let worker = null;
let seq = 0;
const pending = new Map();

function ensureWorker() {
  if (worker) return worker;
  worker = new Worker(new URL('./engine-worker.js', import.meta.url), { type: 'module' });
  worker.onmessage = ({ data }) => {
    const p = pending.get(data.id);
    if (!p) return;
    pending.delete(data.id);
    if (data.ok) p.resolve(data.result); else p.reject(Object.assign(new Error(data.error.message), data.error));
  };
  worker.onerror = (e) => {
    for (const p of pending.values()) p.reject(new Error(`the engine worker failed: ${e.message || 'could not load'}`));
    pending.clear();
  };
  return worker;
}

export function engine(method, args = {}, transfer = []) {
  return new Promise((resolve, reject) => {
    const id = ++seq;
    pending.set(id, { resolve, reject });
    ensureWorker().postMessage({ id, method, args }, transfer);
  });
}

export function terminateEngine() {
  if (worker) worker.terminate();
  worker = null;
  for (const p of pending.values()) p.reject(Object.assign(new Error('cancelled'), { code: 'CANCELLED' }));
  pending.clear();
}

/** Bytes of the current revision, fresh from the coordinator. */
export async function currentBytes() {
  return new Uint8Array(await engine('bytes'));
}

function docFromState(sessionState, base) {
  return {
    ...base,
    documentId: sessionState.documentId,
    revision: sessionState.revision,
    packageHash: sessionState.packageHash,
    originalPackageHash: sessionState.originalPackageHash,
    canUndo: sessionState.canUndo,
    canRedo: sessionState.canRedo,
    ledger: sessionState.ledger,
  };
}

export function adoptState(sessionStateJson, base = state.doc) {
  return docFromState(JSON.parse(sessionStateJson), base);
}

// Hooks the viewer installs so a commit can refresh the rendering.
export const hooks = { reloadRenderer: async () => null };

async function afterRevision(reply, { quiet = false } = {}) {
  const result = JSON.parse(reply.result);
  const doc = adoptState(reply.state);
  if (!result.committed) {
    set({ lastResult: result, lastChangeSet: reply.changeSet ? JSON.parse(reply.changeSet) : state.lastChangeSet });
    return result;
  }
  const snapshot = JSON.parse(await engine('snapshot'));
  const earlier = state.report;
  const report = earlier ? JSON.parse(await engine('verify', { report: JSON.stringify(earlier) })) : null;
  const keep = state.selection.ids;
  set({
    doc, snapshot, report, proposals: null, reviews: new Map(),
    lastResult: result, lastChangeSet: reply.changeSet ? JSON.parse(reply.changeSet) : state.lastChangeSet,
    sourceMap: null, layoutEvidence: null,
  });
  // BetterOffice is given the new revision's bytes whether or not the change
  // can show, so the two engines never hold different packages.
  const renderNote = await hooks.reloadRenderer({ expectVisualChange: result.invalidation.layout });
  set({ renderNote, selection: { ids: keep.filter((id) => state.nodes.has(id)), source: 'commit', note: null } }, ['renderNote', 'selection']);
  if (!quiet) {
    const applied = result.operations.filter((o) => ['applied', 'undone', 'reapplied'].includes(o.status)).length;
    toast(`Revision ${result.revision}: ${applied} operation(s) committed${renderNote ? ` · ${renderNote}` : ''}`);
  }
  return result;
}

/** Send operations to the coordinator as one change set against the current revision. */
export async function commit(operations, { label, transaction } = {}) {
  const stamped = operations.map((op, i) => ({ ...op, operationId: `${op.operationId ?? op.kind}#${Date.now().toString(36)}${i}` }));
  try {
    const reply = await engine('apply', { operations: stamped, label, transaction });
    const result = await afterRevision(reply);
    const rejected = result.operations.filter((o) => o.status === 'rejected');
    if (rejected.length) toast(`${rejected.length} operation(s) rejected: ${rejected[0].reason}`, true);
    return result;
  } catch (e) {
    toast(`${e.code ?? 'Error'}: ${e.message}`, true);
    throw e;
  }
}

/** Send a complete change set, as imported JSON. Its base revision and hash are checked by the coordinator. */
export async function commitChangeSet(changeSetText) {
  const reply = await engine('apply', { changeSet: changeSetText });
  return afterRevision(reply);
}

/** Hand a whole file saved by an editor to the coordinator as the next revision. `base` is the revision it was edited from. */
export async function adoptBytes(bytes, base, label) {
  const reply = await engine('adopt', { bytes: bytes.buffer, baseRevision: base.revision, basePackageHash: base.packageHash, label }, [bytes.buffer]);
  return afterRevision(reply);
}

export async function undo() {
  try { return await afterRevision(await engine('undo')); } catch (e) { toast(`${e.code ?? 'Error'}: ${e.message}`, true); throw e; }
}

export async function redo() {
  try { return await afterRevision(await engine('redo')); } catch (e) { toast(`${e.code ?? 'Error'}: ${e.message}`, true); throw e; }
}

export async function undoEntry(seq) {
  try { return await afterRevision(await engine('undoEntry', { seq })); } catch (e) { toast(`${e.code ?? 'Error'}: ${e.message}`, true); throw e; }
}

export async function runCheck() {
  const report = JSON.parse(await engine('check'));
  set({ report });
  return report;
}

export async function runProposals() {
  // Regions the Layout Detection tab found on this revision go in as evidence.
  const key = `${state.doc.documentId}@${state.doc.revision}`;
  const views = (state.layoutRegions ?? []).filter((v) => v.key === key);
  const hints = views.length ? {
    schemaVersion: SCHEMA_VERSION, documentId: state.doc.documentId, revision: state.doc.revision, model: views[0].model ?? '',
    regions: views.flatMap((v) => v.regions.map((r) => ({ label: r.label, score: r.score, nodeIds: r.nodeIds }))),
  } : null;
  const proposals = JSON.parse(await engine('proposals', { hints }));
  proposals.layoutViews = views.map((v) => v.label);
  set({ proposals, reviews: new Map() });
  return proposals;
}

/** Whether an operation kind can be written for a node, with the reason when it cannot. */
export function capability(n, kind) {
  const cap = n?.capabilities?.find((c) => c.kind === kind);
  if (cap) return cap;
  return { kind, supported: false, reason: state.supported.includes(kind) ? 'this kind of object does not carry the property' : `${state.doc?.format ?? 'this format'} has no native writer for it` };
}

export function kindLabel(n) {
  const names = {
    document: 'Document', story: 'Story', paragraph: 'P', table: 'Table', tableRow: 'TR', tableCell: 'TC', image: 'Picture', shape: 'Shape', group: 'Group',
    connector: 'Connector', graphicFrame: 'Graphic', chart: 'Chart', hyperlink: 'Link', slide: 'Slide', notes: 'Notes', sheet: 'Sheet', cell: 'Cell',
    sheetTable: 'Table', mergedRange: 'Merge', definedName: 'Name',
  };
  const s = n.semantics ?? {};
  if (n.kind === 'paragraph' && s.role === 'heading') return `H${s.level}`;
  if (n.kind === 'paragraph' && s.role === 'title') return 'Title';
  if (n.kind === 'paragraph' && s.role === 'listItem') return 'LI';
  if (s.role === 'slideTitle') return 'Slide title';
  return names[n.kind] ?? n.kind;
}

export function nodeLabel(n, max = 60) {
  const s = n.semantics ?? {};
  const c = n.context ?? {};
  if (n.kind === 'slide') return `Slide ${c.slide + 1}${s.title ? ` — ${clip(s.title, max)}` : ''}`;
  if (n.kind === 'sheet') return s.name;
  if (n.kind === 'story') return `${c.story} (${n.source.part})`;
  if (n.kind === 'cell') return `${c.range}: ${clip(n.text, max)}`;
  if (n.kind === 'mergedRange' || n.kind === 'sheetTable') return `${s.name ?? ''} ${c.range ?? ''}`.trim();
  if (n.text) return clip(n.text, max);
  return s.alt_text ?? s.altText ?? s.name ?? '';
}
