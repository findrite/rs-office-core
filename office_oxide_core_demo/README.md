# office_oxide core demo

An Office accessibility workspace for DOCX, PPTX and XLSX that runs in the
browser. A document is rendered by BetterOffice, its native structure is read
by `office_oxide::a11y`, and every change is written back into the original
package as a typed native operation. Nothing is uploaded, nothing is converted
to PDF, and a save never rebuilds the file from JSON.

The page follows the layout of `rs_pdf_core_demo`: upload and document info on
the left, tabs on the right.

| Tab | What it does |
| --- | --- |
| Preview / Reader | BetterOffice rendering. Navigate, zoom, search, select, copy, and read the view aloud with the browser's voice. Read only: the revision and the bytes never change here. |
| Text | The current revision read by office_oxide's reader: plain text, Markdown, HTML (source or rendered in a sandboxed frame) and the intermediate representation, whole or one section, slide or sheet at a time. Copy or download. |
| Images | Every picture part stored in the package, with its size, where it is used and whether that use has alternative text. Download a picture or open it in the Explorer. |
| OOXML Explorer | The package part by part: content type, size, hash, relationships out and in, the XML re-indented or as written, pictures, and a hex view of binary parts. |
| Text Coordinate Extract | The layout fragments of the view on screen with their rectangles and the native node each maps to. Click a row to select the node; download the view as JSON. |
| Page Image | The page, slide or sheet on screen drawn by BetterOffice as a PNG, at 1×, 2× or 3×, in the browser. |
| Layout Detection | A document layout model run on that picture: titles, text, list items, tables, pictures. Each region is set against the native objects inside it; click one to select them. The regions become evidence in Auto tag. Needs the service in `ml/`. |
| OCR Detection | Text found and read in the rendered view or in one picture stored in the document. For a picture that contains text, the text can be written as its alternative text. Needs the service in `ml/`. |
| Conversion | A legacy `.doc`, `.xls` or `.ppt` is converted to `.docx`, `.xlsx` or `.pptx` on upload (`WasmDocument.convertTo`) and opened in every tab. This tab sets what was read from the original beside what a fresh read of the result finds, and says what the conversion does not carry over. |
| Structure / Tagging | Native structure tree, click or draw a box to resolve native targets, edit supported accessibility properties. |
| Auto tag | Suggestions from native evidence first, then styles, the regions Layout Detection found on this revision, and rules of thumb. Word: headings, table header rows, and lists typed by hand, which are written as native numbering (`make_list`). Review, then apply what has a native writer. |
| Accessibility Checker | One rule profile per format. Each rule and finding names its WCAG 2.2 success criterion and, where one exists, the PDF/UA-1 clause and Matterhorn checkpoint a PDF exported from the file depends on it for. Filter by outcome, rule or standard; source-linked highlights, fix previews, verification after each commit. No PDF is produced or checked. |
| Editor | BetterOffice's full editors (Word, Excel, PowerPoint) on the current revision, in a frame of their own. "Apply to document" saves from the editor and hands the file to the revision coordinator (`Session::adopt`), where it is validated, read back and checked, and can be undone. Edits made on an earlier revision are refused. |
| Edit Text | Constrained native text edits with undo and redo. |
| JSON / Inspector | Every contract: snapshot, layout evidence, source map, report, proposals, change sets, results. Import a change set. |
| Export | The updated file in its original format, diagnostic JSON, and a reopen-and-verify of the exported bytes. |

## Run it

The demo needs three things built: the office_oxide WASM package, the
BetterOffice browser packages, and the small static server.

### 1. Tools

```bash
# Rust: the default toolchain builds office_oxide (1.88 or newer).
rustup target add wasm32-unknown-unknown
cargo install wasm-pack --version 0.15.0 --locked

# BetterOffice needs bun, a Rust newer than 1.93 (its sources did not compile
# with 1.93.1; 1.98.1 was used here), and binaryen's wasm-opt on PATH.
brew install oven-sh/bun/bun            # or: curl -fsSL https://bun.sh/install | bash
rustup toolchain install 1.98.1 && rustup target add wasm32-unknown-unknown --toolchain 1.98.1
```

`wasm-opt`: Homebrew has no binaryen bottle for Intel macOS. Download the
release BetterOffice's CI pins (`version_132`) and check it against the
checksum in `betteroffice/.github/actions/wasm-toolchain/action.yml`:

```bash
curl -fsSL -o binaryen.tar.gz \
  https://github.com/WebAssembly/binaryen/releases/download/version_132/binaryen-version_132-x86_64-macos.tar.gz   # arm64-macos on Apple silicon
shasum -a 256 binaryen.tar.gz
mkdir -p ~/.cache/binaryen/version_132 && tar -xzf binaryen.tar.gz -C ~/.cache/binaryen/version_132 --strip-components=1
export PATH="$HOME/.cache/binaryen/version_132/bin:$PATH"
```

### 2. BetterOffice (once, and after pulling BetterOffice)

```bash
cd ../../betteroffice
export RUSTUP_TOOLCHAIN=1.98.1 PATH="$HOME/.cache/binaryen/version_132/bin:$PATH"
bun install --frozen-lockfile
bun run build:fonts
bun run --filter '@betteroffice/fonts-latin' build
bun run --filter '@betteroffice/fonts-intl' build
bun run --filter '@betteroffice/xlsx' build
bun run --filter '@betteroffice/pptx' build
bun run --filter '@betteroffice/docx' build      # five WASM modules; the slowest step
```

These write `packages/*/dist`, which is git-ignored in BetterOffice. Nothing
in the BetterOffice repository is modified.

### 2b. The Editor tab (once, and after pulling BetterOffice)

```bash
cd ../../betteroffice
bun run --filter '@betteroffice/docx-i18n' build && bun run --filter '@betteroffice/xlsx-i18n' build && bun run --filter '@betteroffice/pptx-i18n' build
bun run --filter '@betteroffice/docx-react' build && bun run --filter '@betteroffice/xlsx-react' build && bun run --filter '@betteroffice/pptx-react' build
cd ../rs-office-core/office_oxide_core_demo
./build-editor.sh          # bundles React and the three editors into static/editor/
```

`static/editor/` is built output. Without it the Editor tab says so and every
other tab works.

### 2c. Layout and OCR service (optional; for Layout Detection and OCR Detection)

`ml/` is a small service of its own, outside the office_oxide workspace,
because it depends on the `rs-pdf-core` repository beside this one (its
layout detector, OCR pipeline, models in `runtime/` and the ONNX Runtime
library in `runtime/onnxruntime/`).

```bash
cd ml
cargo run --release        # listens on 127.0.0.1:3101
cargo test --release       # its own tests
```

`RS_PDF_CORE_RUNTIME_DIR`, `ORT_DYLIB_PATH` and `OFFICE_OXIDE_ML_PORT`
override where it looks and listens; the demo server reaches it at
`OFFICE_OXIDE_ML_URL` (default `http://127.0.0.1:3101`). Its `Cargo.lock`
was started from rs-pdf-core's so that the ONNX Runtime binding is the
version rs-pdf-core is written against. When it is not running, the two tabs
say so and how to start it.

The two tabs send a picture of the rendered view, or one picture from the
document, to this service on this machine. Nothing else leaves the browser.

### 3. office_oxide WASM (after any change under `crates/rs_office_a11y` or `src/wasm.rs`)

```bash
cd ..                                            # the office_oxide repository root
wasm-pack build --target web --release \
  --out-dir office_oxide_core_demo/static/pkg --out-name office_oxide_a11y \
  --no-default-features --features wasm,a11y
```

### 4. Server

```bash
cargo run -p office_oxide_core_demo
open http://localhost:3100
```

| Variable | Default | Meaning |
| --- | --- | --- |
| `OFFICE_OXIDE_DEMO_PORT` | `3100` | Port to listen on (localhost only). |
| `BETTEROFFICE_DIR` | `../../betteroffice` | Where the built BetterOffice checkout is. |

The server only serves files: the page, `static/pkg`, and
`/npm/@betteroffice/<package>/{dist,assets}`. `GET /api/status` says which
packages are built. Stop it with `pkill -f office-oxide-core-demo`.

## The native half

The same engine without a browser:

```bash
cargo run --features a11y --example a11y -- summary  file.docx
cargo run --features a11y --example a11y -- snapshot file.pptx > snapshot.json
cargo run --features a11y --example a11y -- check    file.xlsx > report.json
cargo run --features a11y --example a11y -- propose  file.docx > proposals.json
cargo run --features a11y --example a11y -- apply    file.docx changes.json out.docx > result.json
```

`changes.json` is a change set, or a bare list of operations, which is wrapped
for the current revision. `apply` writes the patched package, reopens it and
prints both content hashes.

## Checks

```bash
cargo test --features a11y --test a11y           # mapping, patching, preservation, revision rules
cargo test --features a11y --lib a11y            # XML editor, contrast, references, sheet names
node office_oxide_core_demo/browser-check.mjs --shots /tmp/office-shots    # needs the server running
```

`browser-check.mjs` drives the page in headless Chrome through Playwright
(taken from BetterOffice's `node_modules`) and prints, for each format, what it
observed: load and render, read-only interactions, click and box selection,
auto tag, a checker fix with read-back verification, undo and redo, refusal of
a stale change set, a text edit, and reopening the export.

## How the page is put together

| File | Role |
| --- | --- |
| `static/engine-worker.js` | The office_oxide session in a Web Worker: the one authoritative package and revision. |
| `static/core.js` | Shared state, the engine client, `commit` / `undo` / `redo`. |
| `static/viewer.js` | Canvas, overlay and text layer; selection; source mapping per view; pixel comparison across revisions. |
| `static/render/{docx,pptx,xlsx}.js` | BetterOffice adapters: layout, paint, fragments with renderer identities. Only the open format's module is loaded. |
| `static/panels.js` | The tab panels. |
| `src/main.rs` | The static server. |

BetterOffice lays out and paints on the main thread; its worker sessions are
marked experimental upstream and are not used. Parsing, checking, mapping and
patching run in the worker.

Fonts come from the BetterOffice font packs served by this demo. The network
fallback the fonts package would use in a browser is switched off, so a face
no installed pack holds is reported in the sidebar instead of being fetched.

## Limits

See `../docs/a11y/ARCHITECTURE.md` for the capability matrix and for what is
not supported. In short: the checks are a subset of what makes a document
accessible and are not a conformance claim; nothing here was opened in
Microsoft Office or tested with a screen reader.
