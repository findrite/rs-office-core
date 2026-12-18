// BetterOffice adapter for SpreadsheetML: one sheet per view, scrolled as a grid.
//
// A sheet is not paginated. The viewer's scroll position selects a viewport;
// BetterOffice lays that viewport out, with frozen panes pinned and hidden
// rows and columns left out, and everything this adapter reports is local to
// it: CSS pixels, origin at the viewport's top-left. A cell's identity is its
// sheet, row and column, taken from the grid metadata of the same layout that
// was painted — never from the text of the cell. Drawing objects are placed
// from their native anchors on that grid, so their rectangles are exact to
// the cell boundaries and ignore the offsets inside the anchor cells.

let modulePromise = null;
async function load() {
  modulePromise ??= (async () => {
    const m = await import('@betteroffice/xlsx');
    await m.initWasm();
    return m;
  })();
  return modulePromise;
}

export function a1(row, col) {
  let s = '';
  for (let n = col + 1; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s;
  return `${s}${row + 1}`;
}

export function parseA1(ref) {
  const m = /^\$?([A-Za-z]{1,3})\$?(\d+)/.exec(ref ?? '');
  if (!m) return null;
  let col = 0;
  for (const ch of m[1].toUpperCase()) col = col * 26 + ch.charCodeAt(0) - 64;
  return { row: Number(m[2]) - 1, col: col - 1 };
}

const rectOf = (r) => (r ? [r.x, r.y, r.w ?? r.width, r.h ?? r.height] : null);

function cellText(cell) {
  if (cell == null) return '';
  if (typeof cell !== 'object') return String(cell);
  const v = cell.display ?? cell.text ?? cell.formatted ?? cell.value ?? cell.input ?? '';
  return v == null ? '' : String(typeof v === 'object' ? (v.text ?? v.value ?? '') : v);
}

export async function open(bytes, { onProgress, anchors, nativeText } = {}) {
  onProgress?.('Loading the Excel renderer');
  const m = await load();
  const book = m.openWorkbook(bytes);
  const info = book.sheetInfo();
  const names = info.sheetNames;
  const last = new Map();
  const images = new Map();

  const resolveImage = (assetId) => {
    if (!images.has(assetId)) {
      images.set(assetId, null);
      try {
        createImageBitmap(new Blob([book.mediaBytes(assetId)])).then((bitmap) => { images.set(assetId, bitmap); api.onAsset?.(); }).catch(() => {});
      } catch { /* no bytes for the asset */ }
    }
    return images.get(assetId);
  };

  const visible = (grid, vp) => {
    const first = m.cellAtPoint(grid, 1e9, 1e9);
    const corner = (x, y) => m.cellAtPoint(grid, x, y);
    // Find the visible window by probing just inside the viewport's corners.
    let tl = null, br = null;
    for (let d = 2; d < 400 && !tl; d += 12) tl = corner(d + 60, d + 30);
    for (let d = 2; d < 400 && !br; d += 12) br = corner(vp.width - d, vp.height - d);
    return tl && br ? { r1: 0, c1: 0, r2: br.row, c2: br.col, first: tl, probe: first } : null;
  };

  const api = {
    format: 'xlsx',
    unit: 'Sheet',
    units: 'Sheets',
    count: names.length,
    label: (i) => names[i],
    renderer: 'BetterOffice xlsx (grid display list → Canvas 2D)',
    fonts: new Map(),
    scrolling: true,
    a1,
    contentSize(index) {
      book.setActiveSheet(index);
      const s = book.sheetInfo();
      // The engine's content size ends at the last cell; drawings can reach further.
      let width = s.contentWidth, height = s.contentHeight;
      for (const anchor of anchors?.(index) ?? []) {
        try {
          const r = rectOf(book.cellRect(index, anchor.cells[3], anchor.cells[2]));
          width = Math.max(width, r[0] + r[2]);
          height = Math.max(height, r[1] + r[3]);
        } catch { /* an anchor outside the sheet */ }
      }
      return { width: width + 120, height: height + 120 };
    },
    async renderViewport(index, canvas, zoom, vp) {
      book.setActiveSheet(index);
      const dl = book.displayList(vp);
      const dpr = window.devicePixelRatio || 1;
      canvas.width = Math.round(vp.width * zoom * dpr);
      canvas.height = Math.round(vp.height * zoom * dpr);
      const ctx = canvas.getContext('2d');
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.fillStyle = '#ffffff';
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      m.paintDisplayList(ctx, dl, dpr * zoom, { x: 0, y: 0 }, { resolveImage });
      last.set(index, { dl, vp });
      api.onAsset = () => { m.paintDisplayList(ctx, dl, dpr * zoom, { x: 0, y: 0 }, { resolveImage }); };
      return { dl, vp };
    },
    /** Cells with content in the viewport, and the drawing objects anchored in it. */
    fragments(index, drawn) {
      const { dl, vp } = drawn ?? last.get(index) ?? {};
      const out = [];
      let complete = true;
      const grid = dl?.grid;
      if (!grid) return { fragments: out, geometryComplete: false, context: { kind: 'sheet', index } };
      const window_ = visible(grid, vp);
      if (window_) {
        const range = `A1:${a1(Math.min(window_.r2 + 1, 1048575), Math.min(window_.c2 + 1, 16383))}`;
        let rows = [];
        try { rows = book.rangeCells(index, range); } catch { complete = false; }
        let merges = [];
        try { merges = book.mergedRanges(index, range) ?? []; } catch { /* no merges reported */ }
        const mergeAt = new Map();
        for (const mr of merges) {
          const r1 = mr.startRow ?? mr.top ?? mr.row1 ?? mr.r1 ?? mr.start?.row, c1 = mr.startCol ?? mr.left ?? mr.col1 ?? mr.c1 ?? mr.start?.col;
          const r2 = mr.endRow ?? mr.bottom ?? mr.row2 ?? mr.r2 ?? mr.end?.row, c2 = mr.endCol ?? mr.right ?? mr.col2 ?? mr.c2 ?? mr.end?.col;
          if ([r1, c1, r2, c2].every(Number.isFinite)) mergeAt.set(`${r1}:${c1}`, { r1, c1, r2, c2 });
        }
        rows.forEach((cells, r) => (cells ?? []).forEach((cell, c) => {
          // A formula cell shows its result, which the layout does not hand
          // back as text; the native cached value stands in for it.
          const text = cell?.isFormula ? (nativeText?.(index, a1(r, c)) ?? '') : cellText(cell);
          if (!text && !cell?.isFormula) return;
          const merge = mergeAt.get(`${r}:${c}`);
          let rect = rectOf(m.cellRect(grid, r, c));
          if (merge && rect) {
            const end = rectOf(m.cellRect(grid, merge.r2, merge.c2));
            if (end) rect = [rect[0], rect[1], end[0] + end[2] - rect[0], end[1] + end[3] - rect[1]];
          }
          if (!rect || rect[2] <= 0 || rect[3] <= 0) return;
          out.push({ key: { type: 'cell', sheet: index, row: r, col: c }, rects: [rect], text, lines: [{ rect, text }] });
        }));
      } else {
        complete = false;
      }
      const charted = new Set();
      for (const chart of dl.charts ?? []) {
        const at = /#(\d+)$/.exec(chart.id ?? '');
        const rect = rectOf(chart.rect);
        if (!at || !rect) continue;
        charted.add(Number(at[1]));
        out.push({ key: { type: 'drawing', sheet: index, anchorIndex: Number(at[1]) }, rects: [rect], text: chart.label ?? '' });
      }
      for (const anchor of anchors?.(index) ?? []) {
        if (charted.has(anchor.anchorIndex)) continue;
        const [fc, fr, tc, tr] = anchor.cells;
        const from = rectOf(m.cellRect(grid, fr, fc));
        const to = rectOf(m.cellRect(grid, tr, tc));
        if (!from && !to) continue;
        if (!from || !to) { complete = false; continue; }
        out.push({ key: { type: 'drawing', sheet: index, anchorIndex: anchor.anchorIndex }, rects: [[from[0], from[1], Math.max(4, to[0] - from[0]), Math.max(4, to[1] - from[1])]], text: '' });
      }
      return { fragments: out, geometryComplete: complete, context: { kind: 'sheet', index, viewport: vp, frozenRows: grid.frozenRows ?? grid.frozen_rows ?? 0, frozenCols: grid.frozenCols ?? grid.frozen_cols ?? 0 } };
    },
    keyAt(index, p) {
      const grid = last.get(index)?.dl?.grid;
      const cell = grid ? m.cellAtPoint(grid, p.x, p.y) : null;
      return cell ? { type: 'cell', sheet: index, row: cell.row, col: cell.col } : null;
    },
    describeKey: (key) => `${names[key.sheet]}!${a1(key.row, key.col)}`,
    describeRect(index, rect) {
      const grid = last.get(index)?.dl?.grid;
      if (!grid) return null;
      const a = m.cellAtPoint(grid, rect[0] + 1, rect[1] + 1), b = m.cellAtPoint(grid, rect[0] + rect[2] - 1, rect[1] + rect[3] - 1);
      return a && b ? `range ${a1(a.row, a.col)}:${a1(b.row, b.col)}` : null;
    },
    locate(n) {
      const sheet = n.context?.sheet;
      if (sheet == null) return null;
      const at = n.context.anchorCells ? { row: n.context.anchorCells[1], col: n.context.anchorCells[0] } : parseA1(n.kind === 'sheet' ? null : n.context.range);
      if (!at) return { index: sheet };
      try {
        const r = rectOf(book.cellRect(sheet, at.row, at.col));
        return { index: sheet, scroll: { x: Math.max(0, r[0] - 160), y: Math.max(0, r[1] - 120) } };
      } catch {
        return { index: sheet };
      }
    },
    table(index) {
      const frags = api.fragments(index).fragments.filter((f) => f.key.type === 'cell');
      const rows = [...new Set(frags.map((f) => f.key.row))].sort((x, y) => x - y);
      const cols = [...new Set(frags.map((f) => f.key.col))].sort((x, y) => x - y);
      const at = new Map(frags.map((f) => [`${f.key.row}:${f.key.col}`, f.text]));
      return { name: names[index], columns: cols.map((c) => a1(0, c).replace(/\d+$/, '')), rows: rows.map((r) => ({ label: String(r + 1), cells: cols.map((c) => at.get(`${r}:${c}`) ?? '') })) };
    },
    text(index) {
      const t = api.table(index);
      return t.rows.map((r) => r.cells.join('\t')).join('\n');
    },
    dispose() {
      try { book.dispose(); } catch { /* already gone */ }
      for (const bitmap of images.values()) bitmap?.close?.();
    },
  };
  return api;
}
