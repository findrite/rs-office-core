// The document viewer: BetterOffice's rendering on a canvas, with a DOM layer
// over it that carries what the canvas cannot — text a browser can select and
// copy, one focusable element per native object, and selection and issue
// highlights.
//
// Coordinates: every adapter reports geometry in CSS pixels at zoom 1 with
// the origin at the top-left of the page, slide or sheet viewport. The layer
// multiplies by the zoom; the canvas is drawn at zoom × devicePixelRatio.
// Scroll position never enters the geometry: for a sheet it selects which
// part of the grid the adapter lays out, and the fragments it returns are
// local to that viewport.

import { fill, state, set, on, select, engine, el, clip, toast, hooks, currentBytes, node, kindLabel, nodeLabel, SCHEMA_VERSION } from './core.js';

const adapters = {
  pptx: () => import('./render/pptx.js'),
  xlsx: () => import('./render/xlsx.js'),
  docx: () => import('./render/docx.js'),
};

const view = {
  renderer: null, index: 0, zoom: 1, mode: 'read', layoutRevision: 0,
  frags: [], token: 0, hits: [], hitAt: -1, flash: null, scroll: { x: 0, y: 0 }, pending: null,
};

let root, stage, page, sticky, canvas, layer, indexSelect, zoomLabel, searchInput, hitLabel, statusLine, unitLabel;

export function mount() {
  if (root) return root;
  indexSelect = el('select', { id: 'vwIndex', 'aria-label': 'Go to', onchange: () => show(Number(indexSelect.value)) });
  zoomLabel = el('span', { class: 'ct-muted', 'aria-live': 'polite', style: 'min-width:44px;text-align:center' }, '100%');
  searchInput = el('input', { type: 'search', id: 'vwSearch', placeholder: 'Search text…', 'aria-label': 'Search the document', style: 'width:170px', onkeydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); e.shiftKey ? stepHit(-1) : (view.hits.length && searchInput.value === view.query ? stepHit(1) : search()); } } });
  hitLabel = el('span', { class: 'ct-muted', 'aria-live': 'polite' });
  unitLabel = el('span', { class: 'ct-muted' }, 'Page');
  canvas = el('canvas', { 'aria-hidden': 'true' });
  layer = el('div', { class: 'viewer-layer', role: 'group' });
  sticky = el('div', { style: 'position:relative' }, canvas, layer);
  page = el('div', { class: 'viewer-page' }, sticky);
  stage = el('div', { class: 'viewer-stage', tabindex: '0', role: 'region', 'aria-label': 'Rendered document' }, page);
  statusLine = el('div', { class: 'viewer-status', role: 'status' });
  const button = (label, title, fn) => el('button', { class: 'btn small', type: 'button', title, 'aria-label': title, onclick: fn }, label);
  root = el('div', { class: 'viewer mode-read' },
    el('div', { class: 'ct-toolbar' },
      button('◀', 'Previous', () => show(view.index - 1)), unitLabel, indexSelect, button('▶', 'Next', () => show(view.index + 1)),
      button('−', 'Zoom out', () => setZoom(view.zoom / 1.2)), zoomLabel, button('+', 'Zoom in', () => setZoom(view.zoom * 1.2)), button('Fit', 'Fit width', fit),
      searchInput, button('Find', 'Find', search), button('↑', 'Previous match', () => stepHit(-1)), button('↓', 'Next match', () => stepHit(1)), hitLabel,
      button('Copy text', 'Copy the text of this view, or of the selection', copyText),
    ),
    stage, statusLine);
  stage.addEventListener('scroll', onScroll, { passive: true });
  stage.addEventListener('keydown', onStageKey);
  layer.addEventListener('pointerdown', onPointerDown);
  on((what) => {
    if (what.includes('selection')) { paintSelection(); if (state.selection.source !== 'canvas' && state.selection.ids.length) reveal(state.selection.ids[0], false); }
    if (what.includes('report') || what.includes('tab')) paintIssues();
    if (what.includes('renderNote')) paintStatus();
  });
  hooks.reloadRenderer = reload;
  return root;
}

/** Move the one viewer into a tab's slot and set what pointing at the document does there. */
export function attach(slot, mode) {
  mount();
  if (root.parentElement !== slot) slot.append(root);
  view.mode = mode;
  root.className = `viewer mode-${mode}`;
  stage.setAttribute('aria-label', mode === 'read' ? 'Rendered document, read only' : mode === 'tag' ? 'Rendered document: click an object or draw a box to select native targets' : 'Rendered document: click text to edit it');
  if (view.renderer) requestAnimationFrame(() => render());
}

export const current = () => ({ ...view });

export async function openRenderer(format, bytes, onProgress) {
  mount();
  const loader = adapters[format];
  if (!loader) throw new Error(`no renderer for ${format}`);
  const adapter = await loader();
  const renderer = await adapter.open(bytes, {
    onProgress,
    // Native drawing anchors of a sheet, for adapters whose display list does not identify drawings.
    nativeText: (sheet, ref) => {
      const s = (state.snapshot?.nodes ?? []).find((n) => n.kind === 'sheet' && n.context?.sheet === sheet);
      return s ? node(`${s.id}#${ref}`)?.text ?? null : null;
    },
    anchors: (sheet) => (state.snapshot?.nodes ?? []).filter((n) => n.context?.sheet === sheet && n.context.anchorCells).map((n) => ({ anchorIndex: n.context.anchorIndex, cells: n.context.anchorCells })),
  });
  view.renderer?.dispose();
  view.renderer = renderer;
  view.layoutRevision += 1;
  view.index = Math.min(view.index, renderer.count - 1);
  view.scroll = { x: 0, y: 0 };
  view.hits = []; view.hitAt = -1; hitLabel.textContent = '';
  fill(indexSelect, ...Array.from({ length: renderer.count }, (_, i) => el('option', { value: i }, renderer.label(i))));
  unitLabel.textContent = renderer.unit;
  view.autoFit = true;
  return renderer;
}

export function closeRenderer() {
  view.renderer?.dispose();
  view.renderer = null;
  view.index = 0;
  view.frags = [];
  layer?.replaceChildren();
}

function pixelHash() {
  try {
    const small = el('canvas', { width: 96, height: 96 });
    const ctx = small.getContext('2d', { willReadFrequently: true });
    ctx.drawImage(canvas, 0, 0, 96, 96);
    const data = ctx.getImageData(0, 0, 96, 96).data;
    let h = 2166136261;
    for (let i = 0; i < data.length; i += 1) { h ^= data[i]; h = Math.imul(h, 16777619); }
    return h >>> 0;
  } catch { return null; }
}

/** Give BetterOffice the bytes of the current revision and draw the same view again. */
async function reload({ expectVisualChange } = {}) {
  if (!view.renderer || !state.doc) return null;
  const before = pixelHash();
  const keep = { index: view.index, scroll: { ...view.scroll } };
  const bytes = await currentBytes();
  await openRenderer(state.doc.format, bytes);
  view.autoFit = false;
  view.index = Math.min(keep.index, view.renderer.count - 1);
  view.scroll = keep.scroll;
  await render();
  const after = pixelHash();
  if (before == null || after == null) return null;
  if (before === after) return 'rendering of this view unchanged (pixel comparison)';
  return expectVisualChange ? 'rendering of this view changed, as the operation said it could' : 'rendering of this view changed although the operation was metadata-only — look at it';
}

export async function show(index) {
  if (!view.renderer) return;
  const next = Math.max(0, Math.min(view.renderer.count - 1, index));
  if (next !== view.index) view.scroll = { x: 0, y: 0 };
  view.index = next;
  indexSelect.value = String(next);
  await render();
}

function setZoom(z) {
  view.zoom = Math.max(0.25, Math.min(4, z));
  render();
}

function fit() {
  if (!view.renderer || view.renderer.scrolling) return setZoom(1);
  const size = view.renderer.size(view.index);
  setZoom((stage.clientWidth - 28) / size.width);
}

let scrollTimer = null;
function onScroll() {
  if (!view.renderer?.scrolling) return;
  view.scroll = { x: stage.scrollLeft / view.zoom, y: stage.scrollTop / view.zoom };
  cancelAnimationFrame(scrollTimer);
  const at = { ...view.scroll };
  scrollTimer = requestAnimationFrame(() => { if (at.x !== view.rendered?.x || at.y !== view.rendered?.y) render({ keepScroll: true }); });
}

let rendering = false;
let queued = null;

/**
 * Draw the current view. Renders never overlap: a request that arrives while
 * one is in flight runs after it, so the canvas, the fragments and the source
 * map on screen always come from the same layout.
 */
export async function render(options = {}) {
  if (rendering) { queued = options; return; }
  rendering = true;
  try {
    await renderOnce(options);
  } finally {
    rendering = false;
    if (queued) { const next = queued; queued = null; render(next); }
  }
}

async function renderOnce({ keepScroll = false } = {}) {
  const r = view.renderer;
  if (!r || !root.isConnected) return;
  const token = ++view.token;
  zoomLabel.textContent = `${Math.round(view.zoom * 100)}%`;
  indexSelect.value = String(view.index);
  let result;
  if (r.scrolling) {
    const content = r.contentSize(view.index);
    const vw = Math.max(200, stage.clientWidth - 26);
    const vh = Math.max(200, Math.min(stage.clientHeight - 26, window.innerHeight * 0.7));
    page.style.width = `${Math.max(vw, content.width * view.zoom)}px`;
    page.style.height = `${Math.max(vh, content.height * view.zoom)}px`;
    stage.style.height = '70vh';
    page.style.background = 'transparent';
    page.style.boxShadow = 'none';
    Object.assign(sticky.style, { position: 'sticky', top: '0', left: '0', width: `${vw}px`, height: `${vh}px`, background: '#fff' });
    if (!keepScroll) { stage.scrollLeft = view.scroll.x * view.zoom; stage.scrollTop = view.scroll.y * view.zoom; }
    // The stage clamps a scroll position it cannot reach; lay out what it actually shows.
    view.scroll = { x: stage.scrollLeft / view.zoom, y: stage.scrollTop / view.zoom };
    view.rendered = { ...view.scroll };
    view.viewportBox = { x: view.scroll.x, y: view.scroll.y, width: vw / view.zoom, height: vh / view.zoom };
    result = await r.renderViewport(view.index, canvas, view.zoom, { x: view.scroll.x, y: view.scroll.y, width: vw / view.zoom, height: vh / view.zoom });
  } else {
    const size = r.size(view.index);
    // A page wider than the stage opens fitted to it; zooming afterwards is the reader's choice.
    if (view.autoFit && stage.clientWidth > 100) {
      view.autoFit = false;
      if (size.width > stage.clientWidth - 28) view.zoom = Math.max(0.25, (stage.clientWidth - 28) / size.width);
      zoomLabel.textContent = `${Math.round(view.zoom * 100)}%`;
    }
    page.style.width = `${size.width * view.zoom}px`;
    page.style.height = `${size.height * view.zoom}px`;
    stage.style.height = '';
    page.style.background = '#fff';
    page.style.boxShadow = '';
    Object.assign(sticky.style, { position: 'relative', top: '', left: '', width: '100%', height: '100%', background: '' });
    result = await r.render(view.index, canvas, view.zoom);
  }
  if (token !== view.token) return;
  canvas.style.width = '100%';
  canvas.style.height = '100%';
  const drawn = r.fragments(view.index, result);
  await mapFragments(drawn, token);
  if (token !== view.token) return;
  buildLayer();
  paintStatus();
  set({}, ['view']);
}

async function mapFragments(drawn, token) {
  // Fragments replace the ones on screen only once they are mapped and the
  // layer is rebuilt from them, so a click never lands on a half-built view.
  const frags = drawn.fragments;
  for (const f of frags) f.box = unionOf(f.rects);
  const adopt = () => { view.frags = frags; view.geometryComplete = drawn.geometryComplete; };
  if (!state.doc) return adopt();
  const evidence = {
    schemaVersion: SCHEMA_VERSION,
    renderer: view.renderer.renderer,
    documentId: state.doc.documentId,
    revision: state.doc.revision,
    packageHash: state.doc.packageHash,
    layoutRevision: view.layoutRevision,
    context: drawn.context,
    units: 'css-px',
    origin: 'top-left',
    textOffsetEncoding: 'utf16',
    geometryComplete: drawn.geometryComplete,
    missingFonts: [...(view.renderer.fonts ?? new Map())].filter(([, note]) => note.startsWith('missing')).map(([family]) => family),
    fragments: frags.map((f) => ({ key: f.key, rects: f.rects, ...(f.rotationDeg ? { rotationDeg: f.rotationDeg } : {}), ...(f.text ? { text: f.text.slice(0, 200) } : {}) })),
  };
  let map;
  try {
    map = JSON.parse(await engine('mapLayout', { evidence: JSON.stringify(evidence) }));
  } catch (e) {
    console.error(e);
    if (token === view.token) adopt();
    return;
  }
  if (token !== view.token) return;
  adopt();
  map.fragments.forEach((m) => {
    const f = frags[m.index];
    if (!f) return;
    f.status = m.status;
    f.nodeId = m.nodeId ?? null;
    f.candidates = m.candidates ?? [];
    f.mapEvidence = m.evidence;
  });
  set({ layoutEvidence: evidence, sourceMap: map }, ['sourceMap']);
}

function unionOf(rects) { return union(rects); }

const union = (rects) => {
  if (!rects.length) return null;
  const x1 = Math.min(...rects.map((r) => r[0])), y1 = Math.min(...rects.map((r) => r[1]));
  const x2 = Math.max(...rects.map((r) => r[0] + r[2])), y2 = Math.max(...rects.map((r) => r[1] + r[3]));
  return [x1, y1, x2 - x1, y2 - y1];
};

function buildLayer() {
  const z = view.zoom;
  const r = view.renderer;
  layer.setAttribute('aria-label', `Content of ${r.label(view.index)}`);
  const nodes = [];
  view.frags.forEach((f, i) => {
    if (!f.rects.length) return;
    const box = union(f.rects);
    f.box = box;
    const n = f.nodeId ? node(f.nodeId) : null;
    const what = n ? kindLabel(n) : (f.key.type ?? 'object');
    const text = f.text || (n ? nodeLabel(n, 200) : '');
    const label = `${what}${text ? `: ${clip(text, 160)}` : ''}${f.status === 'ambiguous' ? ' (ambiguous source)' : f.status === 'unmapped' ? ' (no native source found)' : ''}`;
    const d = el('div', {
      class: `frag${f.status && f.status !== 'mapped' ? ' unmapped' : ''}`, role: 'button', tabindex: '0', 'aria-label': label, 'aria-pressed': 'false',
      dataset: { i: String(i), node: f.nodeId ?? '' },
      style: `left:${box[0] * z}px;top:${box[1] * z}px;width:${Math.max(2, box[2] * z)}px;height:${Math.max(2, box[3] * z)}px;${f.rotationDeg ? `transform:rotate(${f.rotationDeg}deg);` : ''}`,
    });
    // One positioned span per laid-out line, so a browser text selection
    // follows the drawn lines and copies in reading order.
    const lines = f.lines?.length ? f.lines : (f.text ? [{ rect: box, text: f.text }] : []);
    for (const line of lines) {
      d.append(el('span', {
        style: `position:absolute;left:${(line.rect[0] - box[0]) * z}px;top:${(line.rect[1] - box[1]) * z}px;width:${line.rect[2] * z}px;height:${line.rect[3] * z}px;font-size:${Math.max(6, Math.min(line.rect[3], 48) * 0.78 * z)}px;line-height:${line.rect[3] * z}px;white-space:pre;overflow:hidden`,
      }, `${line.text}\n`));
    }
    nodes.push(d);
  });
  fill(layer, ...nodes);
  paintSelection();
  paintIssues();
  if (view.flash) { flash(view.flash); }
}

/** A node and everything under it: a table, slide or sheet is shown through the content it holds. */
function withDescendants(ids) {
  const all = new Set();
  const stack = [...ids];
  while (stack.length && all.size < 5000) {
    const id = stack.pop();
    if (all.has(id)) continue;
    all.add(id);
    for (const child of node(id)?.children ?? []) stack.push(child);
  }
  return all;
}

function fragElements(id) {
  const ids = withDescendants([id]);
  return [...layer.children].filter((c) => ids.has(c.dataset.node));
}

function paintSelection() {
  if (!layer) return;
  const ids = withDescendants(state.selection.ids);
  for (const c of layer.children) {
    const on = c.dataset.node && ids.has(c.dataset.node);
    c.classList.toggle('selected', !!on);
    c.setAttribute('aria-pressed', on ? 'true' : 'false');
  }
}

function paintIssues() {
  if (!layer) return;
  const worst = new Map();
  if (state.report && ['checker', 'structure'].includes(state.tab)) {
    for (const f of state.report.findings) {
      if (!f.target || !['fail', 'needs_review'].includes(f.outcome)) continue;
      if (f.outcome === 'fail' || !worst.has(f.target)) worst.set(f.target, f.outcome);
    }
  }
  for (const c of layer.children) {
    c.classList.remove('issue-fail', 'issue-needs_review');
    const o = worst.get(c.dataset.node);
    if (o) c.classList.add(`issue-${o}`);
  }
}

function paintStatus() {
  if (!statusLine || !view.renderer) return;
  const m = state.sourceMap;
  const fontNotes = [...(view.renderer.fonts ?? new Map())];
  const missing = fontNotes.filter(([, note]) => note.startsWith('missing'));
  fill(statusLine, 
    el('span', { class: 'vt-chip' }, el('b', {}, String(m?.mapped ?? 0)), ' mapped to native source'),
    (m?.ambiguous ?? 0) > 0 && el('span', { class: 'vt-chip warn' }, `${m.ambiguous} ambiguous — inspect only`),
    (m?.unmapped ?? 0) > 0 && el('span', { class: 'vt-chip' }, `${m.unmapped} without a native source`),
    !view.geometryComplete && el('span', { class: 'vt-chip warn' }, 'some content has no geometry in this view'),
    missing.length > 0 && el('span', { class: 'vt-chip warn', title: missing.map(([f]) => f).join(', ') }, `${missing.length} font(s) substituted by the browser`),
    el('span', {}, `revision ${state.doc?.revision ?? 0} · layout ${view.layoutRevision} · zoom ${Math.round(view.zoom * 100)}% · dpr ${window.devicePixelRatio || 1}`),
    state.renderNote && el('span', { class: 'vt-chip' }, state.renderNote),
  );
}

// ---------- pointing ----------

function local(e) {
  const r = layer.getBoundingClientRect();
  return { x: (e.clientX - r.left) / view.zoom, y: (e.clientY - r.top) / view.zoom };
}

const area = (r) => Math.max(0, r[2]) * Math.max(0, r[3]);
const overlap = (a, b) => {
  const w = Math.min(a[0] + a[2], b[0] + b[2]) - Math.max(a[0], b[0]);
  const h = Math.min(a[1] + a[3], b[1] + b[3]) - Math.max(a[1], b[1]);
  return w > 0 && h > 0 ? w * h : 0;
};

function onPointerDown(e) {
  if (view.mode === 'read' || e.button !== 0) return;
  const start = local(e);
  let marquee = null;
  const move = (ev) => {
    const p = local(ev);
    if (!marquee && Math.hypot(p.x - start.x, p.y - start.y) * view.zoom < 5) return;
    if (!marquee) { marquee = el('div', { class: 'marquee' }); layer.append(marquee); }
    const x = Math.min(start.x, p.x), y = Math.min(start.y, p.y);
    Object.assign(marquee.style, { left: `${x * view.zoom}px`, top: `${y * view.zoom}px`, width: `${Math.abs(p.x - start.x) * view.zoom}px`, height: `${Math.abs(p.y - start.y) * view.zoom}px` });
  };
  const up = (ev) => {
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', up);
    const p = local(ev);
    if (marquee) {
      marquee.remove();
      if (view.mode === 'tag') selectRect([Math.min(start.x, p.x), Math.min(start.y, p.y), Math.abs(p.x - start.x), Math.abs(p.y - start.y)]);
    } else {
      selectPoint(p);
    }
  };
  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', up);
  e.preventDefault();
}

async function emptyTarget(key) {
  // A sheet cell the snapshot does not list still has a native element, or has none.
  if (key.type !== 'cell') return null;
  const ref = view.renderer.a1?.(key.row, key.col);
  const found = ref ? await engine('cell', { sheet: key.sheet, reference: ref }) : null;
  return found ? JSON.parse(found) : null;
}

async function selectPoint(p) {
  const under = view.frags.filter((f) => f.box && p.x >= f.box[0] && p.x <= f.box[0] + f.box[2] && p.y >= f.box[1] && p.y <= f.box[1] + f.box[3]);
  under.sort((a, b) => area(a.box) - area(b.box));
  const hit = under.find((f) => f.nodeId) ?? under[0];
  if (!hit) {
    const key = view.renderer.keyAt?.(view.index, p);
    const found = key ? await emptyTarget(key) : null;
    select([], 'canvas', key ? `${view.renderer.describeKey(key)}: ${found ? 'not in the listed cells' : 'empty, with no element in the sheet'}` : 'nothing drawn here');
    return;
  }
  if (!hit.nodeId) {
    select([], 'canvas', hit.status === 'ambiguous' ? `ambiguous: ${hit.candidates.length} native objects fit; none is selected` : `no native source: ${hit.mapEvidence?.[0]?.value ?? ''}`);
    return;
  }
  select([hit.nodeId], 'canvas');
}

/**
 * Resolve a drawn rectangle to native targets. An object is taken when the
 * box covers at least half of it. For text, the lines the box covers at
 * least half of give the selected range, in UTF-16 units of the object's own
 * text; a line is the smallest unit used, so no grapheme or ligature is ever
 * split. The range is reported, and the target is the whole native object:
 * selecting half a paragraph does not split the paragraph.
 */
function selectRect(rect) {
  const picked = [];
  const ranges = [];
  let unmapped = 0, ambiguous = 0;
  for (const f of view.frags) {
    if (!f.box) continue;
    let take = overlap(rect, f.box) >= 0.5 * area(f.box);
    let range = null;
    if (f.lines?.length) {
      const inside = f.lines.filter((l) => overlap(rect, l.rect) >= 0.5 * area(l.rect));
      if (inside.length) {
        take = true;
        if (inside.length < f.lines.length && inside[0].start != null) range = [Math.min(...inside.map((l) => l.start)), Math.max(...inside.map((l) => l.end))];
      }
    }
    if (!take) continue;
    if (f.nodeId) { picked.push(f.nodeId); if (range) ranges.push({ nodeId: f.nodeId, textRange: range, encoding: 'utf16', precision: 'line' }); }
    else if (f.status === 'ambiguous') ambiguous += 1; else unmapped += 1;
  }
  const extra = view.renderer.describeRect?.(view.index, rect);
  const parts = [`${new Set(picked).size} native target(s)`];
  if (extra) parts.push(extra);
  if (ranges.length) parts.push(`${ranges.length} partly covered text object(s) taken whole`);
  if (ambiguous) parts.push(`${ambiguous} ambiguous left out`);
  if (unmapped) parts.push(`${unmapped} without a native source left out`);
  set({ selectionDetail: { rect, units: 'css-px', origin: 'top-left', context: view.frags.length ? { index: view.index } : null, textRanges: ranges } }, []);
  select(picked, 'canvas', parts.join(' · '));
}

function onStageKey(e) {
  const target = e.target.closest?.('.frag');
  if (target && (e.key === 'Enter' || e.key === ' ')) {
    e.preventDefault();
    const f = view.frags[Number(target.dataset.i)];
    if (f?.nodeId) select([f.nodeId], 'canvas');
    return;
  }
  if (target && (e.key === 'ArrowDown' || e.key === 'ArrowRight' || e.key === 'ArrowUp' || e.key === 'ArrowLeft')) {
    e.preventDefault();
    const sibling = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? target.nextElementSibling : target.previousElementSibling;
    sibling?.focus();
    return;
  }
  if (e.target === stage && e.key === 'PageDown') { e.preventDefault(); show(view.index + 1); }
  if (e.target === stage && e.key === 'PageUp') { e.preventDefault(); show(view.index - 1); }
}

// ---------- finding things ----------

function flash(id) {
  view.flash = null;
  const els = fragElements(id);
  els.forEach((c) => c.classList.add('hit'));
  // A grid is scrolled through the viewer's own scroll state, which decides
  // what is laid out; only a paged view is scrolled by the browser.
  if (view.renderer?.scrolling) stage.scrollIntoView({ block: 'nearest' });
  else els[0]?.scrollIntoView({ block: 'center', inline: 'center', behavior: 'auto' });
  setTimeout(() => els.forEach((c) => c.classList.remove('hit')), 2200);
}

/** Bring a node into view: the right page, slide or sheet, scrolled to it. */
export async function reveal(id, highlight = true) {
  const n = node(id);
  if (!n || !view.renderer || !root.isConnected) return;
  let where = view.renderer.locate(n);
  if (where == null) {
    // A container has no place of its own; go to the first thing inside it that has one.
    for (const inner of withDescendants([id])) {
      const m = node(inner);
      where = m ? view.renderer.locate(m) : null;
      if (where != null) break;
    }
  }
  if (where == null) return;
  const index = typeof where === 'number' ? where : where.index;
  const vw = stage.clientWidth / view.zoom, vh = stage.clientHeight / view.zoom;
  const visible = view.frags.some((f) => f.nodeId === id && f.box && f.box[0] >= 0 && f.box[1] >= 0 && f.box[0] + Math.min(f.box[2], vw * 0.6) <= vw && f.box[1] + Math.min(f.box[3], vh * 0.6) <= vh);
  if (index !== view.index || (where.scroll && !visible)) {
    if (where.scroll) view.scroll = where.scroll;
    view.flash = highlight ? id : null;
    view.index = index;
    await show(index);
  } else if (highlight) flash(id);
}

function search() {
  const q = searchInput.value.trim().toLowerCase();
  view.query = searchInput.value;
  view.hits = [];
  view.hitAt = -1;
  if (q && state.snapshot) {
    for (const n of state.snapshot.nodes) {
      if (!n.text || !n.text.toLowerCase().includes(q)) continue;
      if (['table', 'tableRow', 'tableCell', 'story', 'slide', 'sheet'].includes(n.kind)) continue;
      if (view.renderer.locate(n) != null) view.hits.push(n.id);
    }
  }
  hitLabel.textContent = q ? `${view.hits.length} match(es)` : '';
  set({ searchQuery: q }, ['search']);
  if (view.hits.length) stepHit(1);
}

function stepHit(step) {
  if (!view.hits.length) return;
  view.hitAt = (view.hitAt + step + view.hits.length) % view.hits.length;
  hitLabel.textContent = `${view.hitAt + 1} of ${view.hits.length}`;
  reveal(view.hits[view.hitAt]);
}

/** The text of the current view in reading order, as the adapter laid it out. */
/**
 * A picture of the view on screen, drawn again on a canvas of its own at
 * about `scale` picture pixels per layout unit (a CSS pixel at zoom 1).
 * Returns the PNG with the scale it actually has, so that a box found in
 * the picture can be set against the layout fragments: `x / scale`.
 * A sheet is pictured as the part of it that is on screen.
 */
export async function capture(scale = 2) {
  const r = view.renderer;
  if (!r) throw new Error('no document is rendered');
  const index = view.index;
  const offscreen = document.createElement('canvas');
  const dpr = window.devicePixelRatio || 1;
  let width;
  if (r.scrolling) {
    const box = view.viewportBox ?? { x: 0, y: 0, width: 1000, height: 700 };
    await r.renderViewport(index, offscreen, scale / dpr, box);
    width = box.width;
  } else {
    await r.render(index, offscreen, scale / dpr);
    width = r.size(index).width;
  }
  // The renderers draw on a transparent canvas and the page's white comes
  // from the stylesheet. A picture for people and for models needs the
  // paper in it, so the drawing is set on white.
  const flat = document.createElement('canvas');
  flat.width = offscreen.width;
  flat.height = offscreen.height;
  const context = flat.getContext('2d');
  context.fillStyle = '#fff';
  context.fillRect(0, 0, flat.width, flat.height);
  context.drawImage(offscreen, 0, 0);
  const blob = await new Promise((resolve, reject) => flat.toBlob((b) => (b ? resolve(b) : reject(new Error('the picture could not be encoded'))), 'image/png'));
  return {
    blob, width: offscreen.width, height: offscreen.height, scale: offscreen.width / width,
    index, label: r.label(index), unit: r.unit, layoutRevision: view.layoutRevision,
    fragments: view.frags.map((f) => ({ box: f.box ?? null, nodeId: f.nodeId ?? null, text: f.text ?? '' })),
  };
}

export function viewText() {
  if (view.renderer?.text) return view.renderer.text(view.index);
  return view.frags.filter((f) => f.text).map((f) => f.text).join('\n');
}

async function copyText() {
  const picked = window.getSelection()?.toString();
  const ids = state.selection.ids;
  const text = picked?.trim() ? picked : ids.length ? ids.map((id) => node(id)?.text).filter(Boolean).join('\n') : viewText();
  try {
    await navigator.clipboard.writeText(text);
    toast(`Copied ${text.length.toLocaleString()} characters${picked?.trim() ? ' from the text selection' : ids.length ? ' from the selected objects' : ` from ${view.renderer.label(view.index)}`}`);
  } catch {
    toast('The browser refused clipboard access; select the text and press Ctrl or Cmd+C', true);
  }
}
