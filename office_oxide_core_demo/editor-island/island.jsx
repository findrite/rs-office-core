// The BetterOffice editors, mounted for the demo's Editor tab.
//
// This file is bundled with React and the three React editor packages into
// static/editor/island.js (see build-editor.sh). The engines themselves
// (@betteroffice/docx, xlsx, pptx and the font packs) are not bundled: they
// load their own workers and WebAssembly by URL, so the page's import map
// points at their built files instead.
//
// The page that hosts this (static/editor.html) runs in a frame of its own,
// so the editors' styles and keyboard handling stay out of the demo page.
// The demo talks to it through `window.officeEditor`.

import { createElement, StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { DocxEditor } from '@betteroffice/docx-react';
import '@betteroffice/docx-react/styles.css';
import { XlsxEditor } from '@betteroffice/xlsx-react';
import { PptxEditor } from '@betteroffice/pptx-react';

const EDITORS = { docx: DocxEditor, xlsx: XlsxEditor, pptx: PptxEditor };

let root = null;
let api = null;
let generation = 0;

function close() {
  generation += 1;
  api = null;
  if (root) { root.unmount(); root = null; }
}

/**
 * Open `bytes` of `format` in its editor. `onReady` is called once the
 * editor can be saved, `onChange` after each committed edit, `onError` with
 * anything the editor reports. `fonts` are font faces as bytes, which the
 * slide editor needs for text layout.
 */
function open({ format, bytes, name, fonts, onReady, onChange, onError }) {
  const Editor = EDITORS[format];
  if (!Editor) throw new Error(`no editor for ${format}`);
  close();
  const mine = generation;
  const host = document.getElementById('editor-root');
  root = createRoot(host);
  const common = {
    onReady: (editorApi) => { if (mine === generation) { api = editorApi; onReady?.(); } },
    onDocumentChange: () => { if (mine === generation) onChange?.(); },
    onError: (error) => { if (mine === generation) onError?.(error); },
    // Saving belongs to the demo: its button takes the bytes into the
    // document's revision history. The editor's own save (toolbar, Ctrl+S)
    // is turned into that, and never downloads a file on its own.
    onSaveRequest: () => { window.parent?.postMessage({ type: 'office-editor-save-request' }, window.location.origin); return false; },
    downloadOnSave: false,
  };
  const props = format === 'docx'
    ? { ...common, documentBuffer: bytes, documentName: name, mode: 'editing' }
    : format === 'pptx'
      // The slide editor lays text out with the faces it is given and has none of its own.
      ? { ...common, file: bytes, fileName: name, fonts: fonts ?? [] }
      : { ...common, file: bytes, fileName: name };
  root.render(createElement(StrictMode, null, createElement('div', { className: 'editor-fill' }, createElement(Editor, props))));
}

/** The document as the editor would save it now. */
async function save() {
  if (!api) throw new Error('the editor is still opening the document');
  const bytes = await api.save();
  if (!bytes) throw new Error('the editor returned no file');
  return bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
}

window.officeEditor = { open, save, close, formats: Object.keys(EDITORS) };
window.parent?.postMessage({ type: 'office-editor-loaded' }, window.location.origin);
