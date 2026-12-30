"""Parser controls only. The separate Linux CI step reads the real Chromium PDF."""
from copy import deepcopy
import json
import re
import unittest
from unittest.mock import patch
from xml.etree import ElementTree as ET

from scripts.verification import expense_print_pdf as check


HEAD = ["№", "Товар", "Количество", "Ед."]
CTX = {"source": "a" * 40, "run": "42", "attempt": "1"}


def sheets():
    # Deliberately use different page splits from a browser's default pitch.
    rows = [[f"LINE-{n:02}", str(n * 1001 / 1000).replace(".", ","), "ед."] for n in range(1, 33)]
    lines = [[str(index), *row] for index, row in enumerate(reversed(rows), 1)]
    sha = check.expected_form()["scenario_sha256"]
    return [
        [["Учебный образец"], ["Расходная накладная № RN-LONG"],
         ["Склад", "Ревизия", "Шаг проведения", "Проверено шагов"], ["SKLAD-01", "1", "1", "1"],
         ["Строки накладной"], HEAD.copy(), *lines[:16]],
        [HEAD.copy(), *lines[16:], ["Итого по товарам"], HEAD[1:], *deepcopy(rows[:8])],
        [HEAD[1:], *deepcopy(rows[8:]), ["SHA-256 сценария"], [sha[:33]], [sha[33:]]],
    ]


def bbox(pages):
    # Poppler emits XHTML and is free to extract text in column order.
    # Split punctuation, selected Cyrillic words and the digest across boxes.
    html = ET.Element("html", xmlns="http://www.w3.org/1999/xhtml")
    ET.SubElement(html, "head")
    doc = ET.SubElement(ET.SubElement(html, "body"), "doc")
    for index, sheet in enumerate(pages):
        page = ET.SubElement(doc, "page", width="594.96", height="841.92")
        for i, values in enumerate(sheet):
            x = 35 + index
            for cell, value in enumerate(values):
                y = 39 + i * (16 + index) + cell * 0.3
                for part in re.findall(r"[\w]+|[^\w\s]", value.replace("Товар", "То вар")):
                    right = x + 5 * len(part)
                    ET.SubElement(page, "word", xMin=str(x), xMax=str(right),
                                  yMin=str(y), yMax=str(y + 10)).text = part
                    x = right + 1
                x += 20
        x = 388
        for part in ("Наклад", "ная", "RN", "-", "LONG", "·", "Лист", str(index + 1), "из", str(len(pages))):
            right = x + 5 * len(part)
            ET.SubElement(page, "word", xMin=str(x), xMax=str(right), yMin="817", yMax="827").text = part
            x = right + 2
        page[:] = sorted(page, key=lambda node: float(node.attrib["xMin"]), reverse=True)
    return b'<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN" "fixture.dtd">' + ET.tostring(
        html, encoding="utf-8")


class ExpensePrintPdfTest(unittest.TestCase):
    def setUp(self):
        self.form = check.expected_form()
        self.pages = sheets()

    def inspect(self):
        return check.page_layout(bbox(self.pages), self.form)

    def test_geometric_order_fragmented_tokens_and_variable_breaks(self):
        self.assertEqual(self.inspect(), dict(paper="A4", pages=3, numbered_pages=3, repeated_headers=2,
            page_rows=[dict(lines=16, totals=0), dict(lines=16, totals=8), dict(lines=0, totals=24)]))
        # Move the table break and put both sections on a shared final page.
        self.pages[0].extend(self.pages[1][1:15])
        self.pages[1] = [HEAD, *self.pages[1][15:], *self.pages[2][1:]]
        self.pages.pop()
        self.assertEqual(self.inspect(), dict(paper="A4", pages=2, numbered_pages=2, repeated_headers=1,
            page_rows=[dict(lines=30, totals=0), dict(lines=2, totals=32)]))

    def test_numbering_requires_exactly_one_correct_footer_on_each_page(self):
        for mode in ("missing_first", "missing_last", "duplicate", "number", "count", "document",
                     "separator", "extra", "split", "too_high", "overlap", "clipped"):
            with self.subTest(mode=mode):
                tree = ET.fromstring(bbox(self.pages))
                pages = tree.findall(".//{*}page")
                page = pages[{"missing_first": 0, "missing_last": -1}.get(mode, 1)]
                footer = sorted((word for word in page if word.get("yMin") == "817"),
                                key=lambda word: float(word.get("xMin")))
                if mode.startswith("missing"):
                    for word in footer:
                        page.remove(word)
                elif mode == "duplicate":
                    for word in deepcopy(footer):
                        word.attrib.update(yMin="804", yMax="814")
                        page.append(word)
                elif mode == "number":
                    footer[-3].text = "1"
                elif mode == "count":
                    footer[-1].text = "2"
                elif mode == "document":
                    footer[4].text = "001"
                elif mode == "separator":
                    footer[5].text = "."
                elif mode == "extra":
                    footer[-1].text += " DRAFT-PRINT"
                elif mode == "split":
                    footer[-1].attrib.update(yMin="830", yMax="840")
                elif mode == "too_high":
                    for word in footer:
                        word.attrib.update(yMin="780", yMax="790")
                elif mode == "overlap":
                    # Keep the final row intact but place its lower edge over the footer.
                    body = [word for word in page if word not in footer]
                    last = max(float(word.get("yMin")) for word in body)
                    for word in body:
                        if last - float(word.get("yMin")) < 2:
                            word.attrib.update(yMin="809", yMax="819")
                else:
                    footer[-1].set("yMax", "842")
                with self.assertRaisesRegex(check.Rejected, "FOOTER|BOUNDS"):
                    check.page_layout(ET.tostring(tree, encoding="utf-8"), self.form)

        # A second copy in the body must not be silently filtered out.
        self.pages[0].insert(8, ["Накладная RN-LONG · Лист 1 из 3"])
        with self.assertRaisesRegex(check.Rejected, "ROW"):
            self.inspect()

    def test_missing_header_empty_page_and_detached_amount(self):
        for mode in ("header", "wrong_header", "empty_page", "wrong_sheet", "wrong_line", "caption", "missing"):
            with self.subTest(mode=mode):
                self.pages = sheets()
                if mode == "header":
                    del self.pages[1][0]
                elif mode == "wrong_header":
                    self.pages[2][0] = HEAD
                elif mode == "empty_page":
                    self.pages.insert(1, [])
                elif mode == "wrong_sheet":
                    self.pages[1].insert(0, self.pages[0][-1][2:])
                    del self.pages[0][-1][2:]
                elif mode == "wrong_line":
                    self.pages[0].insert(7, self.pages[0][6][2:])
                    del self.pages[0][6][2:]
                elif mode == "caption":
                    self.pages[1][17] = ["Строки накладной"]
                else:
                    self.pages[2].pop(19)
                with self.assertRaises(check.Rejected):
                    self.inspect()

    def test_same_sku_and_quantity_sets_do_not_prove_row_correspondence(self):
        for page, first in ((0, 6), (2, 1)):
            for field in (-3, -2):
                with self.subTest(page=page, field=field):
                    self.pages = sheets()
                    a, b = self.pages[page][first:first + 2]
                    a[field], b[field] = b[field], a[field]
                    with self.assertRaisesRegex(check.Rejected, "ROW"):
                        self.inspect()
        self.pages = sheets()
        self.pages[2][1], self.pages[2][2] = self.pages[2][2], self.pages[2][1]
        with self.assertRaisesRegex(check.Rejected, "ROW"):
            self.inspect()

    def test_title_warehouse_revision_numbering_unit_and_precision(self):
        for index, cell, text in ((1, 0, "Расходная накладная № RN-001"), (3, 0, "SKLAD-02"),
                                  (3, 1, "2"), (3, 2, "2"), (3, 3, "2"), (6, 0, "2"),
                                  (6, 2, "32,03"), (6, 2, "32.032"), (6, 3, "шт.")):
            with self.subTest(index=index, cell=cell, text=text):
                self.pages = sheets()
                self.pages[0][index][cell] = text
                with self.assertRaises(check.Rejected):
                    self.inspect()

    def test_truncated_digest_and_unrelated_draft_or_footer(self):
        self.pages[-1][-1][0] = self.pages[-1][-1][0][:-1]
        with self.assertRaisesRegex(check.Rejected, "HASH"):
            self.inspect()
        for location in (0, 7, 100):
            with self.subTest(location=location):
                self.pages = sheets()
                self.pages[-1].insert(location, ["DRAFT-PRINT", "7,333"])
                with self.assertRaises(check.Rejected):
                    self.inspect()

    def test_crop_or_non_a4_on_any_sheet_is_rejected(self):
        raw = bbox(self.pages)
        for key, value in (("width", "612"), ("height", "792"), ("xMin", "-1"), ("xMax", "595"),
                           ("yMin", "0"), ("yMax", "842"), ("yMin", "nan"), ("xMax", "inf")):
            with self.subTest(key=key, value=value):
                tree = ET.fromstring(raw)
                page = tree.findall(".//{*}page")[1]
                node = page if key in ("width", "height") else page[0]
                node.set(key, value)
                with self.assertRaises(check.Rejected):
                    check.page_layout(ET.tostring(tree, encoding="utf-8"), self.form)
        with self.assertRaisesRegex(check.Rejected, "PAGES"):
            check.page_layout(bbox(self.pages[:1]), self.form)

    def test_verify_binds_browser_context_raw_form_pdf_and_scenario(self):
        pdf = b"%PDF-1.7\nsynthetic parser input\n%%EOF\n"
        form = check.encode(self.form, sort=True) + b"\n"
        long = dict(document="RN-LONG", lines=32, totals=32, pages=3, scenario_sha256=self.form["scenario_sha256"],
                    form_sha256=check.digest(form), pdf_sha256=check.digest(pdf))
        browser = dict(**CTX, schema=1, scope="expense-browser-print", offline=True, requests=[], errors=[],
                       native_session=False, print_media_isolated=True, long=long)
        with patch.object(check, "extract", return_value=bbox(self.pages)) as extract:
            receipt = check.verify(pdf, form, check.encode(browser), CTX)
            extract.assert_called_once_with(pdf)
            self.assertEqual(receipt["pages"], 3)
            self.assertEqual(receipt["numbered_pages"], 3)
            self.assertEqual(receipt["form_sha256"], check.digest(form))
            self.assertNotIn("LINE-", json.dumps(receipt))
            self.assertNotIn("synthetic", json.dumps(receipt))
            with self.assertRaisesRegex(check.Rejected, "PAGES"):
                check.verify(pdf, form, check.encode(dict(browser, long=dict(long, pages=2))), CTX)
        for bad_pdf, data, record in (
            (pdf + b"\n", form, browser), (pdf, form + b"\n", browser), (pdf, form, dict(browser, run=42)),
            (pdf, form, dict(browser, long=dict(long, scenario_sha256="0" * 64))),
            (pdf, form, dict(browser, native_session=True)), (pdf, form, dict(browser, requests=["leak"])),
            (pdf, check.encode(dict(self.form, revision=True)), browser),
            (pdf, b'{"revision":1,' + form[1:], browser),
        ):
            with self.assertRaises(check.Rejected):
                check.verify(bad_pdf, data, check.encode(record), CTX)
