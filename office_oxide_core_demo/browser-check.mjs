// Drives the demo in headless Chrome and prints what it observed, per format:
// load and render, read-only interactions, selection and source mapping, a
// checker fix with read-back verification, undo and redo, rejection of a
// stale change set, a constrained text edit, and reopening the export.
//
//   node browser-check.mjs [--url http://localhost:3100] [--shots <dir>] [docx pptx xlsx]
//
// Needs the demo server running and Playwright, which BetterOffice's
// workspace already installs: set BETTEROFFICE_DIR if it is not ../../betteroffice.

import { createRequire } from 'node:module';
import { mkdirSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const bo = process.env.BETTEROFFICE_DIR ?? resolve(here, '../../betteroffice');
const { chromium } = createRequire(resolve(bo, 'package.json'))('playwright-core');

const args = process.argv.slice(2);
const flag = (name, fallback) => { const i = args.indexOf(name); return i >= 0 ? args.splice(i, 2)[1] : fallback; };
const url = flag('--url', 'http://localhost:3100');
const shots = flag('--shots', null);
const formats = args.length ? args : ['docx', 'pptx', 'xlsx'];
const samples = { docx: 'betteroffice-demo.docx', pptx: 'betteroffice-demo.pptx', xlsx: 'showcase.xlsx' };
if (shots) mkdirSync(shots, { recursive: true });

const browser = await chromium.launch({ channel: 'chrome', headless: true });
const results = {};
let failed = false;

for (const format of formats) {
  const page = await browser.newPage({ viewport: { width: 1600, height: 1000 }, deviceScaleFactor: 1 });
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => { if (m.type() === 'error') errors.push(m.text()); });
  const r = (results[format] = {});
  const shot = async (name) => { if (shots) await page.screenshot({ path: resolve(shots, `${format}-${name}.png`) }); };
  const tab = async (name) => { await page.click(`.tab[data-tab="${name}"]`); await page.waitForTimeout(600); };
  const settled = async () => { await page.waitForFunction(() => document.getElementById('loadStatus').hidden, null, { timeout: 120000 }); await page.waitForTimeout(700); };
  const doc = () => page.evaluate(() => ({ revision: window.officeDemo.state.doc.revision, hash: window.officeDemo.state.doc.packageHash }));
  try {
    await page.goto(url);
    await page.click(`#sampleButtons button:has-text("${samples[format]}")`);
    await page.waitForSelector('.frag', { timeout: 180000 });
    await settled();
    const failure = await page.evaluate(() => (document.getElementById('loadError').hidden ? null : document.getElementById('loadError').textContent));
    if (failure) throw new Error(failure);

    // 1. Load and render.
    r.load = await page.evaluate(() => {
      const s = window.officeDemo.state;
      const canvas = document.querySelector('.viewer canvas');
      const px = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
      let ink = 0;
      for (let i = 0; i < px.length; i += 16) if (px[i] < 245 || px[i + 1] < 245 || px[i + 2] < 245) ink += 1;
      return { format: s.doc.format, units: s.doc.units, nodes: s.snapshot.nodes.length, fragments: s.sourceMap?.fragments.length, mapped: s.sourceMap?.mapped, ambiguous: s.sourceMap?.ambiguous, unmapped: s.sourceMap?.unmapped, canvas: [canvas.width, canvas.height], inkedSamples: ink, fonts: s.doc.fonts };
    });
    await shot('1-preview');

    // 2. Read only: navigate, zoom, search, copy. Revision and bytes must not move.
    const before = await doc();
    await page.click('.viewer button[aria-label="Zoom in"]');
    await page.click('.viewer button[aria-label="Next"]');
    await page.waitForTimeout(900);
    await page.click('.viewer button[aria-label="Previous"]');
    await page.waitForTimeout(900);
    const word = await page.evaluate(() => (window.officeDemo.viewer.viewText().match(/[A-Za-z]{5,}/) ?? ['a'])[0]);
    await page.fill('#vwSearch', word);
    await page.click('.viewer button[aria-label="Find"]');
    await page.waitForTimeout(900);
    r.readOnly = {
      searched: word,
      matches: await page.textContent('.viewer .ct-toolbar span[aria-live] >> nth=1').catch(() => null),
      viewTextLength: await page.evaluate(() => window.officeDemo.viewer.viewText().length),
      textLayerSpans: await page.locator('.frag span').count(),
      readerBlocks: await page.locator('#readerText p, #readerText h3, #readerText h4, #readerText h5, #readerText td').count(),
      unchanged: JSON.stringify(await doc()) === JSON.stringify(before),
    };
    await page.click('.viewer button[aria-label="Zoom out"]');

    // 3. Tagging: click an object, then draw a box; both resolve to native targets.
    await tab('structure');
    const target = await page.evaluate(() => {
      const frags = [...document.querySelectorAll('.frag')].filter((f) => f.dataset.node);
      const f = frags[Math.min(2, frags.length - 1)];
      f.scrollIntoView({ block: 'center', inline: 'center' });
      const b = f.getBoundingClientRect();
      return { x: b.left + b.width / 2, y: b.top + b.height / 2, node: f.dataset.node };
    });
    await page.mouse.click(target.x, target.y);
    await page.waitForTimeout(500);
    r.clickSelect = await page.evaluate(() => ({ ids: window.officeDemo.state.selection.ids, detail: document.querySelector('#stDetail .prep-metaline')?.textContent, hasSource: document.getElementById('stDetail').textContent.includes('Package part'), treeSelected: document.querySelectorAll('#stTree .vt-node.selected').length }));
    r.clickSelect.sameAsFragment = r.clickSelect.ids[0] === target.node;
    await page.evaluate(() => { const s = document.querySelector('.viewer-stage'); s.scrollTop = 0; s.scrollLeft = 0; s.scrollIntoView({ block: 'start' }); });
    const box = await page.locator('.viewer-layer').boundingBox();
    const view = page.viewportSize();
    await page.mouse.move(box.x + 4, box.y + 4);
    await page.mouse.down();
    await page.mouse.move(Math.min(box.x + box.width * 0.75, view.width - 10), Math.min(box.y + box.height * 0.6, view.height - 10), { steps: 6 });
    await page.mouse.up();
    await page.waitForTimeout(500);
    r.rectSelect = await page.evaluate(() => ({ targets: window.officeDemo.state.selection.ids.length, note: window.officeDemo.state.selection.note, geometry: window.officeDemo.state.selectionDetail?.rect?.map((v) => Math.round(v)) }));
    await shot('2-structure');

    // 3b. Auto tag: analyze, and note what is native, what is suggested and what has no native writer.
    await tab('autotag');
    await page.click('#atAnalyze');
    await page.waitForFunction(() => window.officeDemo.state.proposals, null, { timeout: 30000 });
    r.autoTag = await page.evaluate(() => {
      const p = window.officeDemo.state.proposals.proposals;
      const by = (f) => p.filter(f).length;
      return { proposals: p.length, native: by((x) => x.provenance === 'native'), suggested: by((x) => x.provenance !== 'native'), writable: by((x) => x.operations?.length > 0), noNativeWriter: by((x) => !x.persistence.supported), shownRows: document.querySelectorAll('#atList .at-row').length };
    });

    // 4. Checker: apply the first fix that can be written here, and read it back.
    await tab('checker');
    r.checker = { summary: (await page.textContent('#ckSummary')).split(' · ').slice(0, 4).join(' · ') };
    await page.check('#ckFixable');
    await page.waitForTimeout(300);
    const prefer = { docx: 'no header row', pptx: 'no alternative text', xlsx: 'no alternative text' }[format];
    const rows = page.locator('#ckList .ct-row');
    const count = await rows.count();
    let pick = 0;
    for (let i = 0; i < count; i++) if ((await rows.nth(i).textContent()).includes(prefer)) { pick = i; break; }
    r.checker.finding = (await rows.nth(pick).textContent()).replace(/\s+/g, ' ').trim();
    await rows.nth(pick).click();
    await page.waitForTimeout(700);
    r.checker.targetHighlighted = await page.locator('.frag.selected').count();
    for (const input of await page.locator('#ckDetail .ct-fix >> nth=0').locator('textarea, input[type=text]').all()) await input.fill(`Checked ${format} value`);
    const rev = await doc();
    await page.locator('#ckDetail .ct-fix >> nth=0').locator('button').click();
    await page.waitForFunction((n) => window.officeDemo.state.doc.revision > n, rev.revision, { timeout: 60000 });
    await page.waitForTimeout(1500);
    r.checker.applied = await page.evaluate(() => {
      const s = window.officeDemo.state;
      const res = s.lastResult;
      return {
        revision: s.doc.revision, committed: res.committed,
        operations: res.operations.map((o) => ({ kind: o.kind, status: o.status, verified: o.verified, observed: o.observed })),
        changedParts: res.changedParts, unchangedParts: res.unchangedParts,
        renderNote: s.renderNote,
        verifiedFixed: s.report.findings.filter((f) => f.verification === 'verified_fixed').length,
        mappedAfter: s.sourceMap?.mapped,
      };
    });
    await shot('3-checker-fixed');

    // 5. Undo and redo through the coordinator.
    await page.click('#ckUndo');
    await page.waitForFunction((n) => window.officeDemo.state.doc.revision > n, r.checker.applied.revision, { timeout: 60000 });
    await page.waitForTimeout(800);
    const undone = await doc();
    await page.click('#ckRedo');
    await page.waitForFunction((n) => window.officeDemo.state.doc.revision > n, undone.revision, { timeout: 60000 });
    await page.waitForTimeout(800);
    const redone = await doc();
    r.undoRedo = { undoRestoredOriginalHash: undone.hash === rev.hash, redoChangedItAgain: redone.hash !== rev.hash, revisions: [rev.revision, r.checker.applied.revision, undone.revision, redone.revision] };

    // 6. A change set made against an earlier revision is refused whole.
    await tab('json');
    await page.click('#jsList .prep-api:has-text("Import")');
    await page.click('#jsDetail .btn-primary');
    await page.waitForSelector('#jsDetail .ct-error', { timeout: 20000 });
    r.staleChangeSet = { refused: (await page.textContent('#jsDetail .ct-error')).slice(0, 150), revisionUnmoved: (await doc()).revision === redone.revision };

    // 7. Editing: a constrained native text edit, and a target that refuses one.
    await tab('edit');
    const editable = await page.evaluate((format) => {
      const s = window.officeDemo.state;
      const can = (n) => n.capabilities?.some((c) => c.kind === 'set_text' && c.supported) && n.text && n.text.trim().length > 3 && (n.textLength ?? 0) === n.text.length;
      const cannot = (n) => n.capabilities?.some((c) => c.kind === 'set_text' && !c.supported);
      const pick = s.snapshot.nodes.find((n) => can(n) && (format !== 'xlsx' || n.props?.cellType !== 'n'));
      const blocked = s.snapshot.nodes.find(cannot);
      return { id: pick?.id, text: pick?.text, blockedId: blocked?.id, blockedReason: blocked?.capabilities.find((c) => c.kind === 'set_text').reason };
    }, format);
    r.edit = { target: editable.id, before: editable.text?.slice(0, 60) };
    if (editable.blockedId) {
      await page.evaluate((id) => window.officeDemo.select([id], 'test'), editable.blockedId);
      await page.waitForTimeout(500);
      r.edit.refusal = { target: editable.blockedId, shown: (await page.textContent('#edDetail .ct-notice').catch(() => null))?.slice(0, 160), reason: editable.blockedReason };
    }
    if (editable.id) {
      await page.evaluate((id) => window.officeDemo.select([id], 'test'), editable.id);
      await page.waitForTimeout(500);
      const now = await doc();
      const edited = `${editable.text.slice(0, Math.max(1, editable.text.length - 2))} (edited)`;
      await page.fill('#edDetail textarea', edited);
      await page.click('#edDetail .btn-primary');
      await page.waitForFunction((n) => window.officeDemo.state.doc.revision > n, now.revision, { timeout: 60000 });
      await page.waitForTimeout(1500);
      r.edit.result = await page.evaluate((id) => {
        const s = window.officeDemo.state;
        return { operations: s.lastResult.operations.map((o) => ({ kind: o.kind, status: o.status, verified: o.verified, reason: o.reason })), textNow: s.nodes.get(id)?.text?.slice(0, 70), changedParts: s.lastResult.changedParts, renderNote: s.renderNote };
      }, editable.id);
      await shot('4-edited');
    }

    // 8. Export: reopen the exported bytes in a fresh session.
    await tab('export');
    await page.click('#exVerify');
    await page.waitForSelector('#exVerifyOut .ct-ok, #exVerifyOut .ct-error', { timeout: 60000 });
    r.exportReopen = {
      hashMatches: (await page.locator('#exVerifyOut .ct-ok').count()) === 1,
      rows: await page.locator('#exVerifyOut tbody tr').count(),
      firstRow: (await page.locator('#exVerifyOut tbody tr >> nth=0').textContent().catch(() => ''))?.replace(/\s+/g, ' ').slice(0, 220),
      exportName: await page.textContent('#exDownload'),
    };
    await shot('5-export');
    r.pageErrors = errors;
  } catch (e) {
    failed = true;
    r.error = e.message;
    r.pageErrors = errors;
    await shot('error').catch(() => {});
  }
  await page.close();
}

await browser.close();
console.log(JSON.stringify(results, null, 2));
process.exit(failed ? 1 : 0);
