// Page bootstrap: upload, format detection, tabs and the document sidebar.

import { $, el, fill, state, set, on, select, engine, terminateEngine, toast, formatBytes, clip, adoptState, runCheck } from './core.js';
import * as viewer from './viewer.js';
import { initPanels } from './panels.js';

const MODES = { preview: 'read', structure: 'tag', autotag: 'tag', checker: 'tag', edit: 'edit' };
const UNIT = { docx: 'Pages', pptx: 'Slides', xlsx: 'Sheets' };
const FORMAT_NAME = { docx: 'Word (DOCX)', pptx: 'PowerPoint (PPTX)', xlsx: 'Excel (XLSX)' };

let loadToken = 0;

// ---------- tabs ----------

function activateTab(name, focus = false) {
  for (const tab of document.querySelectorAll('.tab')) {
    const active = tab.dataset.tab === name;
    tab.classList.toggle('active', active);
    tab.setAttribute('aria-selected', active ? 'true' : 'false');
    tab.tabIndex = active ? 0 : -1;
    if (active && focus) tab.focus();
  }
  for (const panel of document.querySelectorAll('.tab-content')) panel.classList.toggle('active', panel.id === `tab-${name}`);
  const slot = document.querySelector(`#tab-${name} .viewer-slot`);
  if (slot && state.doc) viewer.attach(slot, MODES[name]);
  set({ tab: name }, ['tab']);
}

$('tabs').addEventListener('click', (e) => {
  const tab = e.target.closest('.tab');
  if (tab) activateTab(tab.dataset.tab);
});
$('tabs').addEventListener('keydown', (e) => {
  const tabs = [...document.querySelectorAll('.tab')];
  const at = tabs.indexOf(document.activeElement);
  if (at < 0) return;
  const next = e.key === 'ArrowRight' ? at + 1 : e.key === 'ArrowLeft' ? at - 1 : e.key === 'Home' ? 0 : e.key === 'End' ? tabs.length - 1 : null;
  if (next == null) return;
  e.preventDefault();
  activateTab(tabs[(next + tabs.length) % tabs.length].dataset.tab, true);
});

// ---------- loading ----------

function progress(text) {
  $('loadStatus').hidden = !text;
  $('loadStatusText').textContent = text ?? '';
}

function fail(message) {
  progress(null);
  $('loadError').hidden = false;
  $('loadError').textContent = message;
}

function explain(e, name) {
  switch (e.code) {
    case 'INVALID_PACKAGE': return `${name} could not be opened: it is not a readable Office package. ${e.message} Legacy .doc, .ppt and .xls files must be saved as .docx, .pptx or .xlsx first; a password-protected file must have its password removed.`;
    case 'UNSUPPORTED_FORMAT': return `${name} is a ZIP package, but not a Word, PowerPoint or Excel document.`;
    case 'LIMIT_EXCEEDED': return `${name} is too large for this demo: ${e.message}`;
    case 'CANCELLED': return null;
    default: return `${name} could not be opened: ${e.message}`;
  }
}

async function openBytes(buffer, name) {
  const token = ++loadToken;
  const stale = () => token !== loadToken;
  $('loadError').hidden = true;
  progress('Reading the package');
  const bytes = new Uint8Array(buffer);
  if (bytes.length < 4 || bytes[0] !== 0x50 || bytes[1] !== 0x4b) {
    const ole = bytes[0] === 0xd0 && bytes[1] === 0xcf;
    return fail(ole
      ? `${name} is a legacy binary Office file or an encrypted one. Save it as .docx, .pptx or .xlsx (and remove any password) and upload that.`
      : `${name} is not an Office package: a .docx, .pptx or .xlsx file is a ZIP archive, and this file is not.`);
  }
  try {
    // The engine decides the format from the package's content types, not from the file name.
    const opened = await engine('open', { bytes: bytes.slice().buffer });
    if (stale()) return;
    const format = opened.format;
    progress('Reading native structure');
    const snapshot = JSON.parse(await engine('snapshot'));
    if (stale()) return;
    viewer.closeRenderer();
    set({
      doc: adoptState(opened.state, { name, size: bytes.length, format }), snapshot, supported: JSON.parse(opened.supported),
      report: null, proposals: null, reviews: new Map(), selection: { ids: [], source: null, note: null }, finding: null,
      lastChangeSet: null, lastResult: null, layoutEvidence: null, sourceMap: null, renderNote: null,
    });
    const renderer = await viewer.openRenderer(format, bytes, (text) => { if (!stale()) progress(text); });
    if (stale()) { renderer.dispose(); return; }
    set({ doc: { ...state.doc, units: renderer.count, renderer: renderer.renderer, fonts: [...(renderer.fonts ?? new Map())] } });
    for (const panel of document.querySelectorAll('.tab-content')) {
      panel.querySelector('[data-empty]').hidden = true;
      panel.querySelector('[data-panel]').hidden = false;
    }
    activateTab(state.tab);
    progress('Checking accessibility');
    await runCheck();
    progress(null);
    toast(`${name} opened: ${FORMAT_NAME[format]}, ${renderer.count} ${UNIT[format].toLowerCase()}`);
  } catch (e) {
    if (stale()) return;
    console.error(e);
    const message = explain(e, name);
    if (message) fail(message);
  }
}

async function openFile(file) {
  if (!file) return;
  progress(`Reading ${file.name}`);
  openBytes(await file.arrayBuffer(), file.name);
}

$('loadCancel').addEventListener('click', () => {
  loadToken += 1;
  terminateEngine();
  progress(null);
  toast('Loading cancelled');
});

const uploadArea = $('uploadArea');
uploadArea.addEventListener('click', () => $('fileInput').click());
$('fileInput').addEventListener('change', (e) => { openFile(e.target.files[0]); e.target.value = ''; });
for (const type of ['dragenter', 'dragover']) {
  document.addEventListener(type, (e) => { e.preventDefault(); uploadArea.classList.add('dragover'); });
}
for (const type of ['dragleave', 'drop']) {
  document.addEventListener(type, (e) => { e.preventDefault(); uploadArea.classList.remove('dragover'); });
}
document.addEventListener('drop', (e) => openFile(e.dataTransfer?.files?.[0]));

// ---------- sidebar ----------

on((what) => {
  if (!what.includes('doc') && !what.includes('snapshot')) return;
  const d = state.doc;
  $('docInfo').hidden = !d;
  if (!d) return;
  $('infoFilename').textContent = d.name;
  $('infoFilename').title = d.name;
  $('infoFormat').textContent = d.format.toUpperCase();
  $('infoSize').textContent = formatBytes(d.size);
  $('infoUnitLabel').textContent = UNIT[d.format];
  $('infoUnits').textContent = d.units ?? '—';
  $('infoRevision').textContent = String(d.revision);
  $('infoParts').textContent = `${state.snapshot?.parts.filter((p) => p.interpreted).length ?? 0} read / ${state.snapshot?.parts.length ?? 0}`;
  $('infoNodes').textContent = (state.snapshot?.nodes.length ?? 0).toLocaleString();
  $('infoHash').textContent = d.packageHash;
  $('infoId').textContent = d.documentId;
  const indicator = $('docIndicator');
  indicator.textContent = d.revision === 0 ? 'Original document · no changes applied' : `Revision ${d.revision} · ${d.ledger.filter((l) => l.state === 'applied').length} change(s) applied`;
  indicator.classList.toggle('derived', d.revision > 0);
  for (const line of document.querySelectorAll('[data-docline]')) line.textContent = `${clip(d.name, 40)} · rev ${d.revision} · ${d.packageHash.slice(0, 12)}`;
  $('rendererInfo').hidden = !d.renderer;
  fill($('rendererList'), 
    el('li', {}, el('b', {}, d.renderer ?? '')),
    ...(d.fonts ?? []).map(([family, note]) => el('li', {}, el('b', {}, family), ` — ${note}`)),
  );
  const gaps = state.snapshot?.coverage ?? [];
  const unread = state.snapshot?.parts.filter((p) => !p.interpreted && !/\.rels$|Content_Types|\.(png|jpe?g|gif|emf|wmf|bin|svg|tiff?)$/i.test(p.name)) ?? [];
  $('coverageInfo').hidden = gaps.length + unread.length === 0;
  fill($('coverageList'), 
    ...gaps.map((g) => el('li', {}, el('b', {}, g.area), ` — ${g.detail}`)),
    unread.length > 0 && el('li', {}, el('b', {}, `${unread.length} part(s) preserved, not interpreted`), `: ${clip(unread.map((p) => p.name.split('/').pop()).join(', '), 160)}`),
  );
});

// ---------- start ----------

initPanels();
fetch('/api/status').then((r) => r.json()).then((status) => {
  const missing = Object.entries(status.packages).filter(([name, ok]) => !ok && ['docx', 'pptx', 'xlsx', 'fonts'].includes(name)).map(([name]) => name);
  if (!status.engine) fail('The office_oxide WASM package is not built (static/pkg is missing). Build it as the README says and reload.');
  else if (missing.length) fail(`BetterOffice package(s) not built: ${missing.join(', ')}. Documents in those formats cannot be rendered until they are; see the README.`);
  if (status.samples.length) {
    $('samples').hidden = false;
    fill($('sampleButtons'), ...status.samples.map((name) => el('button', {
      class: 'btn small', type: 'button', onclick: async () => {
        progress(`Fetching ${name}`);
        const response = await fetch(`/samples/${name}`);
        if (!response.ok) return fail(`${name} could not be fetched`);
        openBytes(await response.arrayBuffer(), name);
      },
    }, name)));
  }
}).catch(() => {});

// For the browser check script and for poking at the demo from the console.
window.officeDemo = { state, viewer, engine, select };

window.addEventListener('resize', () => { if (state.doc) viewer.render(); });
