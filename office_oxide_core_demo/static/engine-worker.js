// The office_oxide accessibility engine, off the UI thread.
//
// One session per worker: the authoritative package and revision of the open
// document live here. The page sends `{id, method, args}` and receives
// `{id, ok, result}` or `{id, ok:false, error:{code,message,detail}}`.
// Document bytes cross as transferred ArrayBuffers, never as JSON.

import init, { WasmA11ySession, WasmDocument } from './pkg/office_oxide_a11y.js';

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

// ---------- extraction and conversion (office_oxide's reader, not the session) ----------

const OOXML_OF = { doc: 'docx', xls: 'xlsx', ppt: 'pptx' };
const decoder = new TextDecoder();

function invalid(message, detail) {
  return new Error(JSON.stringify({ code: 'INVALID_ARGUMENT', message, detail }));
}

// The words of a document's text. A line that is only a rule (`---`) is the
// reader's own divider between slides or sheets, printed for some formats
// and not for others; it is not text of the document.
function wordsOf(text) {
  const body = text.replace(/^[ \t]*-{3,}[ \t]*$/gm, ' ').trim();
  return body ? body.split(/\s+/) : [];
}

/** Counts of everything in an IR that carries a `type`, with the sections and the text. */
function irStats(ir, text) {
  const types = {};
  const walk = (value) => {
    if (Array.isArray(value)) { for (const v of value) walk(v); return; }
    if (!value || typeof value !== 'object') return;
    if (typeof value.type === 'string') types[value.type] = (types[value.type] ?? 0) + 1;
    for (const key of Object.keys(value)) if (key !== 'data') walk(value[key]);
  };
  const sections = ir.sections ?? [];
  for (const section of sections) walk(section.elements);
  const words = wordsOf(text);
  return { sections: sections.length, types, characters: words.join(' ').length, words: words.length };
}

function openReader(bytes, format) {
  try {
    return new WasmDocument(bytes, format);
  } catch (e) {
    throw new Error(JSON.stringify({ code: 'INVALID_PACKAGE', message: String(e?.message ?? e) }));
  }
}

function sectionSummary(ir) {
  return (ir.sections ?? []).map((section, index) => {
    const types = {};
    for (const element of section.elements ?? []) types[element.type] = (types[element.type] ?? 0) + 1;
    return { index, title: section.title ?? null, elements: (section.elements ?? []).length, types };
  });
}

const methods = {
  // The current revision read by office_oxide's own reader: `kind` is text,
  // markdown, html or ir_json. `section` picks one IR section for ir_json.
  extract({ kind, section }) {
    const s = need();
    const doc = openReader(s.toBytes(), s.formatName());
    try {
      if (kind === 'sections') return sectionSummary(JSON.parse(decoder.decode(doc.toBuffer('ir_json'))));
      if (kind === 'ir_json' && section != null) {
        const ir = JSON.parse(decoder.decode(doc.toBuffer('ir_json')));
        const one = ir.sections?.[section];
        if (!one) throw invalid(`the document has no section ${section}`);
        return JSON.stringify(one);
      }
      return decoder.decode(doc.toBuffer(kind));
    } finally {
      doc.free();
    }
  },
  part({ name }) {
    const bytes = need().partBytes(name);
    if (!bytes) throw invalid(`the package has no part ${name}`);
    return { transfer: bytes.buffer };
  },
  relationships: () => need().relationshipsJson(),
  // A legacy .doc, .xls or .ppt as its OOXML sibling, with what was read
  // from the source set beside what a fresh read of the result finds.
  // `candidates` are the legacy formats to try, the likeliest first.
  convert({ bytes, candidates }) {
    const input = new Uint8Array(bytes);
    let source = null;
    let from = null;
    const tried = [];
    for (const format of candidates) {
      try { source = new WasmDocument(input, format); from = format; break; } catch (e) { tried.push({ format, error: String(e?.message ?? e) }); }
    }
    if (!source) throw new Error(JSON.stringify({ code: 'INVALID_PACKAGE', message: 'the file could not be read as a legacy Word, Excel or PowerPoint document', detail: { tried } }));
    try {
      const to = OOXML_OF[from];
      const before = irStats(JSON.parse(decoder.decode(source.toBuffer('ir_json'))), source.plainText());
      const damage = source.damage();
      const output = source.convertTo(to);
      const result = openReader(output, to);
      let after;
      let textKept;
      try {
        after = irStats(JSON.parse(decoder.decode(result.toBuffer('ir_json'))), result.plainText());
        textKept = wordsOf(source.plainText()).join(' ') === wordsOf(result.plainText()).join(' ');
      } finally {
        result.free();
      }
      const report = { from, to, sourceBytes: input.length, convertedBytes: output.length, before, after, textKept, damage, tried };
      return { value: { report, bytes: output.buffer }, transferList: [output.buffer] };
    } finally {
      source.free();
    }
  },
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
  proposals: ({ hints } = {}) => (hints ? need().proposalsWithLayoutJson(JSON.stringify(hints)) : need().proposalsJson()),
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
  adopt({ bytes, baseRevision, basePackageHash, label }) {
    const s = need();
    return { result: s.adoptJson(new Uint8Array(bytes), baseRevision, basePackageHash, label ?? undefined), state: s.stateJson() };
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
    if (result && Array.isArray(result.transferList)) {
      self.postMessage({ id, ok: true, result: result.value }, result.transferList);
    } else if (result && result.transfer instanceof ArrayBuffer) {
      self.postMessage({ id, ok: true, result: result.transfer }, [result.transfer]);
    } else {
      self.postMessage({ id, ok: true, result });
    }
  } catch (e) {
    self.postMessage({ id, ok: false, error: engineError(e) });
  }
};
