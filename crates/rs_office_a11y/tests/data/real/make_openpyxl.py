#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Writes the openpyxl workbooks in this directory.

Run as `python3 make_openpyxl.py <output directory>`. The files are committed:
the tests read them as they are and never run this script. openpyxl stamps
the time of writing into docProps/core.xml, so a new run gives files that
differ from the committed ones in that part.
"""
import io
import sys
from pathlib import Path

import openpyxl
from openpyxl.chart import BarChart, Reference
from openpyxl.comments import Comment
from openpyxl.drawing.image import Image
from openpyxl.styles import Font, PatternFill
from openpyxl.worksheet.table import Table, TableStyleInfo

REGIONS = [("Region", "Q1", "Q2"), ("North", 12, 14), ("South", 9, 11), ("West", 7, 8)]


def plain(path):
    """What openpyxl writes when asked for nothing: the sheet is still named
    "Sheet", the data is not a table and the file has no title."""
    book = openpyxl.Workbook()
    sheet = book.active
    for row in REGIONS:
        sheet.append(row)
    book.save(path)


def table(path):
    """A defined table with a header row, a merged range, a formula that
    refers to another sheet, a defined name and a title."""
    book = openpyxl.Workbook()
    sheet = book.active
    sheet.title = "Regions"
    for row in REGIONS:
        sheet.append(row)
    ref = Table(displayName="RegionTotals", ref="A1:C4")
    ref.tableStyleInfo = TableStyleInfo(name="TableStyleMedium9", showRowStripes=True)
    sheet.add_table(ref)
    sheet["E1"] = "Prepared by Finance"
    sheet.merge_cells("E1:G1")
    notes = book.create_sheet("Sheet2")
    notes["A1"] = "=SUM(Regions!B2:B4)"
    notes["A2"] = "=Regions!C2*2"
    book.defined_names["FirstQuarter"] = openpyxl.workbook.defined_name.DefinedName(
        "FirstQuarter", attr_text="Regions!$B$2:$B$4"
    )
    book.properties.title = "Totals by region"
    book.save(path)


def styled(path):
    """Font colours and fills: pale grey on white, white on dark blue, black
    on a near-black fill; a hidden row and column and frozen panes."""
    book = openpyxl.Workbook()
    sheet = book.active
    sheet.title = "Colours"
    sheet["A1"] = "Pale on white"
    sheet["A1"].font = Font(color="FFBBBBBB")
    sheet["B1"] = "White on dark blue"
    sheet["B1"].font = Font(color="FFFFFFFF", bold=True)
    sheet["B1"].fill = PatternFill("solid", fgColor="FF1F3864")
    sheet["C1"] = "Black on near black"
    sheet["C1"].font = Font(color="FF000000")
    sheet["C1"].fill = PatternFill("solid", fgColor="FF1F1F1F")
    sheet["A2"] = "Default colours"
    sheet.row_dimensions[3].hidden = True
    sheet.column_dimensions["D"].hidden = True
    sheet.freeze_panes = "A2"
    book.save(path)


def links(path):
    """Hyperlinks: one shown as its address, one with a ScreenTip, one that
    says "click here", one with descriptive text; and a cell comment."""
    book = openpyxl.Workbook()
    sheet = book.active
    sheet.title = "Links"
    sheet["A1"] = "https://example.org/report-2026"
    sheet["A1"].hyperlink = "https://example.org/report-2026"
    sheet["A2"] = "https://example.org/report-2025"
    sheet["A2"].hyperlink = "https://example.org/report-2025"
    sheet["A2"].hyperlink.tooltip = "The 2025 annual report"
    sheet["A3"] = "click here"
    sheet["A3"].hyperlink = "https://example.org/contact"
    sheet["A4"] = "The 2026 annual report"
    sheet["A4"].hyperlink = "https://example.org/report-2026"
    sheet["B1"] = "Reviewed"
    sheet["B1"].comment = Comment("Checked against the ledger.", "Finance")
    book.save(path)


def objects(path):
    """A bar chart and a picture on a sheet, neither with a description."""
    from PIL import Image as Picture

    book = openpyxl.Workbook()
    sheet = book.active
    sheet.title = "Chart"
    for row in REGIONS:
        sheet.append(row)
    chart = BarChart()
    chart.title = "Sales by region"
    chart.add_data(Reference(sheet, min_col=2, min_row=1, max_col=3, max_row=4), titles_from_data=True)
    chart.set_categories(Reference(sheet, min_col=1, min_row=2, max_row=4))
    sheet.add_chart(chart, "E2")
    png = io.BytesIO()
    Picture.new("RGB", (8, 8), (31, 56, 100)).save(png, "PNG")
    png.seek(0)
    sheet.add_image(Image(png), "E20")
    book.save(path)


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    plain(out / "openpyxl-plain.xlsx")
    table(out / "openpyxl-table.xlsx")
    styled(out / "openpyxl-styled.xlsx")
    links(out / "openpyxl-links.xlsx")
    objects(out / "openpyxl-objects.xlsx")
    print("openpyxl", openpyxl.__version__)
