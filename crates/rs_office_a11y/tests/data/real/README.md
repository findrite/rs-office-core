# Files written by other programs

Every other fixture in this crate is built in memory by the test that uses it.
The files here were written by a program that is not this crate, so that the
engine is also run on markup its authors did not type. `tests/real_writers.rs`
opens each one, checks it, applies one fix its report offers and validates the
result.

## What wrote each file

All five workbooks were written on 2 January 2027 by **openpyxl 3.1.2** under
CPython 3.9.5 on macOS (with et_xmlfile 1.1.0; the picture in
`openpyxl-objects.xlsx` was made with Pillow 11.3.0), by running
`python3 make_openpyxl.py .` in this directory. Nothing was edited afterwards.

| File | What `make_openpyxl.py` asked openpyxl for | SHA-256 |
| --- | --- | --- |
| `openpyxl-plain.xlsx` | A new workbook with four rows appended and no other call: the sheet keeps openpyxl's name `Sheet`, there is no table and no title. | `c436f2d1a2c2f828cdc90cfb5321538047c81ae1aa018e1e2487a09038799a09` |
| `openpyxl-table.xlsx` | A defined table with a header row over `A1:C4`, a merged range `E1:G1`, a second sheet left named `Sheet2` with two formulas that refer to the first, a defined name, and a title. | `e16e4d0562c73f0121f40ca5e3996bb93c5ca31f155915104e12480785becd3c` |
| `openpyxl-styled.xlsx` | Font colours and solid fills (pale grey on white, bold white on dark blue, black on near black), one cell with no format, a hidden row, a hidden column and frozen panes. | `4c3546afc7b20bd451ed74bbaa3a50260e59fff9d69bfc0a5df060074f842b2e` |
| `openpyxl-links.xlsx` | Four hyperlinks (a bare address, a bare address with a ScreenTip, "click here", descriptive text) and one cell comment, which openpyxl writes as a legacy VML drawing. | `70d41c5bc7b2ef98556634dea6895c2ea5ff38d29e5de9bfdfc35662d244f3b0` |
| `openpyxl-objects.xlsx` | A bar chart and an 8 by 8 pixel PNG picture placed on the sheet, neither given a description. | `bfce175038244b845cfef3bde86d5ff0c8a79ce9cf05d970b58a33830f9c8977` |

openpyxl stamps the time of writing into `docProps/core.xml`, so running the
script again gives files whose hashes differ from these. The tests read the
committed files and never run the script.

## What is not here

No file here was written by Microsoft Word, PowerPoint or Excel, by
LibreOffice, or by Google Docs, Sheets or Slides. LibreOffice, python-docx and
python-pptx were not installed on the machine these were made on, so there is
no Word document and no presentation in this directory: the engine's DOCX and
PPTX readers are still tested only on packages built by hand.

## Checking the fixed files in openpyxl

`A11Y_REAL_OUT=<directory> cargo test -p rs_office_a11y --test real_writers`
keeps each file as the engine saved it after its fix. On 2 January 2027 all
five were loaded again with `openpyxl.load_workbook`, which read the new title,
ScreenTip and sheet name and still found the table and the chart. That was a
check by hand, not a test: the tests do not need Python.

Since then the link rule no longer takes a ScreenTip for link text, so the
links workbook is only read and checked, not fixed: its ScreenTip is named in
the finding and the finding stays.
