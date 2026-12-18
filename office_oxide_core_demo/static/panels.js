// The tab panels. Each one renders from the shared state and changes the
// document only by sending operations to the revision coordinator.

import {
  $, el, fill, clip, state, set, on, select, node, engine, toast, jsonHtml, download, commit, commitChangeSet, undo, redo, undoEntry,
  runCheck, runProposals, capability, kindLabel, nodeLabel, currentBytes,
} from './core.js';
import * as viewer from './viewer.js';

const sem = (n) => n.semantics ?? {};
const firstSelected = () => (state.selection.ids.length ? node(state.selection.ids[0]) : null);

function busy(button, fn) {
  return async () => {
    if (button.disabled) return;
    button.disabled = true;
    try { await fn(); } catch (e) { console.error(e); } finally { button.disabled = false; }
  };
}

function kv(pairs) {
  return el('div', { class: 'ct-kv-grid' }, ...pairs.filter((p) => p && p[1] !== undefined && p[1] !== null && p[1] !== '').flatMap(([k, v]) => [el('span', {}, k), el('span', {}, typeof v === 'object' && !v.nodeType ? JSON.stringify(v) : v)]));
}

function resultBox(result) {
  if (!result) return null;
  return el('div', {}, ...result.operations.map((o) => el('div', { class: o.status === 'rejected' || o.status === 'not_committed' ? 'ct-error' : 'ct-ok' },
    `${o.kind}: ${o.status}`,
    o.verified === true ? ' · read back from the new revision and verified' : o.verified === false ? ' · read back but NOT as requested' : '',
    o.code ? ` · ${o.code}` : '', o.reason ? ` — ${o.reason}` : '')));
}

// =====================================================================
// Property editing, shared by Structure and the checker
// =====================================================================

function field(label, control, cap) {
  if (cap && !cap.supported) {
    control.disabled = true;
    control.title = cap.reason ?? '';
  }
  return el('label', { class: 'field' }, label, control, cap && !cap.supported && el('span', { class: 'why' }, `Unavailable: ${cap.reason}`));
}

function applyButton(label, build, cap, done) {
  const button = el('button', { class: 'btn btn-primary small', type: 'button', disabled: cap && !cap.supported }, label);
  const out = el('div', { 'aria-live': 'polite' });
  button.addEventListener('click', busy(button, async () => {
    const operations = build();
    if (!operations) return;
    const result = await commit(operations);
    fill(out, resultBox(result) ?? '');
    done?.(result);
  }));
  return el('div', {}, button, out);
}

/** Editable accessibility properties of one node, each bound to the operation that writes it. */
function propertyForm(n) {
  const s = sem(n);
  const blocks = [];
  const has = (kind) => n.capabilities?.some((c) => c.kind === kind);

  if (has('set_alt_text')) {
    const cap = capability(n, 'set_alt_text');
    const capDec = capability(n, 'set_decorative');
    const description = el('textarea', { rows: '3' }, s.altText ?? '');
    const title = el('input', { type: 'text', value: s.title ?? '' });
    const decorative = el('input', { type: 'checkbox', checked: s.decorative === true, disabled: !capDec.supported });
    blocks.push(el('div', { class: 'prep-section' }, el('h4', {}, 'Alternative text'),
      field('Description', description, cap), field('Title (optional)', title, cap),
      el('label', { class: 'field inline' }, decorative, 'Decorative: conveys no information', !capDec.supported && el('span', { class: 'why' }, capDec.reason)),
      applyButton('Apply', () => {
        if (decorative.checked !== (s.decorative === true)) {
          return [{ kind: 'set_decorative', targetId: n.id, expected: { decorative: s.decorative === true }, value: { decorative: decorative.checked } }];
        }
        const value = { description: description.value };
        if (title.value !== (s.title ?? '')) value.title = title.value;
        return [{ kind: 'set_alt_text', targetId: n.id, expected: { altText: s.altText ?? null }, value }];
      }, cap)));
  }
  if (has('set_heading_level')) {
    const cap = capability(n, 'set_heading_level');
    const level = el('select', {}, el('option', { value: '' }, 'Not a heading'), ...[1, 2, 3, 4, 5, 6, 7, 8, 9].map((l) => el('option', { value: l, selected: s.level === l }, `Heading ${l}`)));
    const mode = el('select', {}, el('option', { value: 'style' }, 'Heading style (the native way; adds a bare style if the file has none)'), el('option', { value: 'outline' }, 'Outline level only (never changes appearance)'));
    blocks.push(el('div', { class: 'prep-section' }, el('h4', {}, 'Heading'),
      el('p', { class: 'ct-note' }, s.level ? `Natively level ${s.level}, stated by ${s.levelSource}${s.styleName ? ` (${s.styleName})` : ''}.` : `Not a native heading${s.styleName ? `; style "${s.styleName}"` : ''}.`),
      field('Level', level, cap), field('How to store it', mode, cap),
      applyButton('Apply', () => [{ kind: 'set_heading_level', targetId: n.id, expected: { level: s.level ?? null }, value: { level: level.value ? Number(level.value) : null, mode: mode.value } }], cap)));
  }
  if (has('set_table_header_row')) {
    const cap = capability(n, 'set_table_header_row');
    const header = el('input', { type: 'checkbox', checked: s.headerRow === true, disabled: !cap.supported });
    blocks.push(el('div', { class: 'prep-section' }, el('h4', {}, 'Header row'),
      el('label', { class: 'field inline' }, header, n.kind === 'tableRow' ? 'This row is a header row' : 'The first row is a header row'),
      !cap.supported && el('span', { class: 'field why' }, `Unavailable: ${cap.reason}`),
      applyButton('Apply', () => [{ kind: 'set_table_header_row', targetId: n.id, expected: { header: s.headerRow === true }, value: { header: header.checked } }], cap)));
  }
  if (has('set_language')) {
    const cap = capability(n, 'set_language');
    const language = el('input', { type: 'text', value: s.lang ?? '', placeholder: 'en-US' });
    blocks.push(el('div', { class: 'prep-section' }, el('h4', {}, 'Text language'), field('Language tag', language, cap),
      applyButton('Apply', () => [{ kind: 'set_language', targetId: n.id, expected: { language: s.lang ?? null }, value: { language: language.value.trim() } }], cap)));
  }
  if (has('set_hyperlink_tooltip')) {
    const cap = capability(n, 'set_hyperlink_tooltip');
    const tip = el('input', { type: 'text', value: s.title ?? '' });
    blocks.push(el('div', { class: 'prep-section' }, el('h4', {}, 'Link ScreenTip'), kv([['Target', s.linkTarget]]), field('ScreenTip', tip, cap),
      applyButton('Apply', () => [{ kind: 'set_hyperlink_tooltip', targetId: n.id, expected: { tooltip: s.title ?? null }, value: { tooltip: tip.value } }], cap)));
  }
  if (has('rename_sheet')) {
    const cap = capability(n, 'rename_sheet');
    const name = el('input', { type: 'text', value: s.name ?? '', maxlength: '31' });
    blocks.push(el('div', { class: 'prep-section' }, el('h4', {}, 'Sheet name'), field('Name', name, cap),
      el('p', { class: 'ct-note' }, 'Formulas, defined names, charts, links and pivot sources that refer to the sheet are rewritten with it.'),
      applyButton('Rename', () => [{ kind: 'rename_sheet', targetId: n.id, expected: { name: s.name }, value: { name: name.value } }], cap)));
  }
  if (has('set_reading_order')) blocks.push(readingOrderForm(n));
  for (const cap of (n.capabilities ?? []).filter((c) => !c.supported && !['set_alt_text', 'set_decorative', 'set_heading_level', 'set_table_header_row', 'set_language', 'set_hyperlink_tooltip', 'rename_sheet', 'set_text'].includes(c.kind))) {
    blocks.push(el('div', { class: 'prep-section' }, el('h4', {}, cap.kind), el('p', { class: 'field why' }, `Unavailable: ${cap.reason}`)));
  }
  if (has('set_text')) {
    const cap = capability(n, 'set_text');
    blocks.push(el('div', { class: 'prep-section' }, el('h4', {}, 'Text'),
      cap.supported ? el('button', { class: 'btn small', type: 'button', onclick: () => document.querySelector('.tab[data-tab="edit"]').click() }, 'Edit this text…') : el('p', { class: 'field why' }, `Text editing unavailable: ${cap.reason}`)));
  }
  return blocks;
}

function readingOrderForm(slide) {
  const cap = capability(slide, 'set_reading_order');
  let order = [...(slide.props?.readingOrder ?? [])];
  const original = [...order];
  const list = el('ol', { style: 'padding-left:20px;font-size:12.5px;display:flex;flex-direction:column;gap:4px' });
  const allow = el('input', { type: 'checkbox' });
  const draw = () => fill(list, ...order.map((id, i) => {
    const n = node(id);
    const move = (d) => () => { const j = i + d; if (j < 0 || j >= order.length) return; [order[i], order[j]] = [order[j], order[i]]; draw(); };
    return el('li', {},
      el('button', { class: 'btn small', type: 'button', 'aria-label': 'Move earlier', onclick: move(-1), disabled: i === 0 }, '↑'), ' ',
      el('button', { class: 'btn small', type: 'button', 'aria-label': 'Move later', onclick: move(1), disabled: i === order.length - 1 }, '↓'), ' ',
      el('button', { class: 'btn small', type: 'button', onclick: () => select([id], 'tree') }, `${kindLabel(n)} ${clip(nodeLabel(n) || sem(n).name || '', 40)}`));
  }));
  draw();
  return el('div', { class: 'prep-section' }, el('h4', {}, 'Reading order'),
    el('p', { class: 'ct-note' }, 'The order of the slide\'s shape tree is what a screen reader follows. It is also the stacking order: later objects are drawn on top. A reorder that would change which of two overlapping objects is on top is refused unless you allow it.'),
    list,
    el('label', { class: 'field inline' }, allow, 'Allow the stacking of overlapping objects to change'),
    applyButton('Apply order', () => {
      if (order.join() === original.join()) { toast('The order is unchanged'); return null; }
      return [{ kind: 'set_reading_order', targetId: slide.id, expected: { order: original }, value: { order, allowStackingChange: allow.checked } }];
    }, cap));
}

function nodeDetail(n) {
  const s = sem(n);
  const c = n.context ?? {};
  const src = n.source;
  return [
    el('h3', {}, `${kindLabel(n)} `, el('span', { class: 'ct-muted' }, clip(nodeLabel(n), 70))),
    el('div', { class: 'prep-metaline' }, n.id),
    el('div', { class: 'prep-section' }, el('h4', {}, 'Native source'), kv([
      ['Package part', src.part], ['Native id', src.nativeId ? `${src.nativeIdKind} = ${src.nativeId}${src.nativeIdUnique === false ? ' (not unique in the part: not used as identity)' : ''}` : 'none: located by structure'],
      ['Locator (this revision only)', src.locator], ['Fingerprint', src.fingerprint],
      ['Where', c.slide != null ? `slide ${c.slide + 1}${c.shapePath ? `, shape tree path ${c.shapePath}` : ''}` : c.sheetName ? `${c.sheetName}${c.range ? `!${c.range}` : ''}` : c.story ? `${c.story}${c.paragraphOrdinal != null ? `, paragraph ${c.paragraphOrdinal + 1} of the part` : ''}` : null],
      ['Frame (EMU)', c.frameEmu], ['Rotation', c.rotationDeg ? `${c.rotationDeg}°` : null],
    ])),
    el('div', { class: 'prep-section' }, el('h4', {}, 'Native semantics'), Object.keys(s).length ? kv(Object.entries(s)) : el('p', { class: 'ct-note' }, 'The file states no accessibility semantics for this object.')),
    n.text != null && el('div', { class: 'prep-section' }, el('h4', {}, `Text${n.textLength > (n.text?.length ?? 0) ? ` (first ${n.text.length} of ${n.textLength} units)` : ''}`), el('p', {}, clip(n.text, 400) || '∅')),
    Object.keys(n.props ?? {}).length > 0 && el('details', { class: 'prep-section' }, el('summary', { class: 'ct-muted', style: 'cursor:pointer' }, 'Resolved properties (evidence)'), el('pre', { class: 'output', style: 'max-height:220px', html: jsonHtml(n.props) })),
    ...propertyForm(n),
  ];
}

// =====================================================================
// Preview / Reader
// =====================================================================

function renderReader() {
  const out = $('readerText');
  const v = viewer.current();
  if (!v.renderer) return;
  const q = (state.searchQuery ?? '').trim();
  const mark = (text) => {
    if (!q) return [text];
    const parts = [];
    const lower = text.toLowerCase();
    let at = 0, i;
    while ((i = lower.indexOf(q, at)) >= 0) { parts.push(text.slice(at, i), el('mark', {}, text.slice(i, i + q.length))); at = i + q.length; }
    parts.push(text.slice(at));
    return parts;
  };
  if (v.renderer.table) {
    const t = v.renderer.table(v.index);
    fill(out, el('table', { class: 'prep-table' }, el('caption', { class: 'sr-only' }, `${t.name}: visible cells`),
      el('thead', {}, el('tr', {}, el('th', {}, ''), ...t.columns.map((c) => el('th', { scope: 'col' }, c)))),
      el('tbody', {}, ...t.rows.map((r) => el('tr', {}, el('th', { scope: 'row' }, r.label), ...r.cells.map((c) => el('td', {}, ...mark(c))))))));
    return;
  }
  const blocks = v.frags.filter((f) => f.text?.trim()).map((f) => {
    const n = f.nodeId ? node(f.nodeId) : null;
    const tag = n && sem(n).role === 'heading' ? `h${Math.min(6, sem(n).level + 2)}` : 'p';
    return el(tag, { style: 'margin:0 0 8px 0;font-size:13px;font-weight:' + (tag === 'p' ? '400' : '600') }, ...mark(f.text));
  });
  fill(out, ...(blocks.length ? blocks : [el('p', { class: 'ct-muted' }, 'This view has no text.')]));
}

// =====================================================================
// Structure / Tagging
// =====================================================================

const expanded = new Set();

function treeRow(n, depth) {
  const s = sem(n);
  const kids = n.children ?? [];
  const open = expanded.has(n.id);
  const flags = [];
  if (['image', 'chart', 'group', 'graphicFrame'].includes(n.kind) || (n.kind === 'shape' && n.capabilities?.some((c) => c.kind === 'set_alt_text'))) {
    if (s.decorative) flags.push(el('span', { class: 'vt-flag dim' }, 'decorative'));
    else if (s.altText) flags.push(el('span', { class: 'vt-flag ok' }, 'alt'));
    else if (n.kind !== 'shape') flags.push(el('span', { class: 'vt-flag' }, 'no alt'));
  }
  if (s.headerRow === true) flags.push(el('span', { class: 'vt-flag ok' }, 'header row'));
  if (s.hidden) flags.push(el('span', { class: 'vt-flag dim' }, 'hidden'));
  if (n.props?.formula) flags.push(el('span', { class: 'vt-flag dim' }, 'formula'));
  const row = el('div', {
    class: `vt-node${state.selection.ids.includes(n.id) ? ' selected' : ''}`, role: 'treeitem', tabindex: '-1', 'aria-level': String(depth + 1), 'aria-selected': state.selection.ids.includes(n.id) ? 'true' : 'false',
    ...(kids.length ? { 'aria-expanded': open ? 'true' : 'false' } : {}), dataset: { id: n.id },
  },
    kids.length ? el('button', { class: 'vt-twist', type: 'button', tabindex: '-1', 'aria-hidden': 'true', dataset: { twist: n.id } }, open ? '▾' : '▸') : el('span', { class: 'vt-twist' }),
    el('span', { class: 'vt-type' }, kindLabel(n)), el('span', { class: 'vt-text' }, nodeLabel(n)), ...flags);
  const item = el('li', { role: 'none' }, row);
  if (kids.length && open) {
    const shown = kids.slice(0, 400);
    item.append(el('ul', { role: 'group' }, ...shown.map((id) => node(id)).filter(Boolean).map((k) => treeRow(k, depth + 1)),
      kids.length > shown.length && el('li', { class: 'ct-muted', style: 'padding:2px 18px' }, `… ${kids.length - shown.length} more; use the filter`)));
  }
  return item;
}

function renderTree() {
  const tree = $('stTree');
  if (!state.snapshot) return;
  const q = $('stFilter').value.trim().toLowerCase();
  let items;
  if (q) {
    const hits = state.snapshot.nodes.filter((n) => `${kindLabel(n)} ${n.kind} ${nodeLabel(n, 300)} ${sem(n).altText ?? ''}`.toLowerCase().includes(q)).slice(0, 300);
    items = hits.map((n) => treeRow({ ...n, children: [] }, 0));
    $('stCount').textContent = `${hits.length}${hits.length === 300 ? '+' : ''} match(es)`;
  } else {
    items = state.snapshot.roots.map((id) => node(id)).filter(Boolean).map((n) => treeRow(n, 0));
    $('stCount').textContent = `${state.snapshot.nodes.length.toLocaleString()} nodes`;
  }
  fill(tree, el('ul', { role: 'none' }, ...items));
  const first = tree.querySelector('.vt-node.selected') ?? tree.querySelector('.vt-node');
  if (first) first.tabIndex = 0;
}

function expandTo(id) {
  let at = node(id)?.parent;
  while (at) { expanded.add(at); at = node(at)?.parent; }
}

function renderStructureDetail() {
  const detail = $('stDetail');
  const ids = state.selection.ids;
  const note = state.selection.note;
  if (!ids.length) {
    fill(detail, el('div', { class: 'prep-detail-empty' }, note ?? 'Click an object in the document, draw a box around content, or pick a node in the tree to see its native source and accessibility properties.'));
    return;
  }
  const first = node(ids[0]);
  fill(detail, 
    note && el('p', { class: 'ct-note', style: 'margin-bottom:8px' }, `Selection: ${note}`),
    ids.length > 1 && el('div', { class: 'prep-section', style: 'margin-top:0' }, el('h4', {}, `${ids.length} native targets`),
      el('div', { class: 'btn-row', style: 'margin:0;gap:4px' }, ...ids.slice(0, 40).map((id) => el('button', { class: 'btn small', type: 'button', onclick: () => select([id], 'detail') }, `${kindLabel(node(id))} ${clip(nodeLabel(node(id)), 22)}`)))),
    ...nodeDetail(first));
}

function renderDocumentProps() {
  const m = state.snapshot?.metadata ?? {};
  const title = el('input', { type: 'text', value: m.title ?? '' });
  const language = el('input', { type: 'text', value: m.defaultTextLanguage ?? m.language ?? '', placeholder: 'en-US' });
  fill($('stDocument'), 
    el('h3', {}, 'Document properties'),
    el('div', { class: 'prep-metaline' }, 'docProps/core.xml' + (state.doc.format === 'docx' ? ' · word/styles.xml docDefaults' : '')),
    field('Title', title), applyButton('Set title', () => [{ kind: 'set_title', expected: { title: m.title ?? null }, value: { title: title.value } }]),
    el('div', { style: 'height:10px' }),
    field(`Language${state.doc.format === 'docx' ? ' (package property and default text language)' : ' (package property)'}`, language),
    applyButton('Set language', () => [{ kind: 'set_language', expected: { language: m.language ?? null }, value: { language: language.value.trim() } }]),
  );
}

function renderStructureChips() {
  const snap = state.snapshot;
  if (!snap) return;
  const count = (f) => snap.nodes.filter(f).length;
  const chips = {
    docx: [['headings', count((n) => sem(n).role === 'heading')], ['tables', count((n) => n.kind === 'table')], ['drawings', count((n) => ['image', 'chart', 'shape', 'group'].includes(n.kind))], ['links', count((n) => n.kind === 'hyperlink')]],
    pptx: [['slides', count((n) => n.kind === 'slide')], ['titled', count((n) => n.kind === 'slide' && sem(n).title)], ['pictures', count((n) => n.kind === 'image')], ['groups', count((n) => n.kind === 'group')]],
    xlsx: [['sheets', count((n) => n.kind === 'sheet')], ['tables', count((n) => n.kind === 'sheetTable')], ['merged', count((n) => n.kind === 'mergedRange')], ['drawings', count((n) => n.context?.anchorIndex != null)], ['formulas', count((n) => n.props?.formula != null)]],
  }[snap.format];
  fill($('stChips'), ...chips.map(([label, n]) => el('span', { class: 'vt-chip' }, el('b', {}, String(n)), ` ${label}`)));
}

function initStructure() {
  const tree = $('stTree');
  tree.addEventListener('click', (e) => {
    const twist = e.target.closest('[data-twist]');
    const row = e.target.closest('.vt-node');
    if (!row) return;
    const id = row.dataset.id;
    if (twist) { expanded.has(id) ? expanded.delete(id) : expanded.add(id); renderTree(); return; }
    select([id], 'tree');
    viewer.reveal(id);
  });
  tree.addEventListener('keydown', (e) => {
    const row = e.target.closest('.vt-node');
    const rows = [...tree.querySelectorAll('.vt-node')];
    if (!row) { if (e.key === 'ArrowDown' || e.key === 'Enter') { rows[0]?.focus(); e.preventDefault(); } return; }
    const at = rows.indexOf(row);
    const id = row.dataset.id;
    const refocus = () => { renderTree(); tree.querySelector(`.vt-node[data-id="${CSS.escape(id)}"]`)?.focus(); };
    if (e.key === 'ArrowDown') { rows[at + 1]?.focus(); e.preventDefault(); }
    else if (e.key === 'ArrowUp') { rows[at - 1]?.focus(); e.preventDefault(); }
    else if (e.key === 'ArrowRight' && row.hasAttribute('aria-expanded')) { expanded.add(id); refocus(); e.preventDefault(); }
    else if (e.key === 'ArrowLeft') { if (expanded.has(id)) { expanded.delete(id); refocus(); } else { const parent = node(id)?.parent; if (parent) tree.querySelector(`.vt-node[data-id="${CSS.escape(parent)}"]`)?.focus(); } e.preventDefault(); }
    else if (e.key === 'Enter' || e.key === ' ') { select([id], 'tree'); viewer.reveal(id); e.preventDefault(); }
  });
  $('stFilter').addEventListener('input', renderTree);
}

// =====================================================================
// Auto tag
// =====================================================================

let atSelected = null;

function renderAutoTag() {
  const set_ = state.proposals;
  const list = $('atList');
  for (const id of ['atAcceptAll', 'atClear']) $(id).disabled = !set_;
  if (!set_) {
    fill(list, el('div', { class: 'prep-detail-empty' }, 'Press Analyze. Proposals are read from the current revision; a commit clears them.'));
    $('atSummary').textContent = 'No analysis yet.';
    fill($('atChips'));
    fill($('atDetail'), el('div', { class: 'prep-detail-empty' }, 'Pick a proposal to see its evidence and the operation that would persist it.'));
    $('atApply').disabled = true;
    $('atCount').textContent = '';
    return;
  }
  const hideNative = $('atHideNative').checked;
  const writable = (p) => p.operations?.length > 0;
  const shown = set_.proposals.filter((p) => !(hideNative && p.provenance === 'native' && !writable(p) && p.persistence.supported));
  const accepted = set_.proposals.filter((p) => state.reviews.get(p.id) === 'accepted' && writable(p));
  $('atApply').disabled = accepted.length === 0;
  $('atApply').textContent = accepted.length ? `Apply ${accepted.length} accepted` : 'Apply accepted';
  $('atCount').textContent = `${shown.length} of ${set_.proposals.length}`;
  $('atSummary').textContent = `Analysis ${set_.analysisId.slice(0, 10)} of revision ${set_.revision}. ${set_.notes.join(' ')}`
    + (set_.layoutViews?.length ? '' : ' No layout regions were used: run Layout Detection on a page first to add them as evidence.');
  const by = (prov) => set_.proposals.filter((p) => p.provenance === prov).length;
  fill($('atChips'), ...['native', 'style', 'layout', 'heuristic'].filter((p) => by(p)).map((p) => el('span', { class: 'vt-chip' }, el('b', {}, String(by(p))), ` ${p}`)));
  fill(list, ...shown.map((p) => {
    const n = node(p.target);
    const review = state.reviews.get(p.id);
    const check = el('input', { type: 'checkbox', checked: review === 'accepted', disabled: !writable(p), 'aria-label': `Accept ${p.role} for ${clip(nodeLabel(n ?? {}), 40)}`, title: writable(p) ? 'Accept' : p.persistence.supported ? 'Already native: nothing to write' : `No native writer: ${p.persistence.reason}` });
    check.addEventListener('click', (e) => { e.stopPropagation(); const reviews = new Map(state.reviews); check.checked ? reviews.set(p.id, 'accepted') : reviews.delete(p.id); set({ reviews }); });
    const props = Object.entries(p.properties ?? {}).filter(([, v]) => v != null && typeof v !== 'object').map(([k, v]) => `${k} ${clip(v, 24)}`).join(', ');
    return el('div', { class: `at-row${atSelected === p.id ? ' sel' : ''}`, role: 'button', tabindex: '0', onclick: () => pick(p), onkeydown: (e) => { if (e.key === 'Enter') pick(p); } },
      check, el('span', {}, el('span', { class: 'vt-type' }, p.role), ' ', el('span', { class: `at-badge ${p.provenance}` }, p.provenance)),
      el('span', { class: 'ct-text' }, clip(n ? nodeLabel(n) : p.target, 60), el('small', {}, props)),
      el('span', { class: 'ct-page' }, `${Math.round(p.confidence * 100)}%`));
  }));
  // A list is shown through all of its items, not only the first.
  function pick(p) { atSelected = p.id; select(p.operations?.[0]?.value?.items ?? [p.target], 'autotag'); renderAutoTag(); renderAutoTagDetail(p); }
}

function renderAutoTagDetail(p) {
  const n = node(p.target);
  fill($('atDetail'), 
    el('h3', {}, `Proposed: ${p.role}`), el('div', { class: 'prep-metaline' }, p.id),
    kv([['Target', n ? `${kindLabel(n)} — ${clip(nodeLabel(n), 80)}` : p.target], ['Proposed', p.properties], ['Natively today', p.current], ['Provenance', p.provenance], ['Confidence', `${Math.round(p.confidence * 100)}%`], ['Review state', state.reviews.get(p.id) ?? p.reviewState], ['Changes rendering', p.changesRendering ? 'possibly' : 'no']]),
    el('h4', { class: 'ct-h' }, 'Evidence'),
    el('table', { class: 'prep-table' }, el('thead', {}, el('tr', {}, el('th', {}, 'Rule'), el('th', {}, 'Value'), el('th', {}, 'Weight'))), el('tbody', {}, ...p.evidence.map((e) => el('tr', {}, el('td', {}, el('code', {}, e.rule)), el('td', {}, clip(e.value, 80)), el('td', {}, String(e.weight)))))),
    el('h4', { class: 'ct-h' }, 'Native persistence'),
    p.persistence.supported
      ? (p.operations?.length ? el('pre', { class: 'output', style: 'max-height:200px', html: jsonHtml(p.operations) }) : el('p', { class: 'ct-note' }, 'The file already states this natively; there is nothing to write.'))
      : el('div', { class: 'ct-notice' }, `No native operation: ${p.persistence.reason}`),
  );
}

function initAutoTag() {
  $('atAnalyze').addEventListener('click', busy($('atAnalyze'), async () => { atSelected = null; await runProposals(); }));
  $('atHideNative').addEventListener('change', renderAutoTag);
  $('atAcceptAll').addEventListener('click', () => set({ reviews: new Map(state.proposals.proposals.filter((p) => p.operations?.length).map((p) => [p.id, 'accepted'])) }));
  $('atClear').addEventListener('click', () => set({ reviews: new Map() }));
  $('atApply').addEventListener('click', busy($('atApply'), async () => {
    const accepted = state.proposals.proposals.filter((p) => state.reviews.get(p.id) === 'accepted' && p.operations?.length);
    const result = await commit(accepted.flatMap((p) => p.operations), { label: `Auto tag: ${accepted.length} accepted proposal(s)`, transaction: 'independent' });
    fill($('atDetail'), el('h3', {}, 'Applied'), resultBox(result) ?? '');
  }));
}

// =====================================================================
// Accessibility Checker
// =====================================================================

const openOutcome = (f) => f.outcome === 'fail' || f.outcome === 'needs_review';
const isPdfUa = (s) => s.standard.startsWith('PDF/UA');
const standardKey = (s) => `${s.standard}|${s.clause}`;
const standardShort = (s) => (isPdfUa(s) ? `PDF/UA ${s.clause}` : `WCAG ${s.clause}`);

/** Whether a finding or rule bears on the standard filter's value: all, a whole standard, or one clause. */
function matchesStandard(standards, wanted) {
  if (wanted === 'all') return true;
  if (wanted === 'wcag') return standards.some((s) => !isPdfUa(s));
  if (wanted === 'pdfua') return standards.some(isPdfUa);
  return standards.some((s) => standardKey(s) === wanted);
}

function standardBadges(standards) {
  return el('div', { class: 'ck-standards' }, ...standards.map((s) => el('span', { class: `at-badge ${isPdfUa(s) ? 'style' : 'native'}`, title: `${s.standard} — ${s.relation === 'requirement' ? 'the rule tests this' : s.relation === 'export' ? 'a PDF exported from this file builds the required structure from this property' : 'the rule bears on this'}` }, `${standardShort(s)} · ${s.relation}`)));
}

const fixableHere = (f) => ['automatic', 'needs_input'].includes(f.fix.fixability) && f.fix.operations?.length > 0;

function renderChecker() {
  const report = state.report;
  $('ckDownload').disabled = !report;
  $('ckUndo').disabled = !state.doc?.canUndo;
  $('ckRedo').disabled = !state.doc?.canRedo;
  for (const [id, key] of [['edUndo', 'canUndo'], ['edRedo', 'canRedo']]) $(id).disabled = !state.doc?.[key];
  if (!report) { fill($('ckList')); $('ckSummary').textContent = 'No check yet.'; return; }
  $('ckProfile').textContent = `${report.profile} · revision ${report.revision}`;
  const ruleSelect = $('ckFilterRule');
  const wanted = ruleSelect.value;
  fill(ruleSelect, el('option', { value: 'all' }, 'All rules'), ...report.rules.map((r) => el('option', { value: r.ruleId, selected: r.ruleId === wanted }, `${r.title} (${r.fail + r.needsReview})`)));
  const standardSelect = $('ckFilterStandard');
  const wantedStandard = standardSelect.value || 'all';
  const clauses = new Map();
  for (const r of report.rules) for (const st of r.standards) clauses.set(standardKey(st), st);
  const sorted = [...clauses.entries()].sort((a, b) => a[0].localeCompare(b[0], undefined, { numeric: true }));
  fill(standardSelect,
    el('option', { value: 'all' }, 'All standards'),
    el('option', { value: 'wcag', selected: wantedStandard === 'wcag' }, 'WCAG 2.2 (any criterion)'),
    el('option', { value: 'pdfua', selected: wantedStandard === 'pdfua' }, 'PDF/UA-1 (any clause)'),
    ...sorted.map(([key, st]) => el('option', { value: key, selected: key === wantedStandard }, standardShort(st))));
  const outcome = $('ckFilterOutcome').value;
  const shown = report.findings.filter((f) => (outcome === 'all' || (outcome === 'open' ? openOutcome(f) : f.outcome === outcome))
    && (ruleSelect.value === 'all' || f.ruleId === ruleSelect.value) && matchesStandard(f.standards ?? [], standardSelect.value) && (!$('ckFixable').checked || fixableHere(f)));
  const n = (o) => report.findings.filter((f) => f.outcome === o).length;
  const fixed = report.findings.filter((f) => f.verification === 'verified_fixed').length;
  $('ckSummary').textContent = `${n('fail')} failing · ${n('needs_review')} need review · ${n('pass')} passing · ${n('not_evaluated') + n('unsupported')} not evaluated`
    + (fixed ? ` · ${fixed} verified fixed since the first check` : '') + ` · ${report.rules.length} rules. ${report.conformance}`;
  $('ckCount').textContent = `${shown.length} of ${report.findings.length}`;
  fill($('ckList'), ...shown.slice(0, 500).map((f) => el('button', {
    class: `ct-row${state.finding === f.id ? ' sel' : ''}`, type: 'button', onclick: () => pickFinding(f),
  },
    el('span', { class: `ct-pill ${f.verification === 'verified_fixed' ? 'fixed' : f.outcome}` }, f.verification === 'verified_fixed' ? 'fixed ✓' : f.outcome.replace('_', ' ')),
    el('span', { class: 'ct-text' }, f.title, el('small', {}, f.ruleId)),
    el('span', { class: 'ct-page' }, f.location.label))),
    shown.length > 500 && el('div', { class: 'ct-muted', style: 'padding:8px 10px' }, `${shown.length - 500} more; narrow the filters`),
    shown.length === 0 && el('div', { class: 'prep-detail-empty' }, 'No findings match the filters.'));
  const currentFinding = report.findings.find((f) => f.id === state.finding);
  if (currentFinding) renderFinding(currentFinding); else fill($('ckDetail'), el('div', { class: 'prep-detail-empty' }, 'Select a finding to see its evidence, where it is, and how it can be fixed.'));
}

function pickFinding(f) {
  set({ finding: f.id }, ['finding']);
  if (f.target) { select([f.target], 'finding'); viewer.reveal(f.target); }
  renderChecker();
}

function setPath(object, path, value) {
  const keys = path.split('.');
  let at = object;
  for (const k of keys.slice(0, -1)) at = at[k] ??= {};
  at[keys.at(-1)] = value;
}

function getPath(object, path) {
  return path.split('.').reduce((at, k) => at?.[k], object);
}

function renderFinding(f) {
  const detail = $('ckDetail');
  const fix = f.fix;
  const blocks = [
    el('h3', {}, f.title),
    el('div', { class: 'prep-metaline' }, `${f.ruleId} v${f.ruleVersion} · ${f.severity} · ${f.location.label}`),
    el('span', { class: `ct-pill ${f.outcome}` }, f.outcome.replace('_', ' ')), ' ',
    f.verification !== 'unverified' && el('span', { class: `ct-pill ${f.verification === 'verified_fixed' ? 'fixed' : 'fail'}` }, f.verification.replace('_', ' ')),
    f.requiresReview && el('span', { class: 'ct-pill needs_review', style: 'margin-left:4px' }, 'needs a person'),
    f.explanation && el('p', { style: 'margin:10px 0;font-size:13px;line-height:1.5' }, f.explanation),
    f.standards?.length > 0 && standardBadges(f.standards),
    f.evidence?.length > 0 && el('div', {}, el('h4', { class: 'ct-h' }, 'Evidence'), el('table', { class: 'prep-table' }, el('tbody', {}, ...f.evidence.map((e) => el('tr', {}, el('td', {}, el('code', {}, e.rule)), el('td', {}, clip(e.value, 200))))))),
    f.source && el('div', {}, el('h4', { class: 'ct-h' }, 'Native source'), kv([['Part', f.source.part], ['Native id', f.source.nativeId ? `${f.source.nativeIdKind} = ${f.source.nativeId}` : null], ['Locator', f.source.locator]])),
    el('h4', { class: 'ct-h' }, 'Fix'),
  ];
  if (f.outcome === 'pass' || f.verification === 'verified_fixed') {
    blocks.push(el('p', { class: 'ct-note' }, f.verification === 'verified_fixed' ? 'A fix was committed, the package was read again, and the rule no longer fails here.' : 'Nothing to fix.'));
  } else if (!fixableHere(f)) {
    blocks.push(el('div', { class: 'ct-notice' }, `${{ manual: 'No native writer here — fix it in the authoring application', blocked: 'A fix exists but is blocked', not_applicable: 'No fix applies' }[fix.fixability] ?? fix.fixability}${fix.note ? `: ${fix.note}` : '.'}`));
  } else {
    const preview = el('pre', { class: 'output', style: 'max-height:180px' });
    const out = el('div', { 'aria-live': 'polite' });
    fix.operations.forEach((template, index) => {
      const op = structuredClone(template);
      const inputs = (fix.inputs ?? []).filter((i) => getPath(op, i.path) !== undefined);
      const controls = inputs.map((i) => {
        const current = getPath(op, i.path);
        const control = i.input === 'multiline' ? el('textarea', {}, current ?? '')
          : i.input === 'level' ? el('select', {}, ...[1, 2, 3, 4, 5, 6, 7, 8, 9].map((l) => el('option', { value: l, selected: current === l }, `Heading ${l}`)))
            : el('input', { type: 'text', value: current ?? '' });
        control.addEventListener('input', () => { setPath(op, i.path, i.input === 'level' ? Number(control.value) : control.value); show(); });
        return el('label', {}, i.label, control);
      });
      const show = () => { preview.innerHTML = jsonHtml(op); };
      const button = el('button', { class: `btn small${index === 0 ? ' btn-primary' : ''}`, type: 'button' }, { set_decorative: 'Mark decorative', set_alt_text: 'Set description', make_list: 'Make it a native list', set_text_color: 'Use this colour' }[op.kind] ?? `Apply ${op.kind.replaceAll('_', ' ')}`);
      button.addEventListener('focus', show);
      button.addEventListener('click', busy(button, async () => {
        for (const i of inputs) {
          const v = getPath(op, i.path);
          if (typeof v === 'string' && !v.trim()) { toast(`${i.label} is empty`, true); return; }
        }
        const result = await commit([op], { label: f.title });
        fill(out, resultBox(result) ?? '');
      }));
      blocks.push(el('div', { class: 'ct-fix' }, ...controls, el('div', {}, button)));
      if (index === 0) show();
    });
    if (fix.note) blocks.push(el('div', { class: 'ct-notice' }, fix.note));
    if (fix.changesRendering) blocks.push(el('p', { class: 'ct-note', style: 'margin-top:6px' }, 'This fix can change how the document looks.'));
    blocks.push(el('h4', { class: 'ct-h' }, 'Operation preview'), preview, out);
  }
  fill(detail, ...blocks.filter(Boolean));
}

function renderRuleCoverage() {
  const report = state.report;
  if (!report) return;
  set({ finding: null }, []);
  fill($('ckDetail'), 
    el('h3', {}, `Rule coverage — ${report.profile}`),
    el('p', { class: 'ct-note', style: 'margin:6px 0 10px' }, report.conformance),
    el('table', { class: 'prep-table' },
      el('thead', {}, el('tr', {}, ...['Rule', 'WCAG 2.2', 'PDF/UA-1', 'Status', 'Pass', 'Fail', 'Review', 'Native fix', 'Not judged'].map((h) => el('th', {}, h)))),
      el('tbody', {}, ...report.rules.map((r) => el('tr', {},
        el('td', {}, r.title, el('br'), el('code', {}, r.ruleId)),
        el('td', {}, r.standards.filter((st) => !isPdfUa(st)).map((st) => `${st.clause} (${st.relation})`).join('; ') || '—'),
        el('td', {}, r.standards.filter(isPdfUa).map((st) => `${st.clause} (${st.relation})`).join('; ') || 'no counterpart'),
        el('td', {}, r.status.replaceAll('_', ' ')), el('td', {}, String(r.pass)), el('td', {}, String(r.fail)), el('td', {}, String(r.needsReview)),
        el('td', {}, r.fixOperations.length ? r.fixOperations.join(', ') : 'none'), el('td', {}, r.limitation ?? '—'))))));
}

function initChecker() {
  $('ckRun').addEventListener('click', busy($('ckRun'), async () => { $('ckBusy').hidden = false; try { await runCheck(); } finally { $('ckBusy').hidden = true; } }));
  for (const id of ['ckFilterOutcome', 'ckFilterRule', 'ckFilterStandard', 'ckFixable']) $(id).addEventListener('change', renderChecker);
  for (const id of ['ckUndo', 'edUndo']) $(id).addEventListener('click', busy($(id), undo));
  for (const id of ['ckRedo', 'edRedo']) $(id).addEventListener('click', busy($(id), redo));
  $('ckRules').addEventListener('click', renderRuleCoverage);
  $('ckDownload').addEventListener('click', () => download(`${state.doc.name}.a11y-report.json`, state.report));
}

// =====================================================================
// Edit Text
// =====================================================================

function ledgerList(withUndo) {
  const ledger = state.doc?.ledger ?? [];
  if (!ledger.length) return el('p', { class: 'ct-note' }, 'No changes yet. Revision 0 is the file as uploaded.');
  return el('ul', { class: 'ledger' }, ...ledger.map((entry) => el('li', { class: entry.state === 'undone' ? 'undone' : '' },
    el('span', { class: 'badge badge-dim' }, `rev ${entry.revision}`), el('span', { style: 'flex:1' }, clip(entry.label, 70), ' ', el('span', { class: 'ct-muted' }, entry.parts.join(', '))),
    entry.changesRendering && el('span', { class: 'at-badge heuristic' }, 'visual'),
    withUndo && entry.state === 'applied' && el('button', { class: 'btn small', type: 'button', title: 'Undo only this change. Refused when a later change touched the same target.', onclick: () => undoEntry(entry.seq).catch(() => {}) }, 'Undo this'))));
}

function renderEdit() {
  const n = firstSelected();
  const detail = $('edDetail');
  fill($('edLedger'), el('h3', {}, 'Revision history'), ledgerList(true));
  if (!n) { fill(detail, el('div', { class: 'prep-detail-empty' }, state.selection.note ?? 'Click a paragraph, a text shape or a cell in the document.')); return; }
  const cap = capability(n, 'set_text');
  const truncated = (n.textLength ?? 0) > (n.text?.length ?? 0);
  const area = el('textarea', { rows: '6', 'aria-label': 'Text' }, n.text ?? '');
  const head = [el('h3', {}, `${kindLabel(n)} `, el('span', { class: 'ct-muted' }, clip(nodeLabel(n), 60))), el('div', { class: 'prep-metaline' }, `${n.source.part} · ${n.id}`)];
  if (n.props?.formula != null) head.push(kv([['Formula', `=${n.props.formula}`], ['Cached result', n.props.cachedValue]]));
  if (!cap.supported || truncated) {
    area.disabled = true;
    fill(detail, ...head, area, el('div', { class: 'ct-notice' }, `Editing unavailable: ${truncated ? 'the text is longer than the snapshot holds' : cap.reason}`));
    return;
  }
  fill(detail, ...head, area,
    el('p', { class: 'ct-note', style: 'margin:6px 0' }, { docx: 'Only the changed characters are rewritten; every run keeps its formatting. Paragraph breaks and tabs cannot be added or removed here.', pptx: 'Only the changed characters are rewritten inside their run. Paragraph breaks cannot be added or removed here.', xlsx: 'The cell keeps its style. A text cell is stored as an inline string, so a shared string other cells use is not altered; formulas that read this cell are recalculated when the workbook is next opened.' }[state.doc.format]),
    applyButton('Apply edit', () => (area.value === n.text ? (toast('The text is unchanged'), null) : [{ kind: 'set_text', targetId: n.id, expected: { text: n.text ?? '' }, value: { text: area.value } }]), cap));
}

// =====================================================================
// JSON / Inspector
// =====================================================================

const contracts = [
  ['session', 'Session state', 'Revision, hashes and the change ledger', () => ({ ...state.doc })],
  ['snapshot', 'Document snapshot', 'Native nodes, source references, semantics, coverage', () => state.snapshot],
  ['selection', 'Selected nodes', 'The native targets of the current selection', () => ({ note: state.selection.note, geometry: state.selectionDetail ?? null, nodes: state.selection.ids.map((id) => node(id)) })],
  ['layout', 'Layout evidence', 'What the renderer drew in the current view', () => state.layoutEvidence],
  ['sourcemap', 'Source map', 'Each drawn fragment and the node it maps to', () => state.sourceMap],
  ['report', 'Checker report', 'Rules, coverage and findings', () => state.report],
  ['proposals', 'Auto tag proposals', 'Suggestions with evidence and provenance', () => state.proposals],
  ['changeset', 'Last change set', 'The operations last sent to the coordinator', () => state.lastChangeSet],
  ['result', 'Last patch result', 'Applied and rejected operations, verification', () => state.lastResult],
  ['import', 'Import a change set', 'Validate and apply remediation JSON', null],
];
let jsCurrent = 'session';

function renderJson() {
  fill($('jsList'), ...contracts.map(([id, title, hint], i) => el('button', { class: `prep-api${jsCurrent === id ? ' active' : ''}`, type: 'button', role: 'tab', 'aria-selected': jsCurrent === id ? 'true' : 'false', onclick: () => { jsCurrent = id; renderJson(); } },
    el('span', { class: 'num' }, String(i + 1)), el('span', {}, title, el('br'), el('small', { class: 'ct-muted' }, hint)))));
  const [id, title, hint, get] = contracts.find((c) => c[0] === jsCurrent);
  const detail = $('jsDetail');
  if (id === 'import') {
    const area = el('textarea', { class: 'prep-json', 'aria-label': 'Change set JSON', placeholder: '{"schemaVersion":1,"documentId":"…","baseRevision":0,"basePackageHash":"…","operations":[…]}' }, state.lastChangeSet ? JSON.stringify(state.lastChangeSet, null, 2) : '');
    const out = el('div', { 'aria-live': 'polite' });
    const button = el('button', { class: 'btn btn-primary', type: 'button' }, 'Validate and apply');
    button.addEventListener('click', busy(button, async () => {
      try {
        JSON.parse(area.value);
        const result = await commitChangeSet(area.value);
        fill(out, resultBox(result) ?? '', el('pre', { class: 'output', style: 'margin-top:8px', html: jsonHtml(result) }));
      } catch (e) {
        fill(out, el('div', { class: 'ct-error' }, `${e.code ?? 'Invalid JSON'}: ${e.message}`), e.detail && el('pre', { class: 'output', style: 'margin-top:8px', html: jsonHtml(e.detail) }));
      }
    }));
    fill(detail, el('h3', {}, title), el('p', { class: 'ct-note', style: 'margin:6px 0 10px' }, 'The coordinator checks the schema version, the document id, and that the base revision and package hash are the current ones before any operation runs. A change set made against an earlier revision is refused whole. The text box is prefilled with the last change set, which is now stale: applying it again shows the refusal.'), area, el('div', { class: 'btn-row', style: 'margin-top:10px' }, button), out);
    return;
  }
  const value = get();
  fill(detail, el('h3', {}, title), el('div', { class: 'prep-metaline' }, hint),
    value == null ? el('div', { class: 'prep-detail-empty' }, 'Nothing yet.') : el('div', {},
      el('div', { class: 'btn-row' },
        el('button', { class: 'btn small', type: 'button', onclick: () => download(`${state.doc.name}.${id}.json`, value) }, 'Download JSON'),
        el('button', { class: 'btn small', type: 'button', onclick: () => navigator.clipboard.writeText(JSON.stringify(value, null, 2)).then(() => toast('Copied')) }, 'Copy'),
        el('span', { class: 'ct-muted' }, `${JSON.stringify(value).length.toLocaleString()} characters`)),
      el('pre', { class: 'output', tabindex: '0', html: jsonHtml(value, 120000) })));
}

// =====================================================================
// Export
// =====================================================================

function exportName() {
  const d = state.doc;
  const dot = d.name.lastIndexOf('.');
  const base = dot > 0 ? d.name.slice(0, dot) : d.name;
  return `${base}${d.revision > 0 ? `.rev${d.revision}` : ''}.${d.format}`;
}

const MEDIA = { docx: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document', pptx: 'application/vnd.openxmlformats-officedocument.presentationml.presentation', xlsx: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet' };

function renderExport() {
  if (!state.doc) return;
  $('exDownload').textContent = `Download ${exportName()}`;
  fill($('exLedger'), el('h3', {}, 'What the export contains'),
    kv([['Format', `${state.doc.format.toUpperCase()} — the format that was uploaded`], ['Revision', String(state.doc.revision)], ['Package hash', state.doc.packageHash], ['Original hash', state.doc.originalPackageHash],
      ['Parts changed', state.lastResult?.committed ? `${state.lastResult.changedParts.length} changed, ${state.lastResult.unchangedParts} identical to the previous revision (last commit)` : null]]),
    el('h4', { class: 'ct-h' }, 'Changes'), ledgerList(false));
}

async function verifyExport() {
  const out = $('exVerifyOut');
  fill(out, el('div', { class: 'loading' }, el('span', { class: 'spinner' }), 'Reopening the exported bytes in a fresh session…'));
  const bytes = await currentBytes();
  const reopened = await engine('reopen', { bytes: bytes.slice().buffer });
  const st = JSON.parse(reopened.state);
  const snap = JSON.parse(reopened.snapshot);
  const check = JSON.parse(reopened.check);
  const same = st.packageHash === state.doc.packageHash;
  const byId = new Map(snap.nodes.map((n) => [n.id, n]));
  const targets = [...new Set(state.doc.ledger.filter((l) => l.state === 'applied').flatMap((l) => l.targets))];
  const open = (r) => r.findings.filter(openOutcome).length;
  fill(out, 
    el('h3', {}, 'Reopened export'),
    el('div', { class: same ? 'ct-ok' : 'ct-error' }, same ? 'The exported file, read from its bytes alone, has the same content hash as the session\'s current revision.' : 'The exported file does not hash to the session\'s current revision.'),
    kv([['Export size', `${bytes.length.toLocaleString()} bytes`], ['Hash of the reopened package', st.packageHash], ['Title', snap.metadata.title], ['Language', snap.metadata.defaultTextLanguage ?? snap.metadata.language],
      ['Open findings', `${open(check)} in the export${state.report ? `, ${open(state.report)} in the session` : ''}`]]),
    el('h4', { class: 'ct-h' }, 'Native properties of changed targets, as the export holds them'),
    targets.length ? el('table', { class: 'prep-table' }, el('thead', {}, el('tr', {}, el('th', {}, 'Target'), el('th', {}, 'Semantics in the exported file'))),
      el('tbody', {}, ...targets.map((id) => { const n = byId.get(id); return el('tr', {}, el('td', {}, n ? `${kindLabel(n)} ${clip(nodeLabel(n), 40)}` : id), el('td', {}, n ? el('code', {}, JSON.stringify({ ...n.semantics, ...(n.kind === 'cell' || n.kind === 'paragraph' ? { text: clip(n.text, 60) } : {}) })) : 'not present')); })))
      : el('p', { class: 'ct-note' }, 'No target-level changes have been applied; document-level properties are listed above.'),
    el('p', { class: 'ct-note', style: 'margin-top:10px' }, 'This confirms the package structure and the properties this engine reads. It was not opened in Microsoft Office and was not tested with a screen reader.'));
}

function initExport() {
  $('exDownload').addEventListener('click', busy($('exDownload'), async () => download(exportName(), new Blob([await currentBytes()], { type: MEDIA[state.doc.format] }))));
  $('exOriginal').addEventListener('click', busy($('exOriginal'), async () => download(state.doc.name, new Blob([await engine('originalBytes')], { type: MEDIA[state.doc.format] }))));
  $('exDiagnostics').addEventListener('click', () => download(`${state.doc.name}.diagnostics.json`, {
    schemaVersion: 1, session: state.doc, snapshot: state.snapshot, report: state.report, proposals: state.proposals,
    lastChangeSet: state.lastChangeSet, lastResult: state.lastResult, layoutEvidence: state.layoutEvidence, sourceMap: state.sourceMap,
  }));
  $('exVerify').addEventListener('click', busy($('exVerify'), () => verifyExport().catch((e) => { fill($('exVerifyOut'), el('div', { class: 'ct-error' }, e.message)); })));
}

// =====================================================================

export function initPanels() {
  initStructure();
  initAutoTag();
  initChecker();
  initExport();
  on((what) => {
    if (!state.doc) return;
    const has = (...keys) => keys.some((k) => what.includes(k));
    if (has('snapshot')) { renderTree(); renderStructureChips(); renderDocumentProps(); }
    if (has('selection')) {
      if (state.selection.source !== 'tree' && state.selection.ids.length) { state.selection.ids.forEach(expandTo); }
      renderTree();
      if (state.selection.source !== 'tree') $('stTree').querySelector('.vt-node.selected')?.scrollIntoView({ block: 'nearest' });
    }
    if (has('selection', 'snapshot')) { renderStructureDetail(); renderEdit(); }
    if (has('proposals', 'reviews', 'snapshot')) renderAutoTag();
    if (has('report', 'doc', 'snapshot')) renderChecker();
    if (has('view', 'search', 'snapshot')) renderReader();
    if (has('doc', 'lastResult', 'tab')) { renderExport(); renderEdit(); }
    if (state.tab === 'json' || has('tab')) renderJson();
  });
}
