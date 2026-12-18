// The picture tabs: Page Image, Layout Detection and OCR Detection.
//
// A picture of the view on screen is drawn in the browser by BetterOffice.
// Layout and OCR detection send that picture (or one picture stored in the
// document) to the layout and OCR service on this machine, through the demo
// server, and get boxes back in the pixels of the picture. Nothing here
// changes the document; a suggestion made from a result goes through the
// same typed operations as everywhere else.

import { $, el, fill, clip, state, set, on, select, node, engine, toast, download, formatBytes, kindLabel, nodeLabel, commit } from './core.js';
import * as viewer from './viewer.js';
import { partKind, browserShows, imageMime } from './extract.js';

const revisionKey = () => (state.doc ? `${state.doc.documentId}@${state.doc.revision}` : '');
const baseName = () => (state.doc?.name ?? 'document').replace(/\.[^.]+$/, '');

// ---------- pure helpers (checked in js-tests/vision.test.mjs) ----------

/** A box of a picture, `{left, top, width, height}` in its pixels, as `[x, y, w, h]` in layout units. */
export function toLayout(box, scale) {
  return [box.left / scale, box.top / scale, box.width / scale, box.height / scale];
}

/** The share of rectangle `a` (`[x, y, w, h]`) that lies inside `b`. */
export function coverage(a, b) {
  const w = Math.min(a[0] + a[2], b[0] + b[2]) - Math.max(a[0], b[0]);
  const h = Math.min(a[1] + a[3], b[1] + b[3]) - Math.max(a[1], b[1]);
  const area = a[2] * a[3];
  return w > 0 && h > 0 && area > 0 ? (w * h) / area : 0;
}

/**
 * The native nodes a detected region covers: every fragment at least half
 * inside the region, in the order the fragments were laid out, each node
 * once. A fragment far larger than the region (a page-wide background) does
 * not count as covered by it.
 */
export function nodesIn(region, fragments) {
  const ids = [];
  for (const f of fragments) {
    if (!f.box || !f.nodeId) continue;
    if (coverage(f.box, region) >= 0.5 && !ids.includes(f.nodeId)) ids.push(f.nodeId);
  }
  return ids;
}

/** Lines of recognised text in reading order, blank ones left out. */
export function ocrText(result) {
  return (result?.boxes ?? []).slice().sort((a, b) => (a.reading_order ?? 0) - (b.reading_order ?? 0)).map((b) => (b.ocr_text ?? '').trim()).filter(Boolean);
}

const LABEL_COLORS = { title: '#f59e0b', text: '#6366f1', table: '#10b981', figure: '#ec4899', picture: '#ec4899', list: '#06b6d4', 'list-item': '#06b6d4', 'section-header': '#f59e0b', caption: '#a855f7', 'page-header': '#94a3b8', 'page-footer': '#94a3b8', footnote: '#94a3b8', formula: '#ef4444' };
/** A colour for a region label, the same for the same label. */
export function labelColor(label) {
  const key = String(label ?? '').toLowerCase().replace(/[ _]/g, '-');
  if (LABEL_COLORS[key]) return LABEL_COLORS[key];
  let hash = 0;
  for (const c of key) hash = (hash * 31 + c.charCodeAt(0)) >>> 0;
  return `hsl(${hash % 360} 70% 55%)`;
}

// ---------- the service ----------

let health = null;

async function service(path, body) {
  const response = await fetch(`/api/ml/${path}`, body ? { method: 'POST', body, headers: { 'Content-Type': 'application/octet-stream' } } : undefined);
  const answer = await response.json().catch(() => ({ error: `the service answered ${response.status}` }));
  if (!response.ok) throw Object.assign(new Error(answer.error ?? `the service answered ${response.status}`), { start: answer.start, detail: answer.detail });
  return answer;
}

async function checkHealth() {
  try { health = await service('health'); } catch (e) { health = { down: true, error: e.message, start: e.start }; }
  return health;
}

function serviceNote(needs) {
  if (!health) return null;
  if (health.down) return el('div', { class: 'ct-error' }, `${health.error}. Start it in another terminal and try again: `, el('code', {}, health.start ?? 'cd office_oxide_core_demo/ml && cargo run --release'));
  if (needs === 'layout' && !health.layout) return el('div', { class: 'ct-error' }, health.layoutError);
  if (needs === 'ocr' && !health.ocr) return el('div', { class: 'ct-error' }, health.ocrError);
  if (needs === 'ocr' && !health.recognizer) return el('div', { class: 'ct-note' }, `Text boxes are found, but their text is not read: ${health.recognizerError}`);
  return null;
}

/** A picture with boxes over it. `boxes` are `{rect:[x,y,w,h] in picture pixels, color, label, onclick}`. */
function overlay(url, width, height, boxes) {
  const wrap = el('div', { class: 'vs-pic' }, el('img', { src: url, alt: 'The picture that was analysed' }));
  boxes.forEach((b, i) => {
    const box = el('button', { class: 'vs-box', type: 'button', title: b.label, 'aria-label': b.label, dataset: { i: String(i) }, onclick: b.onclick });
    Object.assign(box.style, { left: `${(b.rect[0] / width) * 100}%`, top: `${(b.rect[1] / height) * 100}%`, width: `${(b.rect[2] / width) * 100}%`, height: `${(b.rect[3] / height) * 100}%`, borderColor: b.color });
    if (b.tag) box.append(el('span', { class: 'vs-tag', style: `background:${b.color}` }, b.tag));
    wrap.append(box);
  });
  return wrap;
}

function busy(button, fn) {
  return async () => {
    if (button.disabled) return;
    button.disabled = true;
    try { await fn(); } catch (e) { console.error(e); } finally { button.disabled = false; }
  };
}

// =====================================================================
// Page Image
// =====================================================================

const image = { url: null };

async function renderPageImage() {
  const out = $('piOut');
  fill(out, el('div', { class: 'loading' }, el('span', { class: 'spinner' }), 'Drawing the picture…'));
  try {
    const shot = await viewer.capture(Number($('piScale').value));
    if (image.url) URL.revokeObjectURL(image.url);
    image.url = URL.createObjectURL(shot.blob);
    $('piMeta').textContent = `${shot.label} · ${shot.width}×${shot.height}px · ${formatBytes(shot.blob.size)} · ${shot.scale.toFixed(2)} picture pixels per layout unit${shot.unit === 'Sheet' ? ' · the part of the sheet on screen in the viewer' : ''}`;
    fill(out,
      el('div', { class: 'btn-row' }, el('button', { class: 'btn small', type: 'button', onclick: () => download(`${baseName()}.${shot.unit.toLowerCase()}${shot.index + 1}.png`, shot.blob, 'image/png') }, 'Download PNG')),
      el('div', { class: 'vs-pic' }, el('img', { src: image.url, alt: `${shot.label} as a picture` })));
  } catch (e) {
    fill(out, el('div', { class: 'ct-error' }, e.message));
  }
}

// =====================================================================
// Layout Detection
// =====================================================================

const layout = { url: null, result: null };

async function runLayout() {
  const out = $('ldOut');
  fill(out, el('div', { class: 'loading' }, el('span', { class: 'spinner' }), 'Drawing the view and finding its regions…'));
  try {
    const shot = await viewer.capture(2);
    const answer = await service(`layout-detect?threshold=${Number($('ldThreshold').value)}`, shot.blob);
    const regions = (answer.boxes ?? []).slice().sort((a, b) => (a.reading_order ?? 0) - (b.reading_order ?? 0)).map((b, i) => {
      const rect = toLayout(b, shot.scale);
      return { index: i, label: b.label, score: b.score, readingOrder: b.reading_order ?? i + 1, pixels: [b.left, b.top, b.width, b.height], rect, nodeIds: nodesIn(rect, shot.fragments) };
    });
    if (layout.url) URL.revokeObjectURL(layout.url);
    layout.url = URL.createObjectURL(shot.blob);
    layout.result = { key: revisionKey(), documentId: state.doc.documentId, revision: state.doc.revision, context: { kind: shot.unit.toLowerCase(), index: shot.index }, label: shot.label, model: answer.model, threshold: answer.score_threshold, image: { width: shot.width, height: shot.height, scale: shot.scale }, regions };
    // Auto tag reads the regions of the views analysed for this revision.
    const kept = (state.layoutRegions ?? []).filter((r) => r.key === layout.result.key && !(r.context.kind === layout.result.context.kind && r.context.index === layout.result.context.index));
    set({ layoutRegions: [...kept, layout.result] }, ['layoutRegions']);
    paintLayout();
  } catch (e) {
    await checkHealth();
    fill(out, serviceNote('layout') ?? el('div', { class: 'ct-error' }, e.message));
  }
}

function paintLayout() {
  const r = layout.result;
  const out = $('ldOut');
  if (!r) return;
  const counts = {};
  for (const region of r.regions) counts[region.label] = (counts[region.label] ?? 0) + 1;
  $('ldMeta').textContent = `${r.label} · ${r.regions.length} region(s) · model ${r.model} · threshold ${Number(r.threshold).toFixed(2)}`;
  const pick = (region) => { select(region.nodeIds, 'layout'); if (!region.nodeIds.length) toast('No native object sits in this region'); };
  const stale = r.key !== revisionKey();
  fill(out,
    stale && el('div', { class: 'ct-error' }, `These regions were found on revision ${r.revision}; the document is now at revision ${state.doc.revision}. Run again.`),
    el('div', { class: 'vs-chips' }, ...Object.entries(counts).map(([label, n]) => el('span', { class: 'at-badge', style: `border-color:${labelColor(label)};color:${labelColor(label)}` }, `${label} ${n}`))),
    el('div', { class: 'ct-grid' },
      el('div', { class: 'prep-list xt-scroll' }, el('table', { class: 'xt-table xt-rows' },
        el('thead', {}, el('tr', {}, ...['#', 'Region', 'Score', 'Native objects inside'].map((h) => el('th', {}, h)))),
        el('tbody', {}, ...r.regions.map((region) => el('tr', { tabindex: '0', onclick: () => pick(region), onkeydown: (e) => { if (e.key === 'Enter') pick(region); } },
          el('td', {}, String(region.readingOrder)),
          el('td', {}, el('b', { style: `color:${labelColor(region.label)}` }, region.label), el('br'), el('span', { class: 'ct-muted xt-mono' }, region.pixels.join(', '))),
          el('td', {}, region.score.toFixed(2)),
          el('td', {}, region.nodeIds.length ? region.nodeIds.slice(0, 4).map((id) => { const n = node(id); return n ? `${kindLabel(n)} ${clip(nodeLabel(n, 30), 30)}` : id; }).join(' · ') + (region.nodeIds.length > 4 ? ` · +${region.nodeIds.length - 4}` : '') : el('span', { class: 'ct-muted' }, 'none: nothing native here (a picture of text, or drawn content)'))))))),
      overlay(layout.url, r.image.width, r.image.height, r.regions.map((region) => ({ rect: region.pixels, color: labelColor(region.label), label: `${region.label} ${region.score.toFixed(2)}`, tag: `${region.readingOrder} ${region.label}`, onclick: () => pick(region) })))),
    el('div', { class: 'btn-row', style: 'margin-top:10px' },
      el('button', { class: 'btn small', type: 'button', onclick: () => download(`${baseName()}.${r.context.kind}${r.context.index + 1}.layout.json`, r) }, 'Download JSON'),
      el('button', { class: 'btn small', type: 'button', onclick: () => document.querySelector('.tab[data-tab="autotag"]')?.click() }, 'Use in Auto tag')));
}

// =====================================================================
// OCR Detection
// =====================================================================

const ocr = { url: null, result: null, token: 0 };

function pictureParts() {
  return (state.snapshot?.parts ?? []).filter((p) => partKind(p) === 'image' && browserShows(p));
}

function fillOcrSources() {
  const select_ = $('ocSource');
  const wanted = select_.value;
  fill(select_, el('option', { value: 'view' }, 'The view on screen (rendered)'),
    ...pictureParts().map((p) => el('option', { value: p.name, selected: p.name === wanted }, `Picture: ${p.name.split('/').pop()} (${formatBytes(p.bytes)})`)));
}

/** A stored picture as a PNG the service reads, whatever its own format. */
async function partAsPng(part) {
  const bytes = new Uint8Array(await engine('part', { name: part.name }));
  const source = new Blob([bytes], { type: imageMime(part) });
  const bitmap = await createImageBitmap(source).catch(() => null);
  if (!bitmap) throw new Error('the browser could not decode this picture');
  // A small picture is enlarged so that its text is tall enough to be found.
  const scale = Math.max(1, Math.min(4, 1200 / Math.max(bitmap.width, bitmap.height)));
  const canvas = document.createElement('canvas');
  canvas.width = Math.round(bitmap.width * scale);
  canvas.height = Math.round(bitmap.height * scale);
  const context = canvas.getContext('2d');
  context.fillStyle = '#fff';
  context.fillRect(0, 0, canvas.width, canvas.height);
  context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  const blob = await new Promise((resolve, reject) => canvas.toBlob((b) => (b ? resolve(b) : reject(new Error('the picture could not be encoded'))), 'image/png'));
  return { blob, width: canvas.width, height: canvas.height };
}

async function runOcr() {
  const out = $('ocOut');
  const token = ++ocr.token;
  const source = $('ocSource').value;
  fill(out, el('div', { class: 'loading' }, el('span', { class: 'spinner' }), 'Finding and reading text…'));
  try {
    let shot;
    let uses = [];
    let what;
    if (source === 'view') {
      // Body text is small in a picture of a whole page; three picture
      // pixels per layout unit makes it tall enough to be read.
      shot = await viewer.capture(3);
      what = shot.label;
    } else {
      const part = pictureParts().find((p) => p.name === source);
      if (!part) throw new Error('that picture is no longer in the document');
      shot = await partAsPng(part);
      uses = (state.snapshot?.nodes ?? []).filter((n) => n.props?.media === part.name);
      what = part.name;
    }
    const answer = await service(`ocr-detect?level=${$('ocLevel').value}&language=en&recognize=true`, shot.blob);
    if (token !== ocr.token) return;
    if (ocr.url) URL.revokeObjectURL(ocr.url);
    ocr.url = URL.createObjectURL(shot.blob);
    ocr.result = { key: revisionKey(), source, what, uses: uses.map((n) => n.id), width: shot.width, height: shot.height, answer };
    paintOcr();
  } catch (e) {
    if (token !== ocr.token) return;
    await checkHealth();
    fill(out, serviceNote('ocr') ?? el('div', { class: 'ct-error' }, e.message), health && !health.down && health.ocr && el('div', { class: 'ct-error' }, e.message));
  }
}

function paintOcr() {
  const r = ocr.result;
  if (!r) return;
  const out = $('ocOut');
  const boxes = (r.answer.boxes ?? []).slice().sort((a, b) => (a.reading_order ?? 0) - (b.reading_order ?? 0));
  const lines = ocrText(r.answer);
  const text = lines.join('\n');
  $('ocMeta').textContent = `${r.what} · ${boxes.length} text region(s) · ${lines.length} with text read · detector ${r.answer.detection_model || r.answer.model}${r.answer.recognition_model ? ` · recogniser ${r.answer.recognition_model}` : ''}`;
  const isPicture = r.source !== 'view';
  const uses = r.uses.map((id) => node(id)).filter(Boolean);
  const advice = [];
  if (isPicture && lines.length > 0) {
    advice.push(el('div', { class: 'ct-note' }, `This picture contains text (${lines.length} line(s)). A picture of text is read by no one who cannot see it unless its alternative text says the same thing (WCAG 2.2 1.1.1 Non-text Content, 1.4.5 Images of Text).`));
    for (const n of uses) {
      const s = n.semantics ?? {};
      const can = n.capabilities?.find((c) => c.kind === 'set_alt_text')?.supported;
      const button = el('button', { class: 'btn small btn-primary', type: 'button', disabled: !can }, s.altText ? 'Replace its alternative text with the text read' : 'Use the text read as its alternative text');
      button.addEventListener('click', busy(button, async () => {
        await commit([{ kind: 'set_alt_text', targetId: n.id, expected: { altText: s.altText ?? null }, value: { description: lines.join(' ') } }], { label: 'Alternative text from OCR' });
      }));
      advice.push(el('div', { class: 'prep-section' }, el('b', {}, `${kindLabel(n)} ${clip(nodeLabel(n, 50), 50)}`), el('div', { class: 'ct-muted' }, s.decorative ? 'Marked decorative, yet it contains text.' : s.altText ? `Alternative text now: ${clip(s.altText, 160)}` : 'No alternative text.'),
        el('div', { class: 'btn-row', style: 'margin:6px 0 0' }, button, el('span', { class: 'ct-muted' }, 'Read it first: recognised text can be wrong, and a new revision is made.'))));
    }
    if (!uses.length) advice.push(el('div', { class: 'ct-muted' }, 'No object the engine read places this picture, so there is nothing to put alternative text on here.'));
  }
  if (isPicture && boxes.length === 0) advice.push(el('div', { class: 'ct-ok' }, 'No text was found in this picture.'));
  fill(out,
    r.key !== revisionKey() && el('div', { class: 'ct-error' }, 'This result is from an earlier revision. Run again.'),
    r.answer.recognition_note && el('div', { class: 'ct-note' }, `Text was located but not read: ${r.answer.recognition_note}`),
    ...advice,
    el('div', { class: 'ct-grid', style: 'margin-top:10px' },
      el('div', {},
        el('div', { class: 'btn-row' },
          el('button', { class: 'btn small', type: 'button', disabled: !text, onclick: () => navigator.clipboard.writeText(text).then(() => toast('Copied')) }, 'Copy text'),
          el('button', { class: 'btn small', type: 'button', onclick: () => download(`${baseName()}.ocr.json`, { source: r.what, width: r.width, height: r.height, ...r.answer }) }, 'Download JSON')),
        el('div', { class: 'prep-list xt-scroll' }, el('table', { class: 'xt-table' },
          el('thead', {}, el('tr', {}, ...['#', 'Text', 'Score', 'x, y · w×h'].map((h) => el('th', {}, h)))),
          el('tbody', {}, ...boxes.map((b, i) => el('tr', {}, el('td', {}, String(b.reading_order ?? i + 1)), el('td', {}, b.ocr_text || el('span', { class: 'ct-muted' }, '(not read)')), el('td', {}, Number(b.score ?? 0).toFixed(2)), el('td', { class: 'xt-mono' }, `${b.left}, ${b.top} · ${b.width}×${b.height}`))))))),
      overlay(ocr.url, r.width, r.height, boxes.map((b, i) => ({ rect: [b.left, b.top, b.width, b.height], color: '#f59e0b', label: b.ocr_text || `text region ${i + 1}` })))));
}

// =====================================================================

export function initVision() {
  $('piRender').addEventListener('click', busy($('piRender'), renderPageImage));
  $('ldRun').addEventListener('click', busy($('ldRun'), runLayout));
  $('ocRun').addEventListener('click', busy($('ocRun'), runOcr));
  on(async (what) => {
    if (!state.doc) return;
    const shown = what.includes('tab') || what.includes('doc') || what.includes('snapshot');
    if (!shown) return;
    if (state.tab === 'ocr') fillOcrSources();
    if (state.tab === 'layout' || state.tab === 'ocr') {
      await checkHealth();
      const needs = state.tab === 'layout' ? 'layout' : 'ocr';
      fill($(needs === 'layout' ? 'ldService' : 'ocService'), serviceNote(needs) ?? '');
      if (state.tab === 'layout') paintLayout(); else paintOcr();
    }
  });
}
