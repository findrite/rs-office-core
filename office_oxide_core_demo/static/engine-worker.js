// The office_oxide accessibility engine, off the UI thread.
//
// One session per worker: the authoritative package and revision of the open
// document live here. The page sends `{id, method, args}` and receives
// `{id, ok, result}` or `{id, ok:false, error:{code,message,detail}}`.
// Document bytes cross as transferred ArrayBuffers, never as JSON.

import init, { WasmA11ySession } from './pkg/office_oxide_a11y.js';

let ready = null;
let session = null;

function engineError(e) {
  const text = e && e.message ? e.message : String(e);
  try {
    const parsed = JSON.parse(text);
    if (parsed && parsed.code) return parsed;
  } catch { /* not an engine error */ }
  return { code: 'INTERNAL', message: text };
}

function need() {
  if (!session) throw new Error(JSON.stringify({ code: 'INVALID_ARGUMENT', message: 'no document is open' }));
  return session;
}

const methods = {
  open({ bytes, documentId }) {
    if (session) { session.free(); session = null; }
    session = new WasmA11ySession(new Uint8Array(bytes), documentId ?? undefined);
    return { format: session.formatName(), state: session.stateJson(), supported: session.supportedOperationsJson() };
  },
  close() { if (session) { session.free(); session = null; } return true; },
  state: () => need().stateJson(),
  snapshot: () => need().snapshotJson(),
  check: () => need().checkJson(),
  verify: ({ report }) => need().verifyJson(report),
  proposals: () => need().proposalsJson(),
  mapLayout: ({ evidence }) => need().mapLayoutJson(evidence),
  cell: ({ sheet, reference }) => need().cellJson(sheet, reference) ?? null,
  apply({ operations, changeSet, transaction, label }) {
    const s = need();
    let text = changeSet;
    if (!text) {
      const set = JSON.parse(s.changeSetJson(JSON.stringify(operations)));
      if (transaction) set.transaction = transaction;
      if (label) set.label = label;
      text = JSON.stringify(set);
    }
    return { changeSet: text, result: s.applyJson(text), state: s.stateJson() };
  },
  undo() { const s = need(); return { result: s.undoJson(), state: s.stateJson() }; },
  redo() { const s = need(); return { result: s.redoJson(), state: s.stateJson() }; },
  undoEntry({ seq }) { const s = need(); return { result: s.undoEntryJson(seq), state: s.stateJson() }; },
  bytes() { const b = need().toBytes(); return { transfer: b.buffer }; },
  originalBytes() { const b = need().originalBytes(); return { transfer: b.buffer }; },
  // Open bytes in a second, throwaway session: what a fresh reader sees in
  // an exported file, independent of the session that produced it.
  reopen({ bytes }) {
    const other = new WasmA11ySession(new Uint8Array(bytes), need().stateJson() ? JSON.parse(need().stateJson()).documentId : undefined);
    try {
      return { state: other.stateJson(), snapshot: other.snapshotJson(), check: other.checkJson() };
    } finally {
      other.free();
    }
  },
};

self.onmessage = async (event) => {
  const { id, method, args } = event.data;
  try {
    ready ??= init();
    await ready;
    const fn = methods[method];
    if (!fn) throw new Error(JSON.stringify({ code: 'INVALID_ARGUMENT', message: `unknown method ${method}` }));
    const result = fn(args ?? {});
    if (result && result.transfer instanceof ArrayBuffer) {
      self.postMessage({ id, ok: true, result: result.transfer }, [result.transfer]);
    } else {
      self.postMessage({ id, ok: true, result });
    }
  } catch (e) {
    self.postMessage({ id, ok: false, error: engineError(e) });
  }
};
