// BetterOffice adapter for PresentationML: one slide per view.
//
// Geometry comes from BetterOffice's slide display list: CSS pixels, origin
// at the slide's top-left. Each primitive carries the shape's `p:cNvPr` id
// (`objectId`) and its place in the shape tree (`shapeId`, whose tail is the
// dotted child path); those two are the identity handed to the source
// mapper. Text offsets are UTF-16 code units within the shape's story.

import { faceBytes, faceName } from './fonts.js';

let modulePromise = null;
async function load() {
  modulePromise ??= (async () => {
    const m = await import('@betteroffice/pptx');
    await m.initWasm();
    return m;
  })();
  return modulePromise;
}

const pathOf = (shapeId) => {
  const m = /:shape:([\d.]+)$/.exec(shapeId ?? '');
  return m ? m[1] : null;
};

function walk(primitives, visit) {
  for (const p of primitives ?? []) {
    visit(p);
    if (p.primitives) walk(p.primitives, visit);
  }
}

export async function open(bytes, { onProgress } = {}) {
  onProgress?.('Loading the PowerPoint renderer');
  const m = await load();
  let deck = m.openPresentation(bytes);
  const count = deck.snapshot().slides.length;
  const fontNotes = new Map();
  const images = new Map();

  // Lay every slide out once to learn which faces it asks for, load the
  // bundled stand-ins, then open again with them so text is measured with
  // real glyph metrics.
  onProgress?.('Loading fonts');
  const wanted = new Map();
  for (let i = 0; i < count; i++) {
    walk(deck.layoutSlide(i).primitives, (p) => {
      for (const para of p.paragraphs ?? []) for (const run of para.runs ?? []) {
        wanted.set(`${run.fontFamily}|${run.bold ? 1 : 0}|${run.italic ? 1 : 0}`, { family: run.fontFamily, bold: !!run.bold, italic: !!run.italic });
      }
    });
  }
  const faces = [];
  for (const want of wanted.values()) {
    const got = await faceBytes(want.family, want.bold, want.italic);
    if (got) {
      faces.push({ family: want.family, bold: want.bold, italic: want.italic, bytes: got.bytes });
      const used = faceName(got.face);
      fontNotes.set(want.family, used && used !== want.family ? `drawn with ${used}` : 'bundled');
    } else {
      fontNotes.set(want.family, 'missing: drawn with a browser font, so line breaks may differ');
    }
  }
  if (faces.length) {
    deck.dispose();
    deck = m.openPresentation(bytes, { fonts: faces });
  }

  const lists = new Map();
  const list = (index) => {
    if (!lists.has(index)) lists.set(index, deck.layoutSlide(index));
    return lists.get(index);
  };

  const resolveImage = async (assetId) => {
    if (images.has(assetId)) return images.get(assetId);
    const promise = (async () => {
      try {
        const data = deck.mediaBytes(assetId);
        return await createImageBitmap(new Blob([data]));
      } catch {
        return null;
      }
    })();
    images.set(assetId, promise);
    return promise;
  };

  return {
    format: 'pptx',
    unit: 'Slide',
    units: 'Slides',
    count,
    label: (i) => `Slide ${i + 1}`,
    renderer: 'BetterOffice pptx (slide display list → Canvas 2D)',
    fonts: fontNotes,
    // The faces this deck was laid out with, for the editor to lay it out the same way.
    faces,
    locate: (n) => (n.context?.slide ?? null),
    text(index) {
      return this.fragments(index).fragments.filter((f) => f.text).map((f) => f.text).join('\n\n');
    },
    size(index) {
      const l = list(index);
      return { width: l.width, height: l.height };
    },
    async render(index, canvas, zoom) {
      const l = list(index);
      const dpr = window.devicePixelRatio || 1;
      m.sizeCanvasForSlide(canvas, l, dpr, zoom);
      const ctx = canvas.getContext('2d');
      ctx.save();
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.fillStyle = '#ffffff';
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      ctx.restore();
      await m.paintSlide(ctx, l, dpr, zoom, { resolveImage });
      return { width: l.width, height: l.height };
    },
    /** One fragment per shape: its rectangle, its text and the lines the text was laid out in. */
    fragments(index) {
      const l = list(index);
      const byShape = new Map();
      walk(l.primitives, (p) => {
        if (p.objectId == null || !Number.isFinite(p.x)) return;
        const path = pathOf(p.shapeId);
        const id = p.shapeId ?? `object:${p.objectId}`;
        let f = byShape.get(id);
        if (!f) {
          f = { key: { type: 'shape', slide: index, objectId: p.objectId, ...(path ? { path } : {}) }, rects: [], text: '', lines: [], rotationDeg: p.transform?.rotationDeg || undefined, kind: p.kind };
          byShape.set(id, f);
        }
        if (f.rects.length === 0 || p.kind !== 'textBox') f.rects.push([p.x, p.y, p.w, p.h]);
        if (p.kind === 'textBox') {
          f.kind = 'textBox';
          f.text = (p.paragraphs ?? []).map((para) => (para.runs ?? []).map((r) => r.text).join('')).join('\n');
          for (const line of p.lines ?? []) {
            f.lines.push({ rect: [p.x + line.x, p.y + line.y, line.width, line.height], start: line.start, end: line.end, text: (line.runs ?? []).map((r) => r.text).join('') });
          }
        }
      });
      return { fragments: [...byShape.values()], geometryComplete: true, context: { kind: 'slide', index } };
    },
    dispose() {
      try { deck.dispose(); } catch { /* already gone */ }
      for (const p of images.values()) p.then((bitmap) => bitmap?.close?.());
    },
  };
}
