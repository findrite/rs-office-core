// Font loading for the BetterOffice renderers, kept local and explicit.
//
// Faces come from the font packs served by this demo. The CDN fallback the
// fonts package would use in a browser is switched off, so a face that no
// installed pack holds is reported as missing instead of being fetched from
// the network. A missing face means the renderer measures and draws with a
// substitute, which can move line breaks; the viewer says so.

let fontsModule = null;
const loaded = new Map();

export async function fonts() {
  if (!fontsModule) {
    fontsModule = await import('@betteroffice/fonts');
    try { fontsModule.configureFontCdn?.({ baseUrl: false }); } catch { /* older builds have no CDN switch */ }
  }
  return fontsModule;
}

/** Bytes of the bundled face that stands in for a family, or null when no pack has one. */
export async function faceBytes(family, bold, italic) {
  const key = `${family}|${bold ? 1 : 0}|${italic ? 1 : 0}`;
  if (loaded.has(key)) return loaded.get(key);
  const f = await fonts();
  const promise = (async () => {
    const face = f.resolveBundledFamilyFace?.(family, bold, italic) ?? f.resolveMetricCompatFace?.(family, bold, italic) ?? f.resolveLastResortFace?.(family, bold, italic);
    if (!face) return null;
    try {
      const bytes = await f.loadBundledFontBytes(face);
      return { bytes: bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes), face };
    } catch (e) {
      console.warn(`font ${family} could not be loaded`, e);
      return null;
    }
  })();
  loaded.set(key, promise);
  return promise;
}

export function faceName(face) {
  return face?.family ?? face?.name ?? face?.file ?? 'bundled face';
}
