# The BetterOffice oracle

A test-only cross-check of `rs_office_a11y` against an independent
implementation, [BetterOffice](https://github.com/openooxml/betteroffice).
It lives in `tools/betteroffice_oracle/` and answers two questions:

1. Does our theme, colour and style resolution (`style::adjust`,
   `style::theme`, `style::trace`) say the same thing as a second
   implementation reading the same bytes?
2. When our patcher changes a document, does a fidelity tool we did not
   write agree that only the intended things changed?

## What it is, and what it is not

- **Test-only.** The crate is `publish = false`, has an empty `[workspace]`
  table so it is not a member of the main workspace, and has its own
  `Cargo.lock`. Nothing in `crates/rs_office_a11y*` depends on it. It is
  never part of the browser bundle, the WASM package, the N-API add-on or
  any release artefact.
- **BetterOffice writers are not used.** Only its parsers
  (`ooxml-drawingml`, `ooxml-opc`, `docx-parse`, `pptx-parse`) and its
  fidelity tools (`ooxml-fidelity`, `ooxml-diff`) are called to judge us.
  Its DOCX serializer is run in exactly one file,
  `tests/serializer_defects.rs`, to record why it must stay disabled for
  remediation.
- **Not a proof of correctness.** Two implementations can agree and both be
  wrong (the first run recorded one such case, Word's `themeShade`; see "What
  this oracle changed in our engine"). Where the run has a reference
  that comes from neither implementation, it says where that reference
  comes from.
- **Not full coverage.** Synthetic packages only; see "Not covered".
- **No BetterOffice editor, layout, render or collaboration crates** are
  linked (no `yrs`, no `docx-layout`, no `pptx-render`). That keeps the
  build at about a minute and a half, and it is also why the cascade
  ("which level wins") is marked *not covered* in several rows.

## Where BetterOffice comes from

Sibling-checkout convention: BetterOffice is expected next to this
repository, `<parent>/rs-office-core` and `<parent>/betteroffice`, so the
oracle reaches it as `../../../betteroffice/crates/<name>`. It is read
only: nothing is built or written inside that checkout
(`CARGO_TARGET_DIR` points into this repository's `target/oracle`).

| | |
|---|---|
| Commit written against | `bee9d4d8a87452a258228d115c8b9c665cf29916` (2026-11-28), workspace version 0.6.0 |
| Crates linked | `betteroffice-drawingml`, `betteroffice-opc`, `betteroffice-docx-parse`, `betteroffice-pptx-parse`, `betteroffice-ooxml-fidelity`, `betteroffice-ooxml-diff` |
| Toolchain | `RUSTUP_TOOLCHAIN=1.98.1` (BetterOffice does not compile with this repository's default 1.93.1; `rs_office_a11y` compiles unchanged under 1.98.1) |
| Licence | Apache-2.0 (`LICENSE`, and a `NOTICE`: "BetterOffice, Copyright 2026 Elia Hilse, The OpenOOXML Project") |

**Licence obligations.** None arise today: no BetterOffice code is copied
into this repository or shipped in any artefact; it is compiled from the
sibling checkout into a test binary that stays on the developer's machine.
If any of its code were ever distributed (source or binary, including
inside a WASM bundle), Apache-2.0 section 4 would apply: include a copy of
the licence, keep its copyright notices, carry the attribution from its
`NOTICE` file in ours, and mark any files we changed. That would be a
decision to take deliberately, not a side effect of this tool.

## How to run it

From the repository root, one cargo command at a time:

```sh
RUSTUP_TOOLCHAIN=1.98.1 \
CARGO_TARGET_DIR=/Users/deepak/PREP-Desktop-App/rs-office-core/target/oracle \
cargo test --offline --manifest-path tools/betteroffice_oracle/Cargo.toml -- --nocapture
```

Every test prints the table it compared as well as asserting (add
`--test-threads=1` after `--nocapture` to keep the tables of parallel tests
from interleaving). The run recorded here, against `rs_office_a11y` at
commit `abf6d2a`: exit code 0, 12 tests passed, 0 failed, 0 ignored. A cold
build takes about 1 min 24 s (measured on the first run of this oracle),
resolved and built `--offline` from the local cargo cache with nothing
fetched.

### The visible demonstration: `theme_demo`

Prints the theme palette and fonts of any `.docx`, `.pptx` or `.xlsx` as
each implementation reads them, side by side. Exit code 0 when all agree,
1 when any differs, 2 on bad input.

```sh
RUSTUP_TOOLCHAIN=1.98.1 \
CARGO_TARGET_DIR=/Users/deepak/PREP-Desktop-App/rs-office-core/target/oracle \
cargo run -q --offline --manifest-path tools/betteroffice_oracle/Cargo.toml \
  --bin theme_demo -- path/to/file.pptx
```

With no file to hand, `--bin theme_demo -- --write-fixtures target/oracle/fixtures`
writes the oracle's synthetic `style.docx`, `style.pptx` and `style.xlsx`
there. A theme part is the same DrawingML in all three formats, so one
BetterOffice reader (`docx_parse::parse_theme`) is used for all of them.

## How a disagreement is handled

A comparison is never loosened to make a test pass. Every disagreement is
pinned in the test with both values. The test fails if a pinned case
changes, disappears, or a new one appears, so the list below stays the
true one. "12 passed" therefore means "the results are exactly as recorded
here", not "the two implementations agree everywhere".

## Results of the recorded run

| # | Comparison | Rows | Agree | Differ | Not covered |
|---|---|---|---|---|---|
| 1 | DrawingML colour transforms, 9 bases x 10 transforms (tolerance 1 step per channel) | 90 | 90 | 0 | 0 |
| 1c | WordprocessingML `themeTint`/`themeShade`, 9 bases x 2 x 6 bytes | 108 | 86 | **22** (by design, D1) | 0 |
| 1d | Both against Office's own values (recalled) | 11 | ours 11, BetterOffice 10 | BetterOffice 1 (D1) | - |
| 2 | Theme part: 12 scheme colours + major/minor latin font, DOCX, PPTX, XLSX via `docx-parse`; PPTX again via `pptx-parse` | 56 | 56 | 0 | 0 |
| 2b | An untidy theme part | 14 | 13 | **1** (D2) | 0 |
| 3 | PPTX title inheritance and a text box | 14 | 12 | 0 | 2 |
| 4 | DOCX heading and body styles | 19 | 17 | **1** (D3) | 1 |
| 5 | Fidelity of our DOCX patch by `ooxml-fidelity` + `ooxml-diff` | - | only the intended changes | - | PPTX, XLSX |
| 6 | BetterOffice serializer defects | - | both reproduced | - | - |

### What this oracle changed in our engine

The first run of this oracle (against the engine before commit `abf6d2a`)
recorded three things that have since been fixed in
`crates/rs_office_a11y/src/style.rs`:

- **DrawingML `tint`/`shade`.** We mixed the gamma-encoded sRGB values;
  BetterOffice mixes in linear light, and its results were the colours
  PowerPoint draws. 40 of the 90 cases differed (for example 4472C4 at
  shade 50: ours 223962, BetterOffice and PowerPoint 2F528F). The engine
  now mixes in linear light and all 90 agree.
- **WordprocessingML `themeTint`/`themeShade`.** They shared the DrawingML
  code path, and for accent1 at themeShade BF both implementations gave
  335593 where Word stores 2F5496. They are now separate transforms,
  `wordTint` and `wordShade`, that scale the HSL lightness. We now match
  Word, and so differ from BetterOffice (D1).
- **`a:sysClr` without `lastClr`.** We reported the slot absent; we now
  resolve `windowText` and `window`, as BetterOffice does.

### 1. Colour transforms

All ten DrawingML transforms (`lumMod 50`, `lumMod 75`,
`lumMod 20 + lumOff 80`, `lumMod 60 + lumOff 40`, `tint 40/60/80`,
`shade 50/75`, `satMod 120`) agree on all nine bases (black, white, 808080,
4472C4, ED7D31, A5A5A5, FFC000, 5B9BD5, 70AD47) to within one step per
channel. `drawingml_tint_and_shade_are_mixed_in_linear_light_by_both`
checks both against the linear-light formula written out separately in the
test. Against Office's own values (recalled, not measured here): the five
"Lighter/Darker" variants of 4472C4 (DAE3F3, B4C7E7, 8FAADC, 2F5597,
203864) and the five default shape outlines, accent + shade 50 (2F528F,
AE5A21, 41719C, 507E32, 385D8A), are reproduced exactly by both.

The WordprocessingML modifiers differ in 22 of 108 cases; see D1.

### 2. Theme parsing

All twelve scheme colours and both latin fonts agree for the tidy theme of
our own tests, in all three formats, through two different BetterOffice
theme readers. In the untidy theme, a system colour with no `lastClr`,
lower-case hex and an empty typeface agree; the missing slot does not; see
D2.

### 3. PPTX inheritance (the `pptx()` deck of `tests/style.rs`)

| Property | Ours | BetterOffice | Verdict | What BetterOffice contributed |
|---|---|---|---|---|
| Title inherits from a layout placeholder | true | true | agree | `Placeholder::matches` |
| Title inherits from a master placeholder | true | true | agree | `Placeholder::matches` |
| Font size stated per level | layout 40, master 44, presentation 12 | layout 40, master 44, presentation 12 | agree | per-level parse; the order of levels is the oracle's |
| Font size in effect | 40 pt | 40 pt | agree | per-level parse; nearest-wins applied by the oracle |
| Font size in effect, cascade done by BetterOffice | 40 pt | - | **not covered** | the cascade is in `pptx-render`, not linked |
| Bold | true | true | agree | parse; nearest-wins by the oracle |
| Colour, `tx2` resolved | 1F497D | 1F497D | agree | `slide_theme` + `effective_color_map` + `resolve_color_value_to_hex_with_theme` |
| Theme slot behind `tx2` | dk2 | dk2 | agree | `ColorMap::resolve` + `ThemeColorScheme::get` |
| Font family, `+mj-lt` resolved | Calibri Light | Calibri Light | agree | `resolve_theme_font_ref` |
| Paragraph alignment | ctr | ctr | agree | parse; nearest-wins by the oracle |
| Language | en-US | en-US | agree | parse; nearest-wins by the oracle |
| Text box colour, `tx1` + lumMod 50 + lumOff 50 | 808080 | 808080 | agree | parsed colour resolved against the slide theme |
| Text box font size (direct) | 14 pt | 14 pt | agree | parse |
| Text box font family (`otherStyle` / `+mn-lt`) | Calibri | - | **not covered** | which of `otherStyle` / `defaultTextStyle` applies is a cascade decision |

Read this table for what it is: BetterOffice independently confirms every
value each level states, the placeholder matching, the colour map, and the
resolution of theme colour and theme font references. It does **not**
independently confirm the order in which levels override each other; that
order was applied by the oracle, so it is our own assumption checked
against itself.

### 4. DOCX styles (the `docx()` document of `tests/style.rs`)

Agree (17): paragraph style id; font size direct on the run (20 pt), in the
style (16 pt), in the document defaults (11 pt), and in effect (20 pt);
bold from the style; outline level (ours reports the 1-based heading level,
BetterOffice the 0-based `w:val`; compared as `w:val + 1`); alignment
inherited from Normal through `basedOn`; the `basedOn` target; spacing
before 12 pt and after 0 pt; font family Calibri Light from `majorHAnsi`;
language en-GB from the defaults; the colour's theme reference (accent1,
shade BF); body font size 11 pt; body font family Calibri from
`minorHAnsi`; the default paragraph style.

`basedOn` inheritance and theme font resolution are done by BetterOffice
itself (`parse_styles`). "In effect" rows use BetterOffice's public
`merge_text_formatting`, in the order defaults, style, run that the oracle
gives it.

Differ (1): the heading's colour value. See D3.

Not covered (1): run over paragraph style over defaults as one resolved
value produced by BetterOffice end to end; that happens in its layout
crate, which is not linked.

### 5. Fidelity of our patcher, judged by their tools

Input: `docx(true)` of `tests/a11y.rs` (repeated text, one image placed
four times, unknown `x:` markup, a table, a custom XML part, a binary
part). Operations through `Session::apply`: `set_alt_text` on
`word/document.xml#docPr:2`, and `set_title`. Both committed and verified.
From there only BetterOffice code read the two packages.

| Their tool | What it reports |
|---|---|
| `ooxml-opc` part bytes | Changed: `[Content_Types].xml`, `_rels/.rels`, `word/document.xml`. Added: `docProps/core.xml`. Byte-identical: `word/styles.xml`, `word/_rels/document.xml.rels`, `word/media/image1.png`, `customXml/item1.xml`, `word/embeddings/blob.bin` |
| `ooxml-diff` over the tokens of `word/document.xml` | 190 tokens before and after; exactly one removed, `<wp:docPr id="2" name="Picture 2"/>`, and one inserted, the same tag with `descr="Revenue by quarter, rising from Q1 to Q4"` |
| `ooxml-fidelity` element census | Nothing lost. Gained: `dc:title` 0 to 1, `cp:coreProperties` 0 to 1, content-types `Override` 2 to 3, `Relationship` 4 to 5 |
| `ooxml-fidelity` semantic digest | Four differences: the new content-type override, the new core-properties relationship, `docProps/core.xml` absent to present, and `word/document.xml block[1].genericStructure` (the drawing of the second paragraph). No other block, text, paragraph property or run property differs |
| `ooxml-fidelity::roundtrip_findings` | Six lines, the same four digest lines plus `fingerprint differs: word/document.xml` and `part added: docProps/core.xml`. No `part dropped`, `census loss`, `unmodelled part rewritten`, `bytes differ` or `unparseable part` |
| `docx-parse` reading the patched file | alt of picture 1 is still absent; alt of picture 2 is the new text |

Every line their tools report is one of the two changes asked for. Their
`roundtrip_findings` is written to judge a save that was meant to change
nothing, so here its lines are a list of what it noticed, not failures.

**Scope.** `ooxml-fidelity`'s semantic digest is WordprocessingML only (its
module is `wml`, its modelled parts are `word/...`). This comparison says
nothing about our PPTX or XLSX patches.

### 6. Why BetterOffice's writers stay disabled for remediation

Both defects named in the earlier audit reproduce through BetterOffice's
public API (`parse_docx_s9_wire`, then `S13SaveRequest`, then
`write_docx_s13`, the round trip its own `tests/fidelity_replay.rs` uses,
and the public `serialize_drawing_content`). The audit's wording of the
second one needs a correction.

**Title (`betteroffice_serializer_loses_picture_title`): reproduced.**

| Path | `wp:docPr` written | Warnings |
|---|---|---|
| Source file | `<wp:docPr id="1" name="Picture 1" descr="A bar chart of revenue" title="Revenue chart"/>` | - |
| Parse, save, no edit | `<wp:docPr id="1" name="Picture 1" descr="A bar chart of revenue"/>` | none |
| Parse, edit alt, save | `<wp:docPr id="1" name="Picture 1" descr="Revenue rises each quarter"/>` | none |
| `serialize_drawing_content` on the parsed picture | `<wp:docPr id="1" name="Picture 1" descr="A bar chart of revenue"/>` | - |

The parser reads the title (`image.title = "Revenue chart"`); the writer
never emits it. The loss is silent. In the same output the picture's own
`pic:cNvPr name` changed from `Picture 1` to `image1.png`.

**Decorative (`betteroffice_serializer_loses_the_decorative_mark_or_writes_hidden`): reproduced, in two forms.**

| Path | `wp:docPr` written | `adec:decorative` kept | `hidden="1"` |
|---|---|---|---|
| Source file | `<wp:docPr id="2" name="Picture 2">` + extension | yes | no |
| Parse, save, no edit | `<wp:docPr id="2" name="Picture 2"/>` | **no** | no |
| `serialize_drawing_content`, model says decorative | `<wp:docPr id="2" name="Picture 2" hidden="1"/>` | **no** | **yes** |
| Parse, set `image.decorative`, save | `<wp:docPr id="2" name="Picture 2" hidden="1"/>` | **no** | **yes** |

Correction to the audit: on a plain parse and save of a file marked the way
Word writes it (the `adec:decorative` element inside `a:extLst/a:ext`), the
writer does **not** write `hidden="1"`; it drops the mark entirely and
writes nothing in its place, turning a decorative picture into an
undescribed one. The parser sees the mark in its drawing properties
(`decorative = true`) but not in the image model the writer serializes
from. `hidden="1"` is what the writer emits when that image model is
flagged decorative, which is what an editor built on it would do; that
hides the picture rather than marking it decorative.

BetterOffice's own oracle, run on its own unedited save of this file
(`betteroffice_fidelity_oracle_reports_its_own_serializer_on_this_file`),
reports 8 findings, among them `census loss: ...decorative:decorative 1 -> 0`,
loss of `a:extLst` and of the empty `w:sectPr`, and a changed digest for
both drawings. Its census does not see the lost `title` (it counts
elements and is blind to attributes by design); the digest's drawing hash
does change.

## Disagreements, with both values

Three remain: 22 + 1 + 1 cases.

### D1. WordprocessingML `themeTint` / `themeShade` (22 of 108 cases, by design)

Ours (`wordTint` / `wordShade`) scales the HSL lightness of the theme
colour. BetterOffice (`ColorValue::theme_tint` / `theme_shade`) multiplies
each sRGB channel, and for a tint adds the remainder of white. The two
coincide for greys and wherever the colour stays in the upper half of the
lightness range (which is most tints); they part on saturated colours.

| Base | Modifier | Ours | BetterOffice |
|---|---|---|---|
| 4472C4 | themeShade 66 | 192D50 | 1B2E4E |
| 4472C4 | themeShade 80 | 203965 | 223962 |
| 4472C4 | themeShade 99 | 264478 | 294476 |
| 4472C4 | themeShade BF | 2F5496 | 335593 |
| 4472C4 | themeShade F2 | 3C6BBE | 416CBA |
| ED7D31 | themeShade 33 | 351805 | 2F190A |
| ED7D31 | themeShade 66 | 693009 | 5F3214 |
| ED7D31 | themeShade 80 | 843C0C | 773F19 |
| ED7D31 | themeShade 99 | 9E480E | 8E4B1D |
| ED7D31 | themeShade BF | C55A11 | B25E25 |
| ED7D31 | themeShade F2 | EC7524 | E1772F |
| 5B9BD5 | themeShade 33 | 0C1F30 | 121F2B |
| 5B9BD5 | themeShade 66 | 193F61 | 243E55 |
| 5B9BD5 | themeShade 80 | 1F4F79 | 2E4E6B |
| 5B9BD5 | themeShade 99 | 255E91 | 375D80 |
| 5B9BD5 | themeShade BF | 2E75B5 | 4474A0 |
| 5B9BD5 | themeShade F2 | 4F93D2 | 5693CA |
| 70AD47 | themeTint 66 | C5E0B4 | C6DEB5 |
| 70AD47 | themeTint 80 | B7D8A0 | B7D6A3 |
| 70AD47 | themeTint 99 | A9D18E | A9CE91 |
| 70AD47 | themeTint BF | 93C572 | 94C275 |
| 70AD47 | themeTint F2 | 76B64C | 77B150 |

The other 86 cases agree to within one step (49 tints, 37 shades).

**Which matches Word: ours.** Word stores the computed colour beside the
reference, and for `w:themeColor="accent1" w:themeShade="BF"` in its
default Heading 1 style it stores 2F5496. Ours gives 2F5496; BetterOffice's
gives 335593, a colour Word does not write. `office_reference_values` pins
both. Three more of the values in the table sit within one step of the
colours Word's palette is known for (accent2 "Darker 25%" C45911, accent5
"Darker 25%" 2E74B5, accent6 "Lighter 40%" A8D08D), against B25E25, 4474A0
and A9CE91 from BetterOffice. Caveats: the Word values are recalled, not
measured in this run, and only `w:themeShade="BF"` is asserted; the
standard's text for `w:color` (ECMA-376 Part 1, section 17.3.2.6, cited
from memory) was not re-read for this. This difference reaches a reader
only when `w:val` is `auto` or missing, since both sides otherwise have the
stored value to hand.

### D2. A theme part with a slot missing (1 case)

| Slot | Input | Ours | BetterOffice |
|---|---|---|---|
| accent6 | the slot is missing | absent | 70AD47 |
| dk1 | `<a:sysClr val="windowText"/>` with no `lastClr` | 000000 | 000000 (agree) |
| lt1 | `srgbClr val="ffffff"` (lower case) | FFFFFF | FFFFFF (agree) |
| minorFont latin | `typeface=""` | absent | empty (agree: no font stated) |

A missing accent6 is not valid against the schema, and the standard does
not say what a reader should do. BetterOffice substitutes the Office
default, which is a rendering fallback and not something the file states.
For an accessibility report "absent" is the more honest answer, and it is
kept. Neither can be called wrong.

### D3. DOCX heading colour: `w:val` with a theme reference (1 case)

Input: `<w:color w:val="2F5496" w:themeColor="accent1" w:themeShade="BF"/>`.

| | Value |
|---|---|
| Ours (`style::trace`, `font.color`) | 2F5496 |
| BetterOffice `resolve_color_value_to_hex_with_theme` on its parsed value | 233F70 |

In WordprocessingML the theme colour, when present, supersedes `w:val`, and
`themeShade` applies to the theme colour; `w:val` is the already-computed
result kept for readers that do not know themes (ECMA-376 Part 1, the
`w:color` element, section 17.3.2.6, cited from memory). BetterOffice's
resolver starts from the stored 2F5496 and applies the shade a second
time: 2F5496 x BF/FF = 233F70. **Belief: ours is right here**; 233F70 is
neither the stored value nor the theme colour shaded once. Caveat: this is
the result of calling that one public function on the value `docx-parse`
produces. Whether BetterOffice's layout code calls it that way, or guards
against it first, was not examined.

## Not covered

- **PPTX cascade by BetterOffice.** Which level overrides which is in its
  render crates, not linked. Rows that needed it used the oracle's own
  ordering and say so.
- **PPTX colour map other than the identity.** The fixture's `p:clrMap` is
  the identity mapping and there is no `p:clrMapOvr`; a remapped `tx2` was
  not exercised.
- **PPTX `otherStyle` against `defaultTextStyle`** for non-placeholder text.
- **DOCX end-to-end resolved run formatting by BetterOffice**, character
  styles, linked styles, table styles, numbering (`numbering.rs` was read,
  but the fixture has no numbering, so nothing was compared).
- **XLSX style resolution entirely**: cell formats, named cell styles,
  `style::spreadsheet_tint`, indexed colours. `xlsx-parse` is not linked.
  Only the theme part of an XLSX was compared.
- **Fidelity of PPTX and XLSX patches.** `ooxml-fidelity` is
  WordprocessingML only.
- **Other colour transforms**: `hueMod`, `hueOff`, `satOff`, `alpha`,
  `gray`, `comp`, `inv`, `gamma`. Our `adjust` returns them as unknown, so
  there is nothing of ours to compare. `satMod` was compared at 120% only.
- **Other colour sources**: `prstClr`, `hslClr`, `scrgbClr`, and system
  colours beyond `windowText` with no `lastClr`.
- **Real documents.** Every input is synthetic. No corpus was run.
- **Office itself.** No Office application was driven. The Office values
  quoted in this document are recalled well-known colours, marked as such.
- **BetterOffice's selective save** (`S13SelectiveSave`, which keeps the
  source bytes of paragraphs that did not change). The serializer tests
  use the whole-document save. A selective save would presumably leave an
  untouched picture alone, but the paragraph being edited is re-serialized
  either way, which is the remediation case; not run.

## Open questions

1. The Office and Word reference values are recalled, not measured. The
   engine's colour arithmetic now rests on them (and, for DrawingML, on
   BetterOffice agreeing). Measuring a handful of tints and shades in
   PowerPoint and Word themselves would turn that into a fact, in
   particular for `themeTint`, where only the shade BF value is asserted.
2. D1 and D3 and the serializer findings are BetterOffice's; report them
   upstream? That is the owner's call, and nothing has been sent.
3. System colours other than `windowText` and `window` with no `lastClr`
   are not exercised here.
4. Should this oracle run in CI? It needs the sibling checkout at a pinned
   commit and the 1.98.1 toolchain; today it is a manual run.
5. When the BetterOffice commit is moved forward, the pinned lists are the
   thing to re-read: a change in any of them is either a fix on their side
   or a regression on ours.
