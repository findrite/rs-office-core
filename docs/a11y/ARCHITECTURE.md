# Office accessibility workflow: architecture and capabilities

This describes what `office_oxide::a11y` and `office_oxide_core_demo` do, where
each piece lives, and what is not supported. Paths are relative to the
repository root unless they start with `betteroffice/`.

The engine is its own crate, `crates/rs_office_a11y`; `office_oxide` re-exports
it as `office_oxide::a11y` under the feature `a11y`. Two more bindings stand
beside the one in `src/wasm.rs`:

| Crate | Surface |
| --- | --- |
| `crates/rs_office_a11y_wasm` | `checkHost` for what a live editor reports, `OfficeSession` for one package; built and pinned by `scripts/build-a11y-wasm.sh` |
| `crates/rs_office_a11y_napi` | The same for Node and Electron, with a document handle, off the JavaScript thread |

Besides what is described below, the engine has `host` (rules over a live
editor's structure), `style` (where each property of a node comes from),
`geometry` (frames, overlaps, drawing order), `inspect` (parts, relationships,
package difference) and package `Limits`. Build commands are in the
[README](../../README.md#accessibility-engine).

## Flow

```
original package ─► office_oxide Package (entries as read)        BetterOffice (same bytes)
                         │                                              │
                         ├─ extract ─► DocumentSnapshot                 ├─ layout ─► display list ─► canvas
                         │                    ▲                         └─ fragments with renderer identity
                         │                    └──── source map ◄──────────────┘
                         ├─ check   ─► CheckReport        (one profile per format)
                         ├─ autotag ─► ProposalSet        (suggestions)
                         └─ patch   ◄─ ChangeSet          (typed operations)
                               │
                               └─► staged package ─► validate ─► commit ─► new revision
                                        │                                      │
                                        └─ rejected: nothing changes           └─► re-extract, verify, re-render
```

There is no PDF step and no server step. A save writes the original entries
back with only the patched parts replaced.

## Who owns what

| Component | Where | Responsibility |
| --- | --- | --- |
| Package | `crates/rs_office_a11y/src/package.rs` `Package` | ZIP entries in their original order with their original bytes; content types and relationships read on demand; `add_part` edits `[Content_Types].xml` and the relationships part in place. |
| XML editor | `crates/rs_office_a11y/src/xml.rs` `XmlDoc`, `XmlEdit` | Namespace-aware index over the source text; edits are splices against byte positions, so everything an edit does not name is written back unchanged. |
| Extraction | `crates/rs_office_a11y/src/extract/{docx,pptx,xlsx}.rs` | Native nodes, source references, native semantics, resolved properties, coverage gaps. |
| Contracts | `crates/rs_office_a11y/src/model.rs` | Versioned JSON types (`SCHEMA_VERSION = 1`). |
| Checker | `crates/rs_office_a11y/src/check/{mod,docx,pptx,xlsx,contrast}.rs` | Rule profiles `docx-a11y/1`, `pptx-a11y/1`, `xlsx-a11y/1`. |
| Auto tag | `crates/rs_office_a11y/src/autotag.rs` | Proposals with evidence, provenance and native operations. |
| Source mapper | `crates/rs_office_a11y/src/sourcemap.rs` `map` | Renderer fragment identity → native node, for one revision. |
| Patcher | `crates/rs_office_a11y/src/patch/{mod,docx,pptx,xlsx}.rs` | One operation → edits on a staged package, with a record of how to undo each. |
| Revision coordinator | `crates/rs_office_a11y/src/session.rs` `Session` | The one current package and revision; admission checks, transactions, validation, verification, undo/redo, ledger. |
| WASM binding | `src/wasm.rs` `WasmA11ySession` | JSON in, JSON out. |
| Layout adapters | `office_oxide_core_demo/static/render/*.js` | BetterOffice layout, paint and fragments. |
| Demo | `office_oxide_core_demo/static/*.js` | The interface. |

BetterOffice never holds an editable copy. It is given the bytes of each new
revision and asked to lay them out again (`viewer.js` `reload`). Its own
editors and save paths are not used; if they were to be, their output would
have to enter `Session` as bytes of a new revision and be re-validated there.

## Capability matrix

Status: **existing** (in the library before this work), **extended** (added
here), **unsupported**. "Native" means exercised by `cargo test`; "browser"
means exercised in Chrome by `browser-check.mjs`.

### office_oxide

| Capability | Status | Where | Native | Browser |
| --- | --- | --- | --- | --- |
| OPC read | existing | `src/core/opc.rs` `OpcReader` | yes | yes |
| Read-modify-write package | existing, not used for this | `src/core/editable.rs` `EditablePackage` re-serialises every `.rels` part and `[Content_Types].xml` and re-sorts entries | — | — |
| Package that keeps entries as read | extended | `crates/rs_office_a11y/src/package.rs` | yes | yes |
| Namespace-aware splice editing | extended | `crates/rs_office_a11y/src/xml.rs` | yes | yes |
| Source identity on nodes | extended | `SourceRef` in `crates/rs_office_a11y/src/model.rs` | yes | yes |
| DOCX paragraphs, runs, style inheritance, outline levels, numbering, tables, drawings, hyperlinks, languages, headers, footers, notes | existing parsers; read again with identity | `crates/rs_office_a11y/src/extract/docx.rs` | yes | yes |
| DOCX `wp:docPr` id, name, title, decorative mark; `w:lang`; `w:tblDescription` | extended (the existing parser drops them) | same | yes | yes |
| PPTX slides, shape tree with groups, placeholders, tables, pictures, notes, inherited placeholder frames | extended | `crates/rs_office_a11y/src/extract/pptx.rs` | yes | yes |
| XLSX sheets, cells, formulas and cached values, shared strings, cell colours, tables, merges, panes, hidden rows and columns, hyperlinks, drawings, names | extended | `crates/rs_office_a11y/src/extract/xlsx.rs` | yes | yes |
| Checker | extended | `crates/rs_office_a11y/src/check/` | yes | yes |
| Typed native patching | extended | `crates/rs_office_a11y/src/patch/` | yes | yes |
| Text replace and set-cell | existing, not used | `src/edit.rs` (string search, no target identity) | — | — |
| Recreate a document from IR | existing, not used | `src/create.rs` drops whatever the IR does not model | — | — |
| WASM | existing binding, extended | `src/wasm.rs` | — | yes |

### BetterOffice (used as built; not modified)

| Capability | Where | Used for |
| --- | --- | --- |
| DOCX paginated layout and display list | `betteroffice/crates/docx-layout`, `packages/docx` `openPagedDisplay` | Pages, glyph clusters with `blockKey`, `lineIndex`, `docStart`/`docEnd`. |
| DOCX source identity | `YrsSession.paragraphIdentities()` → `{partUri, paragraphOrdinal}` | Session key → part and `w:p` ordinal. |
| DOCX paint | `drawDisplayPage`, `GlyphCache` | Canvas, glyph outlines from the measured faces. |
| PPTX display list | `betteroffice/crates/pptx-render`, `PresentationHandle.layoutSlide` | Primitives with `objectId` (`p:cNvPr/@id`) and `shapeId` (shape-tree path); text lines with UTF-16 ranges. |
| XLSX display list | `betteroffice/crates/xlsx-render`, `WorkbookHandle.displayList(viewport)` | Grid metadata for a viewport, `cellAtPoint`, `cellRect`, chart regions with `drawing part#anchor index`. |
| Fonts | `betteroffice/packages/fonts*` | Bundled packs served locally; CDN fallback switched off. |

Gaps in what BetterOffice exposes, and what the adapters do about them:

| Gap | Handling |
| --- | --- |
| DOCX display primitives carry no part or XML ordinal | Joined through `paragraphIdentities()`. |
| DOCX image primitives carry no `docPr` id | Identified by anchor paragraph and order within it; the mapper reports "ambiguous" if a paragraph has several drawings and no order is given. Seen working in the browser on one document with one inline picture; floating pictures and several pictures in one paragraph were tested natively only. |
| PPTX groups are flattened in the display list | The snapshot keeps the group as a node; children map by `objectId`. |
| XLSX text and image commands carry no cell or anchor | Cells come from the grid of the same layout; pictures are placed from native anchors on that grid, exact to cell boundaries only. |
| PPTX font substitutions are not reported by the layout call | The adapter lists the faces it loaded and the ones no pack had. |

## Source identity and mapping

A node's `SourceRef` has the package part, a native id when the file carries
one that is unique in the part (`w14:paraId`, `wp:docPr/@id`, `p:cNvPr/@id`,
`xdr:cNvPr/@id`, a cell reference), a structural locator, and a fingerprint.
A native id used by several objects is recorded but not used as identity
(`nativeIdUnique: false`). A locator is valid for the revision it was read
from and is never stored across revisions; a patch resolves the target again
inside the staged package (`Staged::locate`), and refuses a locator-only
target in a part that an earlier operation of the same change set reordered.

The mapper matches on identity only. Text is used to confirm a paragraph
match and to refuse one whose text disagrees; it never selects a target. A
layout made for another revision or package hash maps to nothing (`stale`).

Geometry is CSS pixels at zoom 1 with the origin at the top-left of the page,
slide, or sheet viewport. Text offsets are UTF-16 code units in the target's
own text. Zoom and device pixel ratio are applied by the viewer when drawing;
scroll selects the sheet viewport that is laid out and does not enter the
geometry. A paragraph on several lines or pages has one rectangle per line and
one fragment per page.

Rectangle selection takes an object when the box covers half of it, and for
text reports the lines covered as a UTF-16 range. The unit is the laid-out
line, so no cluster is split. The native target is always the whole paragraph,
shape or cell: a partial selection is reported and normalised, not turned into
a split.

## Contracts

All in `crates/rs_office_a11y/src/model.rs`, camelCase on the wire, each with `schemaVersion`.
Examples from real documents are in `docs/a11y/examples/`.

| Contract | Type | Example |
| --- | --- | --- |
| Document snapshot | `DocumentSnapshot` | `document-snapshot.pptx.json` |
| Layout evidence | `LayoutEvidence` | `layout-evidence.pptx.json` |
| Source map | `SourceMap` | `source-map.pptx.json` |
| Proposals | `ProposalSet` | `proposal-set.docx.json` |
| Findings | `CheckReport` | `check-report.pptx.json` |
| Change set | `ChangeSet` | `change-set.pptx.json` |
| Patch result | `PatchResult` | `patch-result.pptx.json` |

Extracted semantics (`Node.semantics`), suggestions (`Proposal`), requested
changes (`Operation`) and verified state (`OperationResult.observed`,
`Finding.verification`) are separate types and are never merged. Errors are
`{code, message, detail}` with the codes in `crates/rs_office_a11y/src/error.rs`.

## Operations

| Operation | DOCX | PPTX | XLSX |
| --- | --- | --- | --- |
| `set_alt_text` | `wp:docPr` `descr`/`title`; table `w:tblDescription`/`w:tblCaption` | `p:cNvPr` on any shape, group or frame | `xdr:cNvPr` on a drawing |
| `set_decorative` | `adec:decorative` extension | same | same |
| `set_title` | `dc:title` in core properties (the part is added if absent) | same | same |
| `set_language` | document: `dc:language` and `w:docDefaults`; paragraph: `w:lang` on its runs | document: `dc:language`; shape: `lang` on its runs | document: `dc:language` only |
| `set_heading_level` | `w:pStyle` to a heading style (a bare one is added if the file has none) or `w:outlineLvl` | unsupported | unsupported |
| `set_table_header_row` | `w:tblHeader` on a row | `a:tblPr firstRow` | unsupported: changes ranges and structured references |
| `set_hyperlink_tooltip` | `w:hyperlink w:tooltip` | unsupported: links live on runs | `hyperlink tooltip` |
| `set_reading_order` | unsupported | reorder of top-level shape-tree children, refused when it would restack overlapping shapes unless allowed | unsupported |
| `rename_sheet` | — | — | name plus every reference in formulas, defined names, charts, link locations and pivot sources |
| `set_text` | plain runs of one paragraph | runs of one shape; fills an empty placeholder | literal cells; formula cells refused |
| `make_list` | consecutive paragraphs become one native list: a numbering definition and instance are added (the numbering part is created when absent), each item gets `w:numPr`, and the bullet or number typed at its start is removed | unsupported | unsupported |
| `set_text_color` | `w:color` on the runs of a paragraph that state the colour being replaced, or on the runs that state none when it is inherited | unsupported | unsupported |

A whole file saved by an editor is not an operation: `Session::adopt` takes it
as the next revision when it was edited from the current one, after the same
validation and read-back, and records every part that changed, appeared or
disappeared so that the step can be undone.

Each applied operation records, per element or part it changed, the text
before and after (`patch::Restore`). Undo restores the earlier text only when
the current text still equals the later one; otherwise it is refused with
`UNDO_BLOCKED`. Operations that change a whole part (a sheet rename, a
reading order, a heading style added to `styles.xml`, core properties) are
compared part by part, so undoing one of them out of order is refused when a
later change touched the same part.

## Rules

| Format | Rules |
| --- | --- |
| DOCX | alt text; heading structure; visually formatted headings (review); typed lists (review; fixed with `make_list`); empty paragraphs used for spacing (review); floating objects (review); header cells without text; table header row; table complexity (review); link text; title; language; text contrast |
| PPTX | slide title; alt text; reading order (review, with stacking conflicts); table header row; table complexity (review); link text; title; text language; text contrast |
| XLSX | sheet names; empty sheets (review); tables and header rows; merged cells (review, never unmerged); alt text; hyperlinks; title; cell contrast |

Every rule names the WCAG 2.2 success criterion it tests or bears on. Where
PDF/UA-1 (ISO 14289-1) has a counterpart, the rule also names that clause and
its Matterhorn Protocol checkpoint (`check::pdfua_ref`, table `PDFUA_MAP`).
PDF/UA is a standard for PDF files, so this is a readiness mapping and not a
PDF/UA check: the relation is `export` when a PDF exported from the file
builds the required structure from the property the rule tests (a heading
style becomes a heading tag, alternative text becomes `Alt`), and `impact`
when the property only bears on the clause. Sheet names and empty sheets have
no counterpart. No PDF is produced or checked.

Every rule reports what it could not judge in `RuleCoverage.limitation`, and a
target it could not evaluate is `not_evaluated`, not a pass. A finding is
marked `verified_fixed` only when a commit was made, the package was read
again and the rule passed on the same target.

## Layout regions as evidence

`autotag::propose_with_layout` takes `LayoutHints`: the regions a layout
model found in pictures of the document, each with the native nodes inside
it. The engine neither renders nor runs a model; the demo does both (the
browser draws the view, `office_oxide_core_demo/ml` runs rs_pdf_core's
detector) and maps a region to nodes through the same layout fragments the
viewer uses. A region that agrees with a suggestion adds its evidence and
raises the confidence; a region over unmarked content adds a suggestion
whose only evidence is the layout; a region never overrides what the file
states, and hints made for another revision are refused in a note.

## PDF demo tabs and what became of them

| `rs_pdf_core_demo` tab | Here |
| --- | --- |
| Preview / Reader (first tab in both demos) | Preview / Reader |
| Text | Text: office_oxide's reader on the current revision (`static/extract.js`, worker method `extract`) |
| Img RS, Img Preview | Images: the picture parts as stored. Page Image: the view drawn by BetterOffice in the browser as a PNG |
| Layout Detection | Layout Detection: the same model, on that picture, through `office_oxide_core_demo/ml` |
| OCR Detection | OCR Detection: on the rendered view or on one stored picture; offers the text read as the picture's alternative text |
| Read Aloud & Export | Read aloud in Preview / Reader with the browser's speech synthesis; no audio export |
| Tagged PDF to HTML | Text → HTML (standalone file): the reader's HTML with a language and a title |
| Organise pages | The Editor tab: BetterOffice's editors add, delete and reorder slides and sheets |
| Text Coordinate Extract | Text Coordinate Extract: layout evidence and source map of the view on screen |
| Conversion | Conversion: legacy `.doc`/`.xls`/`.ppt` to OOXML through the intermediate representation (`Document::convert_to`) |
| (none) | OOXML Explorer: parts, XML and relationships (`WasmA11ySession.partBytes`, `relationshipsJson`) |
| View Tagged Content | adapted → Structure / Tagging |
| Auto tag | adapted → Auto tag |
| Color Contrast Analyser & Fixer | reused as a pattern (toolbar, filters, findings list, detail, undo/redo, verification) → Accessibility Checker; contrast is one rule; Word has a colour writer (`set_text_color`) that suggests the nearest passing colour, PowerPoint and Excel have none |
| Remediate, PDF Tagging Engine, PREP Tagging Engine | adapted → typed operations in Structure, Checker and JSON / Inspector (import a change set) |
| Font Analyser & Fixer | inapplicable as a fixer; font substitutions are reported in the sidebar and viewer |
| Text Spacing Fix | inapplicable: Office text carries its own spaces |

From `rs-pdf-core` the following were carried over as ideas, not code: the
finding vocabulary (severity, fixability with reasons), detect/apply
separation, `{rule, value, weight}` evidence, the `{code, message, detail}`
error envelope, compare-and-swap on a revision, and a ledger whose undo is
refused when a later change touched the same target. Nothing PDF-specific
(structure tree, MCIDs, page boxes, PDF/UA) was carried over, and no
dependency on `rs-pdf-core` was added. No checker named Dexter or Dexters
exists in the workspace; none was introduced.

## Verified, and not

Verified by `cargo test --features a11y --test a11y` (18 tests, synthetic
packages built in code):

- repeated text and one image placed several times map to distinct targets;
  objects sharing a native id are told apart
- alternative text reaches one placement and survives a save and reopen
- a heading on a document without heading styles keeps its run formatting
- a save leaves every other part byte-identical and keeps unknown elements and
  attributes inside the edited part
- a text edit rewrites only the changed characters and keeps each run's
  formatting
- a stale change set, another document's change set and a failed precondition
  are refused; an atomic change set commits nothing when one operation fails
- undo of one change, refusal to undo over a later change to the same target
- grouped and overlapping PowerPoint shapes; a reorder that restacks
  overlapping shapes is refused
- a workbook with formulas, merged cells and a drawing; a formula cell refuses
  a value; a shared string edit touches one cell; a sheet rename rewrites
  references

Verified in Chrome by `browser-check.mjs` on one real document per format
(`betteroffice-demo.docx`, `betteroffice-demo.pptx`, `showcase.xlsx`): load
and render, read-only interactions leave the revision untouched, click and box
selection resolve to native nodes, a checker fix is applied and read back,
undo and redo, a stale change set is refused, a text edit, and the exported
bytes reopen with the session's content hash.

Not verified, not supported, or limited:

- Nothing was opened in Microsoft Office and nothing was tested with a screen
  reader. The outline-level heading mode in particular rests on the format
  specification, not on observed assistive-technology behaviour.
- The checks are a subset. Passing them is not a claim of conformance to WCAG,
  EN 301 549 or anything else.
- Visual fidelity is BetterOffice's. Fonts no installed pack holds are
  substituted, which can move line breaks; the demo lists them.
- Package validity is checked structurally (well-formed parts, unique
  relationship ids, targets present, content types present). There is no
  schema validation.
- Strict-conformance packages (`http://purl.oclc.org/ooxml/…` namespaces),
  parts not in UTF-8, legacy `.doc`/`.ppt`/`.xls`, and encrypted files are
  reported and not read.
- DOCX: field-code hyperlinks, SmartArt and chart contents, VML alt text
  (read, not written), native list creation, and text edits in paragraphs
  holding fields, tracked changes, content controls, hyperlinks, drawings,
  tabs or breaks.
- PPTX: adding a title placeholder, link text, colours inherited from layout,
  master or theme (contrast is `not_evaluated` there), SmartArt, and content
  inherited from layouts and masters, which BetterOffice draws and which has no
  slide-level native target.
- XLSX: at most 20,000 cells are listed in a snapshot (others are reachable
  one at a time); formula editing; converting ranges to tables; unmerging;
  conditional-format and table-style colours; chart sheets; comments.
- Rectangle selection reports text ranges at line granularity. BetterOffice's
  DOCX layout exposes clusters, so cluster precision is available to build on.
- BetterOffice lays out and paints on the main thread.
- The renderer is reopened on the full package after every commit; nothing is
  laid out incrementally.
