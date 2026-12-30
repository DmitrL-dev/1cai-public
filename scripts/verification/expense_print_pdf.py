"""Check the actual Chromium PDF independently of the DOM and browser counters."""
import hashlib
import json
import math
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
from tempfile import TemporaryFile
from typing import NamedTuple
from xml.etree import ElementTree


ROOT = Path(__file__).resolve().parents[2]
OUTPUT = ROOT / "output/expense"
MAX_XML = 2 * 1024**2
COUNT = 32
BOTTOM_MARGIN_PT = 14 * 72 / 25.4  # The print stylesheet's @page margin.


class Rejected(ValueError):
    """Only fixed stages may leave the verifier."""


def require(ok, stage):
    if not ok:
        raise Rejected(stage)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def encode(value, *, sort=False):
    return json.dumps(value, separators=(",", ":"), sort_keys=sort, allow_nan=False).encode()


def decode(data):
    def unique(pairs):
        obj = dict(pairs)
        require(len(obj) == len(pairs), "DUPLICATE")
        return obj

    value = json.loads(data.decode("utf-8"), object_pairs_hook=unique)
    require(type(value) is dict, "JSON")
    return value


def read(path, limit):
    for parent in path.parents:
        require(stat.S_ISDIR(parent.lstat().st_mode), "PATH")
    info = path.lstat()
    require(stat.S_ISREG(info.st_mode) and info.st_nlink == 1 and 0 < info.st_size <= limit, "FILE")
    with path.open("rb") as stream:
        require(os.path.samestat(info, os.fstat(stream.fileno())), "FILE")
        data = stream.read(info.st_size + 1)
    require(len(data) == info.st_size, "FILE")
    return data


def expected_form():
    # Use the typed scenario's field order, independently of either browser file.
    opening = [dict(sku=f"LINE-{i:02}", milli=100_000) for i in range(1, COUNT + 1)]
    totals = [dict(sku=f"LINE-{i:02}", milli=1000 * i + i) for i in range(1, COUNT + 1)]
    lines = totals[::-1]
    command = dict(op="post", document="RN-LONG", expected_revision=0, lines=lines)
    scenario = dict(schema="rentgen.expense/1", warehouse="SKLAD-01", opening=opening, commands=[command])
    return dict(schema="rentgen.expense.print-form/1", warehouse="SKLAD-01", document="RN-LONG", revision=1,
                issued_at=1, verified_through=1, scenario_sha256=digest(encode(scenario)), lines=lines, totals=totals)


def extract(pdf):
    # Feed exactly the hashed bytes to Poppler. No filenames, inherited CI
    # credentials or unbounded XML buffers cross this subprocess boundary.
    def limits():
        import resource
        resource.setrlimit(resource.RLIMIT_FSIZE, (MAX_XML, MAX_XML))
        resource.setrlimit(resource.RLIMIT_AS, (512 * 1024**2,) * 2)

    with TemporaryFile() as stream:
        try:
            result = subprocess.run(["/usr/bin/pdftotext", "-bbox", "-cropbox", "-enc", "UTF-8", "-", "-"],
                                    input=pdf, stdout=stream, stderr=subprocess.DEVNULL, timeout=20,
                                    env={"LC_ALL": "C", "PATH": "/usr/bin:/bin"}, preexec_fn=limits)
        except (OSError, subprocess.SubprocessError):
            raise Rejected("POPPLER") from None
        require(result.returncode == 0 and 0 < stream.tell() < MAX_XML, "POPPLER")
        stream.seek(0)
        return stream.read(MAX_XML)


class Word(NamedTuple):
    text: str
    left: float
    top: float
    right: float
    bottom: float

    @property
    def middle(self):
        return (self.top + self.bottom) / 2


def rows(page):
    width, height = (float(page.attrib[key]) for key in ("width", "height"))
    require(abs(width * 25.4 / 72 - 210) <= 1 and abs(height * 25.4 / 72 - 297) <= 1, "A4")
    words = []
    require(not (page.text or "").strip(), "MARKUP")
    for node in page:
        require(node.tag.split("}")[-1] == "word" and not len(node) and not (node.tail or "").strip(), "MARKUP")
        text = "".join((node.text or "").split())
        word = Word(text, *(float(node.attrib[key]) for key in ("xMin", "yMin", "xMax", "yMax")))
        require(text and all(math.isfinite(v) for v in word[1:])
                and 0 < word.left < word.right < width and 0 < word.top < word.bottom < height, "BOUNDS")
        words.append(word)
    require(words, "EMPTY_PAGE")
    # Poppler may output one column before the next. Reconstruct physical
    # lines using the height of the type on this page, never a fixed row pitch.
    lines = []
    for word in sorted(words, key=lambda w: w.middle):
        if not lines or word.middle - lines[-1][0].middle > (lines[-1][0].bottom - lines[-1][0].top) / 2:
            lines.append([])
        lines[-1].append(word)
    for line in lines:
        require(max(w.top for w in line) < min(w.bottom for w in line), "ROW")
        yield sorted(line, key=lambda w: w.left)


def cells(words, expected, stage):
    # A number, SKU, Cyrillic word or punctuation can span several boxes.
    # Consume every box once and insist that adjacent fields are distinct.
    offset = 0
    edge = 0
    for value in expected:
        target = "".join(value.split())
        require(offset < len(words) and words[offset].left >= edge, stage)
        while target:
            require(offset < len(words) and target.startswith(words[offset].text), stage)
            edge = max(edge, words[offset].right)
            target = target[len(words[offset].text):]
            offset += 1
    require(offset == len(words), stage)


def numbered_sheet(page, document, number, total):
    # Poppler measures y from the top. Only the last physical line may occupy
    # the bottom margin. Never discard an extra line by matching a text prefix.
    lines = list(rows(page))
    require(len(lines) > 1, "EMPTY_PAGE")
    footer = lines.pop()
    margin = float(page.attrib["height"]) - BOTTOM_MARGIN_PT
    top = min(word.top for word in footer)
    require(top >= margin and all(word.middle < margin and word.bottom < top
                                  for line in lines for word in line), "FOOTER_POSITION")
    cells(footer, [f"Накладная {document} · Лист {number} из {total}"], "FOOTER")
    return lines


def page_layout(xml, form):
    require(0 < len(xml) <= MAX_XML and b"<!ENTITY" not in xml, "MARKUP")
    try:
        tree = ElementTree.fromstring(xml)
        bodies = tree.findall("./{*}body/{*}doc")
        require(len(bodies) == 1, "MARKUP")
        pages = list(bodies[0])
        require(len(pages) >= 2 and all(page.tag.split("}")[-1] == "page" for page in pages), "PAGES")
        physical = []
        numbered = 0
        for i, page in enumerate(pages):
            body = numbered_sheet(page, form["document"], i + 1, len(pages))
            numbered += 1
            physical.extend((i, line) for line in body)
    except Rejected:
        raise
    except (ElementTree.ParseError, KeyError, ValueError):
        raise Rejected("MARKUP") from None

    cursor = 0

    def take(expected, stage, page):
        nonlocal cursor
        require(cursor < len(physical) and physical[cursor][0] == page, stage)
        cells(physical[cursor][1], expected, stage)
        cursor += 1

    # Match the whole body. A stray draft, dialog, extra footer or second
    # invoice anywhere in the visible text must fail, even if all SKUs occur.
    take(["Учебный образец"], "TITLE", 0)
    take(["Расходная накладная № " + form["document"]], "TITLE", 0)
    take(["Склад", "Ревизия", "Шаг проведения", "Проверено шагов"], "FACTS", 0)
    take([form["warehouse"], "1", "1", "1"], "FACTS", 0)
    per_page = [dict(lines=0, totals=0) for _ in pages]
    repeated = 0
    for section, caption in (("lines", "Строки накладной"), ("totals", "Итого по товарам")):
        require(cursor < len(physical), "CAPTION")
        page = physical[cursor][0]
        take([caption], "CAPTION", page)
        header = (["№"] if section == "lines" else []) + ["Товар", "Количество", "Ед."]
        take(header, "HEADER", page)
        for number, item in enumerate(form[section], 1):
            require(cursor < len(physical), "ROW")
            if physical[cursor][0] != page:
                require(number > 1, "HEADER")
                page = physical[cursor][0]
                take(header, "HEADER", page)
                repeated += 1
            whole, fraction = divmod(item["milli"], 1000)
            quantity = f"{whole},{fraction:03}".rstrip("0")
            fields = [str(number)] if section == "lines" else []
            take([*fields, item["sku"], quantity, "ед."], "ROW", page)
            per_page[page][section] += 1
    require(repeated and all(part["lines"] + part["totals"] for part in per_page), "CONTINUATION")
    take(["SHA-256 сценария"], "HASH", len(pages) - 1)
    printed = "".join(word.text for _, line in physical[cursor:] for word in line)
    require(printed == form["scenario_sha256"], "HASH")
    return dict(pages=len(pages), paper="A4", page_rows=per_page, repeated_headers=repeated,
                numbered_pages=numbered)


def verify(pdf, form_bytes, browser_bytes, context):
    form = expected_form()
    require(encode(decode(form_bytes), sort=True) == encode(form, sort=True), "FORM")
    browser = decode(browser_bytes)
    required = dict(schema=1, scope="expense-browser-print", **context, offline=True, requests=[], errors=[],
                    native_session=False, print_media_isolated=True)
    require(encode({k: browser.get(k) for k in required}, sort=True) == encode(required, sort=True), "BROWSER")
    require(pdf.startswith(b"%PDF-") and pdf.rstrip().endswith(b"%%EOF"), "PDF")
    long = browser.get("long")
    require(type(long) is dict and type(long.get("pages")) is int and long["pages"] >= 2, "PAGES")
    expected = dict(document=form["document"], lines=COUNT, totals=COUNT, pages=long["pages"],
                    scenario_sha256=form["scenario_sha256"], pdf_sha256=digest(pdf), form_sha256=digest(form_bytes))
    require(encode(long, sort=True) == encode(expected, sort=True), "BINDING")
    layout = page_layout(extract(pdf), form)
    require(layout["pages"] == long["pages"], "PAGES")
    return dict(schema=1, scope="expense-print-pdf", **context, **expected, warehouse=form["warehouse"],
                revision=1, issued_at=1, verified_through=1, browser_sha256=digest(browser_bytes),
                verifier_sha256=digest(read(Path(__file__).resolve(), 65536)), native_session=False,
                paper=layout["paper"], page_rows=layout["page_rows"], repeated_headers=layout["repeated_headers"],
                numbered_pages=layout["numbered_pages"])


def main():
    require(not sys.argv[1:] and sys.platform == "linux" and os.environ.get("GITHUB_ACTIONS") == "true", "HOST")
    context = dict(source=os.environ["GITHUB_SHA"], run=os.environ["GITHUB_RUN_ID"],
                   attempt=os.environ["GITHUB_RUN_ATTEMPT"])
    require(re.fullmatch("[0-9a-f]{40}", context["source"])
            and all(re.fullmatch("[1-9][0-9]*", context[k]) for k in ("run", "attempt")), "CONTEXT")
    result = verify(read(OUTPUT / "print-long.pdf", 8 * 1024**2), read(OUTPUT / "print-long.json", 65536),
                    read(OUTPUT / "print-browser.json", 65536), context)
    sys.stdout.buffer.write(encode(result) + b"\n")


if __name__ == "__main__":
    try:
        main()
    except Rejected as error:
        raise SystemExit("EXPENSE_PRINT_PDF_" + str(error)) from None
    except Exception:
        raise SystemExit("EXPENSE_PRINT_PDF_INVALID") from None
