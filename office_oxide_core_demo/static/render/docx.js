// BetterOffice adapter for WordprocessingML: one laid-out page per view.
//
// Pagination is BetterOffice's: the document is measured with real font
// metrics and broken into pages by its layout engine, never inferred from
// the XML. Geometry is CSS pixels at 96 per inch, origin at the page's
// top-left.
//
// Identity: every glyph cluster the layout places carries the session key of
// its paragraph (`blockKey`), its line, and its position in the document.
// `paragraphIdentities()` ties each session key to the package part the
// paragraph came from and its ordinal among that part's `w:p` elements. That
// pair — part and ordinal — is what goes to the source mapper, so two
// paragraphs with the same text, or a header repeated on every page, each
// resolve to their own native paragraph. A paragraph that continues on the
// next page yields a fragment on each page with the same identity.
//
// Text offsets are UTF-16 code units within the paragraph. The layout's
// document positions count one unit for the paragraph's opening, so an
// offset is `docStart - paragraphStart - 1`. A fragment's unit of geometry
// is the shaped cluster: a ligature or a combining sequence is one cluster
// with one advance and is never split.

let modules = null;
async function load() {
  modules ??= (async () => {
    const [yrs, editor, layout, render, utils] = await Promise.all([
      import('@betteroffice/docx/yrs'), import('@betteroffice/docx/editor'), import('@betteroffice/docx/layout'),
      import('@betteroffice/docx/layout/render'), import('@betteroffice/docx/utils'),
    ]);
    try { (await import('@betteroffice/fonts')).configureFontCdn?.({ baseUrl: false }); } catch { /* fonts package without a CDN switch */ }
    return { yrs, editor, layout, render, utils };
  })();
  return modules;
}

const kindOf = (p) => p.kind ?? p.type;

export async function open(bytes, { onProgress } = {}) {
  onProgress?.('Loading the Word renderer');
  const { yrs, editor, layout, render, utils } = await load();
  const session = await yrs.createYrsSession();
  let display;
  const fontNotes = new Map();
  try {
    session.openDocx(bytes, true, { mediaTokens: true });
    try { session.rebuildMediaSources?.(); } catch { /* no media to index */ }
    const document = session.materializeDocx();
    if (!document) throw new Error('BetterOffice could not build a document model from the file');
    onProgress?.('Loading fonts');
    const provider = await layout.resolveCompleteFontProvider({});
    const measure = layout.createRustMeasureSource({ engine: session, bundled: provider, baseLatinStandIn: true });
    measure.setCompat(document.package.settings?.compatibilityFlags);
    measure.setEmbeddedFaces(await utils.extractEmbeddedFontFaces(document), []);
    const renderEnv = editor.documentRenderEnv(document);
    const request = editor.buildResidentRegionLayoutRequest(document, 0, renderEnv);
    const requirements = JSON.parse(session.layoutFontRequirementsJson(JSON.stringify(request)));
    await measure.prepareFontRequirements(requirements);
    const measurement = measure.measurementConfigForRequirements(requirements);
    if (!measurement) throw new Error('the fonts this document is laid out with could not be loaded from the installed font packs');
    for (const need of requirements) {
      let note = 'measured with a bundled face';
      try {
        const face = provider.resolveFamily?.(need.family, need.bold, need.italic) ?? provider.resolve?.(need.family, need.bold, need.italic);
        const name = face?.family ?? face?.name;
        if (name && name.toLowerCase() !== need.family.toLowerCase()) note = `measured and drawn with ${name}`;
        else if (!face) note = 'the font provider names no bundled face for it; BetterOffice measures it with its fallback face';
      } catch { /* the provider does not expose the choice */ }
      fontNotes.set(need.family, note);
    }
    onProgress?.('Laying out pages');
    editor.computeLayout({ document, pageGap: 0, session, renderEnv, measurement });
    display = render.openPagedDisplay(session, measurement.fontChains);
  } catch (e) {
    try { session.destroy(); } catch { /* the failure above is the one to report */ }
    throw e;
  }

  // Session key -> where the paragraph is in the package.
  const identity = new Map();
  for (const p of session.paragraphIdentities().paragraphs) {
    if (p.session?.paraId && p.source) identity.set(p.session.paraId, { part: p.source.partUri.replace(/^\//, ''), ordinal: p.source.paragraphOrdinal });
  }

  const pages = new Map();
  const pageOf = (i) => {
    if (!pages.has(i)) pages.set(i, display.page(i));
    return pages.get(i);
  };
  const regions = (page) => [
    ['body', page.primitives],
    ['header', page.header?.primitives, page.header],
    ['footer', page.footer?.primitives, page.footer],
    ...(page.noteAreas ?? []).map((a) => ['note', a.primitives, a]),
  ].filter((r) => r[1]?.length);

  // Where each paragraph starts in document positions, and which page it is first on.
  const base = new Map();
  const firstPage = new Map();
  const scanLimit = Math.min(display.pageCount, 400);
  for (let i = 0; i < scanLimit; i++) {
    for (const [, primitives] of regions(pageOf(i))) {
      for (const p of primitives) {
        const key = p.paraId ?? p.blockKey;
        if (!key || !identity.has(key) || p.fragmentDocStart == null) continue;
        if (!base.has(key) || p.fragmentDocStart < base.get(key)) base.set(key, p.fragmentDocStart);
        const where = identity.get(key);
        const id = `${where.part}#${where.ordinal}`;
        if (!firstPage.has(id)) firstPage.set(id, i);
      }
    }
  }

  const glyphCache = new render.GlyphCache({ provider: (fontId, glyphId) => session.outlineGlyphJson(fontId, glyphId) });
  let fallbacks = 0;
  const unavailable = new Set();
  const resolveImage = render.createCanvasImageResolver?.({ media: (token) => session.mediaSource(token), onUnavailable: (id) => unavailable.add(id) });

  function pageFragments(index) {
    const page = pageOf(index);
    const byPara = new Map();
    const images = [];
    let complete = true;
    for (const [region, primitives, area] of regions(page)) {
      const dy = region === 'body' ? 0 : 0;
      for (const p of primitives) {
        const kind = kindOf(p);
        const key = p.paraId ?? p.blockKey;
        if (kind === 'image' || kind === 'shape') {
          images.push({ p, key, region });
          continue;
        }
        if (kind !== 'glyphRun' && kind !== 'text') continue;
        if (!key || !identity.has(key)) { if ((p.text ?? '').trim()) complete = false; continue; }
        const groupKey = `${region}:${area?.rId ?? ''}:${key}`;
        let g = byPara.get(groupKey);
        if (!g) { g = { key, lines: new Map(), region }; byPara.set(groupKey, g); }
        const lineKey = p.lineIndex ?? Math.round((p.glyphs?.[0]?.y ?? p.baselineY ?? 0));
        let line = g.lines.get(lineKey);
        if (!line) { line = { x1: Infinity, x2: -Infinity, top: Infinity, bottom: -Infinity, pieces: [] }; g.lines.set(lineKey, line); }
        const size = p.size ?? 12;
        if (p.glyphs?.length) {
          for (const glyph of p.glyphs) {
            line.x1 = Math.min(line.x1, glyph.x);
            line.x2 = Math.max(line.x2, glyph.x + (glyph.advance ?? 0));
            line.top = Math.min(line.top, glyph.y - size * 0.82 + dy);
            line.bottom = Math.max(line.bottom, glyph.y + size * 0.24 + dy);
          }
        } else if (Number.isFinite(p.x)) {
          line.x1 = Math.min(line.x1, p.x);
          line.x2 = Math.max(line.x2, p.x + (p.width ?? 0));
          line.top = Math.min(line.top, (p.baselineY ?? p.y ?? 0) - size * 0.82);
          line.bottom = Math.max(line.bottom, (p.baselineY ?? p.y ?? 0) + size * 0.24);
        }
        line.pieces.push({ start: p.docStart ?? 0, end: p.docEnd ?? 0, text: p.text ?? '', order: p.logicalOrder ?? 0 });
      }
    }
    const fragments = [];
    for (const g of byPara.values()) {
      const where = identity.get(g.key);
      const start = (base.get(g.key) ?? 0) + 1;
      const lines = [...g.lines.entries()].sort((a, b) => a[1].top - b[1].top).map(([, line]) => {
        line.pieces.sort((a, b) => a.start - b.start);
        return {
          rect: [line.x1, line.top, Math.max(1, line.x2 - line.x1), Math.max(1, line.bottom - line.top)],
          text: line.pieces.map((piece) => piece.text).join(''),
          start: Math.max(0, line.pieces[0].start - start),
          end: Math.max(0, line.pieces.at(-1).end - start),
        };
      }).filter((line) => Number.isFinite(line.rect[0]));
      if (!lines.length) continue;
      fragments.push({
        key: { type: 'paragraph', part: where.part, ordinal: where.ordinal, ...(g.region !== 'body' ? { region: g.region } : {}) },
        rects: lines.map((l) => l.rect), lines, text: lines.map((l) => l.text).join(''),
      });
    }
    // Drawings: the paragraph they are anchored in, and their order within it.
    const perPara = new Map();
    images.sort((a, b) => (a.p.docStart ?? 0) - (b.p.docStart ?? 0));
    for (const { p, key } of images) {
      const where = key ? identity.get(key) : null;
      const rect = [p.x, p.y, p.w ?? p.width, p.h ?? p.height];
      if (!rect.every(Number.isFinite)) { complete = false; continue; }
      if (!where) { fragments.push({ key: { type: 'drawing-unidentified' }, rects: [rect], text: p.altText ?? '' }); continue; }
      const id = `${where.part}#${where.ordinal}`;
      const n = perPara.get(id) ?? 0;
      perPara.set(id, n + 1);
      fragments.push({ key: { type: 'image', part: where.part, paragraphOrdinal: where.ordinal, index: n }, rects: [rect], text: '' });
    }
    return { fragments, geometryComplete: complete, context: { kind: 'page', index } };
  }

  return {
    format: 'docx',
    unit: 'Page',
    units: 'Pages',
    count: display.pageCount,
    label: (i) => `Page ${i + 1}`,
    renderer: 'BetterOffice docx (paginated layout → display list → Canvas 2D glyph outlines)',
    fonts: fontNotes,
    locate(n) {
      const ordinal = n.context?.paragraphOrdinal;
      if (ordinal == null) return n.kind === 'story' && n.context?.story === 'body' ? 0 : null;
      return firstPage.get(`${n.source.part}#${ordinal}`) ?? null;
    },
    size(index) {
      const page = pageOf(index);
      return { width: page.width, height: page.height };
    },
    async render(index, canvas, zoom) {
      const page = pageOf(index);
      const dpr = window.devicePixelRatio || 1;
      const ctx = canvas.getContext('2d');
      render.sizeCanvasForPage(canvas, ctx, page, dpr, zoom);
      ctx.save();
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.fillStyle = page.background ?? '#ffffff';
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      ctx.restore();
      const paint = () => render.drawDisplayPage(ctx, page, {
        glyphCache, resolveImage,
        onGlyphFallback: () => { fallbacks += 1; },
        onPictureUnavailable: (id) => unavailable.add(id),
      });
      const done = paint();
      if (done?.then) await done;
      if (fallbacks) fontNotes.set('Glyph outlines', `${fallbacks} glyph(s) had no outline in the face they were measured with and were drawn with a browser font`);
      return { width: page.width, height: page.height };
    },
    fragments: pageFragments,
    text(index) {
      return pageFragments(index).fragments.filter((f) => f.text).map((f) => f.text).join('\n');
    },
    dispose() {
      try { session.destroy(); } catch { /* already gone */ }
    },
  };
}
