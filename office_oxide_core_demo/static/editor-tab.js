// The Editor tab: BetterOffice's full editors in a frame of their own.
//
// The frame is handed the bytes of the current revision. Nothing typed in it
// reaches the document until "Apply to document": the editor then saves, and
// the saved file goes to the revision coordinator as the next revision, where
// it is validated, read back and checked like any other change, and can be
// undone. An edit made on an earlier revision is refused there, so this tab
// reloads the editor whenever the revision changes elsewhere.

import { $, el, fill, state, on, currentBytes, adoptBytes, undo, redo } from './core.js';
import * as viewer from './viewer.js';

const tab = {
  frame: null, ready: null, markReady: null,
  key: null,          // revision the editor holds: `${documentId}@${revision}`
  base: null,         // {revision, packageHash} of that revision
  opened: false,      // the editor reported it can be saved
  dirty: false, busy: false, token: 0, available: true,
};

const revisionKey = () => (state.doc ? `${state.doc.documentId}@${state.doc.revision}` : null);

function status(text, tone = '') {
  const s = $('edxStatus');
  s.textContent = text;
  s.className = tone === 'error' ? 'ct-error' : tone === 'ok' ? 'ct-ok' : 'ct-muted';
}

function paint() {
  const stale = tab.key && tab.key !== revisionKey();
  $('edxApply').disabled = !tab.opened || !tab.dirty || tab.busy || !!stale;
  $('edxReload').disabled = tab.busy || !state.doc;
  // Stepping the revision reloads the editor, so it waits until the edits
  // in it are applied or given up.
  for (const [id, can] of [['edxUndo', state.doc?.canUndo], ['edxRedo', state.doc?.canRedo]]) {
    $(id).disabled = tab.busy || !can || tab.dirty;
    $(id).title = tab.dirty ? 'Apply the edits in the editor, or reload, first' : '';
  }
  $('edxStale').hidden = !stale;
  if (stale) $('edxStaleText').textContent = `The document is now at revision ${state.doc.revision}; the editor still shows revision ${tab.base.revision} with edits that were not applied. They cannot be applied on top of the newer revision.`;
}

function frame() {
  if (tab.frame) return tab.ready;
  tab.ready = new Promise((resolve) => { tab.markReady = resolve; });
  tab.frame = el('iframe', { class: 'edx-frame', title: 'Document editor', src: 'editor.html' });
  fill($('edxHost'), tab.frame);
  return tab.ready;
}

window.addEventListener('message', (event) => {
  if (event.origin !== window.location.origin || event.source !== tab.frame?.contentWindow) return;
  if (event.data?.type === 'office-editor-loaded') tab.markReady?.();
  if (event.data?.type === 'office-editor-save-request') apply();
});

async function load() {
  if (!state.doc || !tab.available) return;
  const token = ++tab.token;
  const key = revisionKey();
  tab.opened = false; tab.dirty = false; tab.key = key;
  tab.base = { revision: state.doc.revision, packageHash: state.doc.packageHash };
  status(`Opening revision ${state.doc.revision} in the editor…`);
  paint();
  try {
    const [bytes] = await Promise.all([currentBytes(), frame()]);
    if (token !== tab.token) return;
    const inner = tab.frame.contentWindow;
    // The array is made in the frame's own realm: the editors test what
    // they are given with `instanceof`.
    const copy = new inner.Uint8Array(bytes.length);
    copy.set(bytes);
    // The slide editor is given the faces the viewer laid the deck out with.
    const fonts = (viewer.current().renderer?.faces ?? []).map((face) => {
      const data = new inner.Uint8Array(face.bytes.length);
      data.set(face.bytes);
      return { family: face.family, bold: face.bold, italic: face.italic, bytes: data };
    });
    inner.officeEditor.open({
      format: state.doc.format, bytes: copy, name: state.doc.name, fonts,
      onReady: () => { if (token !== tab.token) return; tab.opened = true; status(`Revision ${tab.base.revision} is open. Edits stay in the editor until you apply them.`); paint(); },
      onChange: () => { if (token !== tab.token) return; if (!tab.dirty) { tab.dirty = true; status('Edits not applied to the document yet.'); paint(); } },
      onError: (error) => { if (token === tab.token) status(`The editor reported: ${error?.message ?? error}`, 'error'); },
    });
  } catch (e) {
    if (token !== tab.token) return;
    console.error(e);
    status(`The editor could not open the document: ${e.message}`, 'error');
  }
}

async function apply() {
  if (!tab.opened || tab.busy || tab.key !== revisionKey()) return;
  tab.busy = true;
  status('Saving from the editor and validating the result…');
  paint();
  try {
    const saved = await tab.frame.contentWindow.officeEditor.save();
    const bytes = new Uint8Array(saved.length);
    bytes.set(saved);
    const result = await adoptBytes(bytes, tab.base, 'Editor save');
    if (result.committed) {
      // The editor already shows what was just committed.
      tab.key = revisionKey();
      tab.base = { revision: state.doc.revision, packageHash: state.doc.packageHash };
      tab.dirty = false;
      status(`Applied as revision ${result.revision}: ${result.changedParts.length} part(s) changed, ${result.unchangedParts} left as they were. The checker has run again on it.`, 'ok');
    } else {
      tab.dirty = false;
      status(result.operations[0]?.reason ?? 'Nothing changed.');
    }
  } catch (e) {
    console.error(e);
    status(`${e.code ?? 'Not applied'}: ${e.message}`, 'error');
  } finally {
    tab.busy = false;
    paint();
  }
}

async function step(fn) {
  if (tab.busy || tab.dirty) return;
  tab.busy = true; paint();
  try { await fn(); } catch { /* core.js has shown why */ } finally { tab.busy = false; }
  await load();
}

function sync() {
  if (state.tab !== 'editor' || !state.doc) return;
  if (!tab.available) return;
  if (tab.key === revisionKey()) return paint();
  // Another tab moved the document on. Unapplied edits are kept on screen
  // with a notice; without any, the editor just follows.
  if (tab.dirty && tab.key && tab.key.split('@')[0] === state.doc.documentId) return paint();
  load();
}

export function initEditorTab(available) {
  tab.available = available;
  if (!available) {
    $('edxApply').disabled = true; $('edxReload').disabled = true;
    fill($('edxHost'), el('div', { class: 'ct-error' }, 'The editor is not built. Build the BetterOffice React packages and run office_oxide_core_demo/build-editor.sh, then restart the server; see the README.'));
    return;
  }
  $('edxApply').addEventListener('click', apply);
  $('edxReload').addEventListener('click', () => { if (!tab.busy) load(); });
  $('edxStaleReload').addEventListener('click', () => load());
  $('edxUndo').addEventListener('click', () => step(undo));
  $('edxRedo').addEventListener('click', () => step(redo));
  on((what) => { if (what.includes('tab') || what.includes('doc')) sync(); });
}

// For the browser check script.
window.officeEditorTab = tab;
