// The extraction tabs: Text, Images, OOXML Explorer, Text Coordinate Extract
// and Conversion. All of them read; none changes the document. What they show
// is always the current revision, fetched again when the revision changes.

import { $, el, fill, clip, esc, state, on, select, node, engine, toast, jsonHtml, download, formatBytes, kindLabel, nodeLabel } from './core.js';
import * as viewer from './viewer.js';

const revisionKey = () => (state.doc ? `${state.doc.documentId}@${state.doc.revision}` : '');
const goToTab = (name) => document.querySelector(`.tab[data-tab="${name}"]`)?.click();
const baseName = () => (state.doc?.name ?? 'document').replace(/\.[^.]+$/, '');

function errorBox(e) {
  return el('div', { class: 'ct-error' }, `${e.code ?? 'Error'}: ${e.message}`);
}

// ---------- pure helpers (exported for the checks in extract.test.mjs) ----------

const IMAGE_TYPES = { png: 'image/png', jpg: 'image/jpeg', jpeg: 'image/jpeg', gif: 'image/gif', bmp: 'image/bmp', webp: 'image/webp', svg: 'image/svg+xml', tif: 'image/tiff', tiff: 'image/tiff', emf: 'image/x-emf', wmf: 'image/x-wmf', ico: 'image/x-icon' };
const SHOWN_BY_BROWSERS = new Set(['png', 'jpg', 'jpeg', 'gif', 'bmp', 'webp', 'svg', 'ico']);

export const extension = (name) => (/\.([a-z0-9]+)$/i.exec(name)?.[1] ?? '').toLowerCase();

/** What a part is, from its content type and its name: xml, image or binary. */
export function partKind(part) {
  const ext = extension(part.name);
  const type = part.contentType ?? '';
  if (type.startsWith('image/') || IMAGE_TYPES[ext]) return 'image';
  if (/xml$/i.test(type) || ['xml', 'rels', 'vml'].includes(ext)) return 'xml';
  return 'binary';
}

export const imageMime = (part) => (part.contentType?.startsWith('image/') ? part.contentType : IMAGE_TYPES[extension(part.name)] ?? 'application/octet-stream');
export const browserShows = (part) => SHOWN_BY_BROWSERS.has(extension(part.name));

/** Text of an XML part: UTF-8 unless a byte order mark says UTF-16. */
export function decodeXml(bytes) {
  if (bytes.length >= 2 && bytes[0] === 0xff && bytes[1] === 0xfe) return new TextDecoder('utf-16le').decode(bytes);
  if (bytes.length >= 2 && bytes[0] === 0xfe && bytes[1] === 0xff) return new TextDecoder('utf-16be').decode(bytes);
  return new TextDecoder('utf-8').decode(bytes);
}

/**
 * XML with one tag per line and two spaces per level, for reading. Text
 * between tags is kept on the line of its element; whitespace-only text
 * between tags is dropped, text inside an element is left exactly as it is.
 */
export function prettyXml(xml) {
  const tokens = xml.match(/<!--[\s\S]*?-->|<!\[CDATA\[[\s\S]*?\]\]>|<\?[\s\S]*?\?>|<![^>]*>|<[^>]+>|[^<]+/g) ?? [];
  const lines = [];
  const indent = (depth) => '  '.repeat(depth);
  let depth = 0;
  // An opening tag waiting for its text and closing tag, so `<w:t>word</w:t>` stays on one line.
  let pending = null;
  const flush = () => { if (pending) { lines.push(pending.text); pending = null; } };
  for (const token of tokens) {
    if (!token.startsWith('<')) {
      if (!token.trim()) continue;
      if (pending) pending.text += token; else lines.push(indent(depth) + token);
      continue;
    }
    if (token.startsWith('</')) {
      depth = Math.max(0, depth - 1);
      if (pending && pending.depth === depth) { lines.push(pending.text + token); pending = null; } else { flush(); lines.push(indent(depth) + token); }
      continue;
    }
    flush();
    if (token.endsWith('/>') || token.startsWith('<?') || token.startsWith('<!')) { lines.push(indent(depth) + token); continue; }
    pending = { text: indent(depth) + token, depth };
    depth += 1;
  }
  flush();
  return lines.join('\n');
}

/** The first `limit` bytes as a classic hex dump. */
export function hexDump(bytes, limit = 512) {
  const rows = [];
  for (let at = 0; at < Math.min(bytes.length, limit); at += 16) {
    const slice = [...bytes.subarray(at, Math.min(at + 16, bytes.length, limit))];
    rows.push(`${at.toString(16).padStart(6, '0')}  ${slice.map((b) => b.toString(16).padStart(2, '0')).join(' ').padEnd(47)}  ${slice.map((b) => (b >= 32 && b < 127 ? String.fromCharCode(b) : '.')).join('')}`);
  }
  return rows.join('\n');
}

/** Last segment of a relationship type URI. */
export const relKind = (type) => String(type ?? '').split('/').pop();

/** `{folder: [part,…]}` in package order, the root folder under ''. */
export function groupParts(parts) {
  const groups = new Map();
  for (const part of parts) {
    const slash = part.name.lastIndexOf('/');
    const folder = slash < 0 ? '' : part.name.slice(0, slash);
    if (!groups.has(folder)) groups.set(folder, []);
    groups.get(folder).push(part);
  }
  return groups;
}

/** Rows that set a conversion's source beside its result: `[label, before, after, same]`. */
export function conversionRows(report) {
  const rows = [
    ['Sections', report.before.sections, report.after.sections],
    ['Characters of text', report.before.characters, report.after.characters],
    ['Words', report.before.words, report.after.words],
  ];
  const types = [...new Set([...Object.keys(report.before.types), ...Object.keys(report.after.types)])].sort();
  for (const type of types) rows.push([type.replace(/_/g, ' '), report.before.types[type] ?? 0, report.after.types[type] ?? 0]);
  return rows.map(([label, before, after]) => [label, before, after, before === after]);
}

/**
 * An HTML fragment as a whole document that can be opened on its own: a
 * language on the root element and a title, both of which a page needs to be
 * accessible, taken from the document's own properties.
 */
export function standaloneHtml(fragment, metadata, fileName) {
  const title = (metadata.title ?? '').trim() || String(fileName ?? 'Document').replace(/\.[^.]+$/, '');
  const language = /^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})*$/.test(metadata.language ?? '') ? metadata.language : 'en';
  return `<!DOCTYPE html>
<html lang="${esc(language)}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${esc(title)}</title>
<style>
  body { font: 1rem/1.6 system-ui, sans-serif; max-width: 50rem; margin: 2rem auto; padding: 0 1rem; color: #111; background: #fff; }
  table { border-collapse: collapse; margin: 1rem 0; }
  td, th { border: 1px solid #767676; padding: 0.25rem 0.6rem; text-align: left; vertical-align: top; }
  img { max-width: 100%; height: auto; }
</style>
</head>
<body>
<main>
${fragment}
</main>
</body>
</html>
`;
}

// =====================================================================
// Text
// =====================================================================

const TEXT_KINDS = [
  ['text', 'Plain text', 'txt', 'text/plain'],
  ['markdown', 'Markdown', 'md', 'text/markdown'],
  ['html', 'HTML (source)', 'html', 'text/html'],
  ['html-view', 'HTML (rendered)', 'html', 'text/html'],
  ['html-doc', 'HTML (standalone file)', 'html', 'text/html'],
  ['ir_json', 'IR JSON', 'ir.json', 'application/json'],
];
const text = { kind: 'text', section: 'all', cache: new Map(), key: '', token: 0, sections: null };

async function extracted(kind, section = null) {
  if (text.key !== revisionKey()) { text.cache.clear(); text.sections = null; text.key = revisionKey(); }
  const id = `${kind}:${section ?? 'all'}`;
  if (!text.cache.has(id)) text.cache.set(id, await engine('extract', { kind, section }));
  return text.cache.get(id);
}

async function renderText() {
  if (!state.doc || state.tab !== 'text') return;
  const token = ++text.token;
  const out = $('txOut');
  const [kind, label, ext, mime] = TEXT_KINDS.find((k) => k[0] === text.kind);
  const source = kind === 'html-view' || kind === 'html-doc' ? 'html' : kind;
  const bySection = source === 'ir_json' && text.section !== 'all';
  $('txSection').disabled = source !== 'ir_json';
  $('txSection').title = source === 'ir_json' ? '' : 'One section at a time is available for IR JSON; text, Markdown and HTML are written for the whole document.';
  fill(out, el('div', { class: 'loading' }, el('span', { class: 'spinner' }), `Extracting ${label}…`));
  try {
    if (!text.sections || text.key !== revisionKey()) {
      const sections = await extracted('sections');
      if (token !== text.token) return;
      text.sections = sections;
      const unit = { docx: 'Section', pptx: 'Slide', xlsx: 'Sheet' }[state.doc.format];
      fill($('txSection'), el('option', { value: 'all' }, `Whole document (${sections.length} ${unit.toLowerCase()}${sections.length === 1 ? '' : 's'})`),
        ...sections.map((s) => el('option', { value: s.index }, `${unit} ${s.index + 1}${s.title ? ` — ${clip(s.title, 40)}` : ''} · ${s.elements} element(s)`)));
      if (text.section !== 'all' && Number(text.section) >= sections.length) text.section = 'all';
      $('txSection').value = String(text.section);
    }
    let value = await extracted(source, bySection ? Number(text.section) : null);
    if (token !== text.token) return;
    if (kind === 'html-doc') value = standaloneHtml(value, state.snapshot?.metadata ?? {}, state.doc.name);
    const words = source === 'text' && value.trim() ? value.trim().split(/\s+/).length : null;
    $('txMeta').textContent = `${value.length.toLocaleString()} characters${words != null ? ` · ${words.toLocaleString()} words` : ''} · revision ${state.doc.revision}`;
    $('txCopy').onclick = () => navigator.clipboard.writeText(value).then(() => toast('Copied'));
    $('txDownload').onclick = () => download(`${baseName()}${bySection ? `.section${Number(text.section) + 1}` : ''}.${ext}`, value, mime);
    if (!value.trim()) return fill(out, el('div', { class: 'prep-detail-empty' }, 'The reader found no text in this document.'));
    if (kind === 'html-view') {
      // The document's HTML is shown in a frame with no scripts, forms or
      // same-origin access: a document is untrusted input.
      const frame = el('iframe', { class: 'xt-frame', sandbox: '', title: 'Extracted HTML, rendered', srcdoc: `<!doctype html><meta charset="utf-8"><style>body{font:14px/1.5 system-ui,sans-serif;margin:16px;color:#111;background:#fff}table{border-collapse:collapse}td,th{border:1px solid #bbb;padding:3px 8px}img{max-width:100%}</style>${value}` });
      return fill(out, frame);
    }
    if (source === 'ir_json') return fill(out, el('pre', { class: 'output xt-out', tabindex: '0', html: jsonHtml(JSON.parse(value), 300000) }));
    const limit = 400000;
    fill(out, el('pre', { class: 'output xt-out', tabindex: '0' }, value.length > limit ? `${value.slice(0, limit)}\n… cut at ${limit.toLocaleString()} characters; download for the whole text` : value));
  } catch (e) {
    if (token === text.token) fill(out, errorBox(e));
  }
}

function initText() {
  fill($('txKind'), ...TEXT_KINDS.map(([id, label]) => el('option', { value: id }, label)));
  $('txKind').addEventListener('change', () => { text.kind = $('txKind').value; renderText(); });
  $('txSection').addEventListener('change', () => { text.section = $('txSection').value; renderText(); });
}

// =====================================================================
// OOXML Explorer
// =====================================================================

const explorer = { part: null, rels: null, key: '', filter: '', raw: false, token: 0, url: null };

async function relationships() {
  if (explorer.key !== revisionKey() || !explorer.rels) {
    explorer.rels = JSON.parse(await engine('relationships'));
    explorer.key = revisionKey();
  }
  return explorer.rels;
}

function partBadge(part) {
  const kind = partKind(part);
  return el('span', { class: `at-badge ${part.interpreted ? 'native' : ''}`, title: part.interpreted ? 'Read into the structure snapshot' : 'Preserved as it is; not interpreted' }, part.interpreted ? 'read' : kind);
}

function renderPartList() {
  const parts = state.snapshot?.parts ?? [];
  const needle = explorer.filter.trim().toLowerCase();
  const shown = parts.filter((p) => !needle || p.name.toLowerCase().includes(needle) || (p.contentType ?? '').toLowerCase().includes(needle));
  $('oxCount').textContent = `${shown.length} of ${parts.length} part(s) · ${formatBytes(parts.reduce((a, p) => a + p.bytes, 0))} unpacked`;
  const rows = [];
  for (const [folder, members] of groupParts(shown)) {
    rows.push(el('div', { class: 'xt-folder' }, folder ? `${folder}/` : '(package root)'));
    for (const part of members) {
      rows.push(el('button', { class: `xt-part${explorer.part === part.name ? ' active' : ''}`, type: 'button', role: 'option', 'aria-selected': explorer.part === part.name ? 'true' : 'false', title: part.name, onclick: () => openPart(part.name) },
        el('span', { class: 'xt-name' }, part.name.split('/').pop()), partBadge(part), el('span', { class: 'ct-muted' }, formatBytes(part.bytes))));
    }
  }
  fill($('oxList'), ...(rows.length ? rows : [el('div', { class: 'prep-detail-empty' }, 'No part matches the filter.')]));
}

function relTable(title, rows, columns) {
  if (!rows.length) return null;
  return el('div', {}, el('h4', { class: 'ct-h' }, `${title} (${rows.length})`),
    el('table', { class: 'xt-table' }, el('thead', {}, el('tr', {}, ...columns.map((c) => el('th', {}, c[0])))),
      el('tbody', {}, ...rows.map((r) => el('tr', {}, ...columns.map((c) => el('td', {}, c[1](r))))))));
}

const partLink = (name) => (state.snapshot?.parts.some((p) => p.name === name)
  ? el('button', { class: 'xt-link', type: 'button', onclick: () => openPart(name) }, name)
  : el('span', { class: 'ct-muted', title: 'No such part in the package' }, name));

async function openPart(name) {
  explorer.part = name;
  renderPartList();
  const token = ++explorer.token;
  const detail = $('oxDetail');
  const part = state.snapshot?.parts.find((p) => p.name === name);
  if (!part) return fill(detail, el('div', { class: 'prep-detail-empty' }, 'Pick a part on the left.'));
  fill(detail, el('div', { class: 'loading' }, el('span', { class: 'spinner' }), 'Reading the part…'));
  try {
    const [buffer, rels] = await Promise.all([engine('part', { name }), relationships()]);
    if (token !== explorer.token) return;
    const bytes = new Uint8Array(buffer);
    const kind = partKind(part);
    if (explorer.url) { URL.revokeObjectURL(explorer.url); explorer.url = null; }
    let body;
    if (kind === 'xml') {
      const source = decodeXml(bytes);
      const limit = 600000;
      const shown = explorer.raw ? source : prettyXml(source.length > limit ? source.slice(0, limit) : source);
      const cut = source.length > limit;
      body = el('div', {},
        el('div', { class: 'btn-row', style: 'margin:8px 0' },
          el('label', { class: 'ct-muted' }, el('input', { type: 'checkbox', checked: explorer.raw, onchange: (e) => { explorer.raw = e.target.checked; openPart(name); } }), ' as written (no re-indenting)'),
          el('button', { class: 'btn small', type: 'button', onclick: () => navigator.clipboard.writeText(source).then(() => toast('XML copied as written')) }, 'Copy XML'),
          el('span', { class: 'ct-muted' }, `${source.length.toLocaleString()} characters${cut ? ` · showing the first ${limit.toLocaleString()}` : ''}`)),
        el('pre', { class: 'output xt-out xt-xml', tabindex: '0', html: esc(shown.slice(0, limit * 2)).replace(/(&lt;\/?)([\w:.-]+)/g, '$1<span class="json-key">$2</span>') }));
    } else if (kind === 'image') {
      explorer.url = URL.createObjectURL(new Blob([bytes], { type: imageMime(part) }));
      body = browserShows(part)
        ? el('div', { class: 'xt-imgbox' }, el('img', { src: explorer.url, alt: `Picture stored in ${name}` }))
        : el('div', { class: 'ct-note' }, `Browsers do not draw ${extension(name).toUpperCase()} pictures. Download the part to open it elsewhere.`);
    } else {
      body = el('div', {}, el('div', { class: 'ct-muted', style: 'margin:8px 0' }, `Binary part. First ${Math.min(512, bytes.length)} of ${bytes.length.toLocaleString()} bytes:`), el('pre', { class: 'output xt-out', tabindex: '0' }, hexDump(bytes)));
    }
    const outgoing = rels.filter((r) => r.source === name);
    const incoming = rels.filter((r) => r.resolved === name);
    fill(detail,
      el('h3', {}, name),
      el('div', { class: 'ct-kv-grid', style: 'margin:8px 0' },
        el('span', {}, 'Content type'), el('span', {}, part.contentType ?? '— (none declared)'),
        el('span', {}, 'Size'), el('span', {}, `${part.bytes.toLocaleString()} bytes`),
        el('span', {}, 'SHA-256'), el('span', { class: 'xt-mono' }, part.sha256),
        el('span', {}, 'Engine'), el('span', {}, part.interpreted ? 'read into the structure snapshot' : 'not interpreted; written back exactly as read')),
      el('div', { class: 'btn-row', style: 'margin:8px 0' }, el('button', { class: 'btn small', type: 'button', onclick: () => download(name.split('/').pop(), bytes, part.contentType ?? 'application/octet-stream') }, 'Download part')),
      relTable('Relationships from this part', outgoing, [['Id', (r) => r.id], ['Type', (r) => relKind(r.type)], ['Target', (r) => (r.external ? el('span', {}, `${r.target} `, el('span', { class: 'at-badge' }, 'external')) : partLink(r.resolved))]]),
      relTable('Referenced by', incoming, [['From', (r) => (r.source ? partLink(r.source) : '(package)')], ['Id', (r) => r.id], ['Type', (r) => relKind(r.type)]]),
      body);
  } catch (e) {
    if (token === explorer.token) fill(detail, errorBox(e));
  }
}

function renderExplorer() {
  if (!state.doc || state.tab !== 'explorer') return;
  renderPartList();
  const parts = state.snapshot?.parts ?? [];
  if (!explorer.part || !parts.some((p) => p.name === explorer.part)) {
    explorer.part = parts.find((p) => p.interpreted && partKind(p) === 'xml')?.name ?? parts[0]?.name ?? null;
  }
  if (explorer.part) openPart(explorer.part);
}

function initExplorer() {
  $('oxFilter').addEventListener('input', () => { explorer.filter = $('oxFilter').value; renderPartList(); });
}

// =====================================================================
// Images
// =====================================================================

const images = { urls: [], token: 0 };

function usesOf(partName) {
  return (state.snapshot?.nodes ?? []).filter((n) => n.props?.media === partName);
}

function altStatus(n) {
  const s = n.semantics ?? {};
  const alt = s.altText ?? s.alt_text;
  if (s.decorative) return ['decorative', 'native'];
  if (alt && String(alt).trim()) return [`alt: ${clip(alt, 70)}`, 'native'];
  return ['no alternative text', 'heuristic'];
}

async function renderImages() {
  if (!state.doc || state.tab !== 'images') return;
  const token = ++images.token;
  for (const url of images.urls) URL.revokeObjectURL(url);
  images.urls = [];
  const parts = (state.snapshot?.parts ?? []).filter((p) => partKind(p) === 'image');
  const linked = (state.snapshot?.nodes ?? []).filter((n) => n.props?.media && !parts.some((p) => p.name === n.props.media));
  $('imCount').textContent = `${parts.length} picture part(s) · ${formatBytes(parts.reduce((a, p) => a + p.bytes, 0))}${linked.length ? ` · ${linked.length} picture(s) linked from outside the file` : ''}`;
  if (!parts.length) return fill($('imGrid'), el('div', { class: 'prep-detail-empty' }, linked.length ? 'The document stores no pictures; the ones it shows are linked from outside the file.' : 'The document stores no pictures.'));
  const cards = parts.map((part) => {
    const uses = usesOf(part.name);
    const thumb = el('div', { class: 'xt-thumb' }, browserShows(part) ? el('span', { class: 'spinner' }) : el('span', { class: 'ct-muted' }, `${extension(part.name).toUpperCase()} · not drawn by browsers`));
    const size = el('span', { class: 'ct-muted' }, formatBytes(part.bytes));
    const card = el('div', { class: 'xt-card' }, thumb,
      el('div', { class: 'xt-cardbody' },
        el('div', { class: 'xt-name', title: part.name }, part.name.split('/').pop()),
        el('div', { class: 'ct-muted' }, imageMime(part), ' · ', size),
        uses.length
          ? el('ul', { class: 'xt-uses' }, ...uses.map((n) => {
            const [label, tone] = altStatus(n);
            return el('li', {}, el('button', { class: 'xt-link', type: 'button', title: 'Select it and open Structure / Tagging', onclick: () => { select([n.id], 'images'); goToTab('structure'); } }, `${kindLabel(n)} ${clip(nodeLabel(n, 30), 30)}`.trim()), ' ', el('span', { class: `at-badge ${tone}` }, label));
          }))
          : el('div', { class: 'ct-muted' }, 'Not placed by any object the engine read (it may belong to a layout, master, theme or thumbnail).'),
        el('div', { class: 'btn-row', style: 'margin:6px 0 0' },
          el('button', { class: 'btn small', type: 'button', onclick: async () => download(part.name.split('/').pop(), new Uint8Array(await engine('part', { name: part.name })), imageMime(part)) }, 'Download'),
          el('button', { class: 'btn small', type: 'button', onclick: () => { explorer.part = part.name; goToTab('explorer'); } }, 'Open in Explorer'))));
    return { part, card, thumb, size };
  });
  fill($('imGrid'), ...cards.map((c) => c.card));
  for (const { part, thumb, size } of cards) {
    if (!browserShows(part)) continue;
    try {
      const bytes = new Uint8Array(await engine('part', { name: part.name }));
      if (token !== images.token) return;
      const url = URL.createObjectURL(new Blob([bytes], { type: imageMime(part) }));
      images.urls.push(url);
      const img = el('img', { src: url, alt: `Picture stored in ${part.name}`, loading: 'lazy' });
      img.addEventListener('load', () => { size.textContent = `${formatBytes(part.bytes)} · ${img.naturalWidth}×${img.naturalHeight}px`; });
      img.addEventListener('error', () => fill(thumb, el('span', { class: 'ct-muted' }, 'The browser could not decode this picture.')));
      fill(thumb, img);
    } catch (e) {
      if (token === images.token) fill(thumb, el('span', { class: 'ct-muted' }, e.message));
    }
  }
}

// =====================================================================
// Text Coordinate Extract
// =====================================================================

const keyText = (key) => Object.entries(key ?? {}).filter(([k]) => k !== 'type').map(([k, v]) => `${k}=${v}`).join(' ');

function renderCoords() {
  if (!state.doc || state.tab !== 'textcoord') return;
  const evidence = state.layoutEvidence;
  const map = state.sourceMap;
  const body = $('tcBody');
  if (!evidence) {
    $('tcSummary').textContent = 'Waiting for the layout of this view…';
    return fill(body);
  }
  const context = evidence.context ?? {};
  const mapped = new Map((map?.fragments ?? []).map((m) => [m.index, m]));
  const selected = new Set(state.selection.ids);
  $('tcSummary').textContent = `${context.kind ?? 'view'} ${(context.index ?? 0) + 1} · ${evidence.fragments.length} fragment(s) · ${map ? `${map.mapped} mapped, ${map.ambiguous} ambiguous, ${map.unmapped} unmapped` : 'not mapped yet'} · ${evidence.units}, origin ${evidence.origin}${evidence.geometryComplete ? '' : ' · geometry incomplete'}`;
  fill(body, ...evidence.fragments.map((f, i) => {
    const m = mapped.get(i);
    const target = m?.nodeId ? node(m.nodeId) : null;
    const [x, y, w, h] = f.rects?.[0] ?? [];
    return el('tr', { class: target && selected.has(target.id) ? 'sel' : '', tabindex: '0', onclick: () => target && select([target.id], 'coords'), onkeydown: (e) => { if (e.key === 'Enter' && target) select([target.id], 'coords'); } },
      el('td', {}, String(i + 1)),
      el('td', {}, el('b', {}, f.key?.type ?? '—'), el('br'), el('span', { class: 'ct-muted' }, keyText(f.key))),
      el('td', {}, clip(f.text ?? '', 90)),
      el('td', { class: 'xt-mono' }, x == null ? '—' : `${Math.round(x)}, ${Math.round(y)} · ${Math.round(w)}×${Math.round(h)}`, f.rects.length > 1 && el('span', { class: 'ct-muted' }, ` +${f.rects.length - 1} rect(s)`)),
      el('td', {}, target ? `${kindLabel(target)} ${clip(nodeLabel(target, 40), 40)}` : el('span', { class: 'ct-muted' }, m?.status ?? 'unmapped')));
  }));
}

function initCoords() {
  $('tcDownload').addEventListener('click', () => {
    if (!state.layoutEvidence) return toast('No layout yet');
    const mapped = new Map((state.sourceMap?.fragments ?? []).map((m) => [m.index, m]));
    const context = state.layoutEvidence.context ?? {};
    download(`${baseName()}.${context.kind ?? 'view'}${(context.index ?? 0) + 1}.text-coords.json`, {
      ...state.layoutEvidence,
      fragments: state.layoutEvidence.fragments.map((f, i) => ({ ...f, map: mapped.get(i) ?? null })),
    });
  });
}

// =====================================================================
// Conversion
// =====================================================================

const FORMAT_LABEL = { doc: 'Word 97–2003 (.doc)', xls: 'Excel 97–2003 (.xls)', ppt: 'PowerPoint 97–2003 (.ppt)', docx: 'Word (.docx)', xlsx: 'Excel (.xlsx)', pptx: 'PowerPoint (.pptx)' };

function renderConversion() {
  if (!state.doc || state.tab !== 'conversion') return;
  const c = state.conversion;
  const out = $('cvOut');
  if (!c) {
    return fill(out, el('div', { class: 'ct-ok' }, `${state.doc.name} is already an Office Open XML file (${state.doc.format.toUpperCase()}). No conversion was needed.`),
      el('p', { class: 'ct-note', style: 'margin-top:10px' }, 'Upload a legacy .doc, .xls or .ppt file and it is converted to .docx, .xlsx or .pptx here in the browser by office_oxide, then opened in every tab. This page shows what the conversion carried over.'));
  }
  const r = c.report;
  const rows = conversionRows(r);
  const lost = rows.filter((row) => !row[3]);
  fill(out,
    el('div', { class: r.textKept ? 'ct-ok' : 'ct-error' }, `${c.sourceName} (${FORMAT_LABEL[r.from]}) was converted to ${FORMAT_LABEL[r.to]} and opened as ${state.doc.name}. `,
      r.textKept ? 'A fresh read of the converted file gives the same text as the original.' : 'A fresh read of the converted file does NOT give the same text as the original; compare the counts below.'),
    el('div', { class: 'ct-kv-grid', style: 'margin:10px 0' },
      el('span', {}, 'Original'), el('span', {}, `${formatBytes(r.sourceBytes)} · ${FORMAT_LABEL[r.from]}`),
      el('span', {}, 'Converted'), el('span', {}, `${formatBytes(r.convertedBytes)} · ${FORMAT_LABEL[r.to]}`),
      el('span', {}, 'Engine'), el('span', {}, 'office_oxide, through its intermediate representation, in this browser')),
    el('div', { class: 'btn-row' },
      el('button', { class: 'btn btn-primary', type: 'button', onclick: async () => download(state.doc.name, new Uint8Array(await engine('originalBytes')), 'application/octet-stream') }, `Download converted .${r.to}`),
      el('button', { class: 'btn', type: 'button', onclick: () => download(c.sourceName, c.sourceBytes, 'application/octet-stream') }, `Download original .${r.from}`),
      el('button', { class: 'btn', type: 'button', onclick: () => download(`${baseName()}.conversion.json`, r) }, 'Download report JSON')),
    el('h4', { class: 'ct-h' }, 'What was read from the original, and what a fresh read of the result finds'),
    el('table', { class: 'xt-table' }, el('thead', {}, el('tr', {}, el('th', {}, 'Content'), el('th', {}, `Original .${r.from}`), el('th', {}, `Converted .${r.to}`), el('th', {}, ''))),
      el('tbody', {}, ...rows.map(([label, before, after, same]) => el('tr', { class: same ? '' : 'diff' }, el('td', {}, label), el('td', {}, before.toLocaleString()), el('td', {}, after.toLocaleString()), el('td', {}, same ? 'same' : `${after - before > 0 ? '+' : ''}${(after - before).toLocaleString()}`))))),
    lost.length > 0 && el('p', { class: 'ct-note', style: 'margin-top:8px' }, `${lost.length} count(s) differ. A difference is not always a loss: the two formats group the same content differently (for example a run split in two, or a list read back as paragraphs).`),
    r.damage?.length > 0 && el('div', {}, el('h4', { class: 'ct-h' }, `Damage the reader reported in the original (${r.damage.length})`),
      el('ul', { class: 'side-list' }, ...r.damage.map((d) => el('li', {}, el('b', {}, d.kind), d.part ? ` · ${d.part}` : '', ` — ${d.detail}`)))),
    el('h4', { class: 'ct-h' }, 'What this conversion does not carry over'),
    el('p', { class: 'ct-note' }, 'The conversion rebuilds the document from its content: text, headings, lists, tables and pictures. Page layout, fonts, colours, most character and paragraph formatting, headers and footers as designed, charts, macros and embedded objects are not rebuilt, so the converted file reads the same but does not look the same. Check it in the Preview tab, and keep the original.'));
}

// =====================================================================

// ---------- read aloud (Preview / Reader) ----------

function initReadAloud() {
  const speak = $('raSpeak');
  const stop = $('raStop');
  const status = $('raStatus');
  if (!('speechSynthesis' in window)) {
    speak.disabled = true; stop.disabled = true;
    status.textContent = 'This browser has no speech synthesis.';
    return;
  }
  const end = (note = '') => { stop.disabled = true; speak.disabled = false; status.textContent = note; };
  speak.addEventListener('click', () => {
    const words = viewer.viewText().trim();
    if (!words) return end('There is no text in this view to read.');
    window.speechSynthesis.cancel();
    const utterance = new SpeechSynthesisUtterance(words);
    const language = state.snapshot?.metadata?.language;
    if (language) utterance.lang = language;
    utterance.onend = () => end('');
    utterance.onerror = (e) => end(e.error === 'canceled' || e.error === 'interrupted' ? '' : `Speech stopped: ${e.error}`);
    speak.disabled = true; stop.disabled = false;
    status.textContent = `Reading ${words.split(/\s+/).length.toLocaleString()} words of this view with the browser's voice${language ? ` (${language})` : ''}…`;
    window.speechSynthesis.speak(utterance);
  });
  stop.addEventListener('click', () => { window.speechSynthesis.cancel(); end(''); });
  // A new document or another tab ends the reading.
  on((what) => { if ((what.includes('tab') || what.includes('doc')) && window.speechSynthesis.speaking) { window.speechSynthesis.cancel(); end(''); } });
}

export function initExtract() {
  initReadAloud();
  initText();
  initExplorer();
  initCoords();
  on((what) => {
    const changed = (key) => what.includes(key);
    if (changed('tab') || changed('doc') || changed('snapshot')) {
      renderText();
      renderExplorer();
      renderImages();
      renderConversion();
    }
    if (changed('tab') || changed('sourceMap') || changed('selection') || changed('doc')) renderCoords();
  });
}
