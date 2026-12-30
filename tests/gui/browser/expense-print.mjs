// Compare the selected posting on screen and on paper with the same run's CLI.
import {chromium, expect} from "@playwright/test";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync, writeFileSync} from "node:fs";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";

const output = name => resolve("output/expense", name);
const json = path => JSON.parse(readFileSync(path, "utf8"));
const digest = bytes => createHash("sha256").update(bytes).digest("hex");
const hash = path => digest(readFileSync(path));
const file = output("rentgen-expense.html");
const url = pathToFileURL(file).href;
const fixture = resolve("rust/posting-core/fixtures/expense.json");
const sample = json(fixture);
const golden = json(output("print-form.json"));
const {source, run, attempt, html, cli, scenario, print_form} = json(output("verification.json"));
assert.equal(process.env.GITHUB_ACTIONS, "true");
assert.equal(process.platform, "linux");
assert.equal(source, process.env.GITHUB_SHA);
assert.equal(run, process.env.GITHUB_RUN_ID);
assert.equal(attempt, process.env.GITHUB_RUN_ATTEMPT);
assert.equal(html, hash(file));
assert.equal(cli, hash(output("rentgen-expense")));
assert.equal(scenario, hash(fixture));
assert.equal(print_form, hash(output("print-form.json")));

// The fixture uses Scenario's typed field order. Its file hash also covers whitespace.
function form(input, issued, revision, cable, socket) {
  return {
    schema: "rentgen.expense.print-form/1", warehouse: "SKLAD-01", document: "RN-001", revision,
    issued_at: issued, verified_through: input.commands.length, scenario_sha256: digest(JSON.stringify(input)),
    lines: input.commands[issued - 1].lines, totals: [{sku: "CABLE", milli: cable}, {sku: "SOCKET", milli: socket}],
  };
}

assert.equal(sample.commands.length, 10);
assert.deepEqual(golden, form(sample, 9, 3, 2500, 6000));
assert.deepEqual(golden.lines, [{sku: "SOCKET", milli: 6000}, {sku: "CABLE", milli: 2500}]);
const rejected = [2, 3, 4, 5, 6];
const cancelled = [8, 10];
const reversed = [1, 7];
const widths = [1280, 360];
const browser = await chromium.launch({channel: "chromium", headless: true, chromiumSandbox: true});
const context = await browser.newContext({
  viewport: {width: widths[0], height: 1080}, locale: "ru-RU", offline: true, serviceWorkers: "block",
});
const requests = [];
const errors = [];
context.on("request", request => { if (request.url() !== url) requests.push(request.resourceType()); });
const page = await context.newPage();
page.setDefaultTimeout(10000);
page.on("websocket", () => requests.push("websocket"));
page.on("pageerror", () => errors.push("pageerror"));
page.on("console", item => { if (item.type() === "error") errors.push("console.error"); });
const element = selector => page.locator(selector);
const history = element("#history button");
const open = element("#print-open");
const dialog = element("#print-dialog");
const sheet = element("#print-sheet");
const paper = element("#print-page");
const submit = element("#print-submit");
const error = element('#print-error[role="alert"]');
const call = (input, step) => page.evaluate(([scenario, n]) => window.expensePrintForm(scenario, n), [input, step]);
const snapshot = () => page.evaluate(() => ({
  draft: Array.from(document.querySelectorAll("#invoice input, #invoice select"), e => [e.value, e.disabled]),
  steps: Array.from(document.querySelectorAll("#history button"), e =>
    [e.dataset.step, e.getAttribute("aria-current"), e.textContent]),
  stock: Array.from(document.querySelectorAll("#movements tr, #balances tr"), e => [e.dataset.sku, e.textContent]),
}));

async function select(step) {
  const entry = element('#history button[data-step="' + step + '"]');
  await entry.click();
  await expect(entry).toHaveAttribute("aria-current", "step");
  await expect(open).toBeEnabled();
}

async function close(before, escape = true) {
  if (escape) await page.keyboard.press("Escape");
  else await page.click("#print-close");
  await expect(dialog).toBeHidden();
  await expect(open).toBeFocused();
  await expect(paper).toBeHidden();
  await expect(paper.locator("*")).toHaveCount(0);
  await expect(element("#print-lines tr, #print-totals tr")).toHaveCount(0);
  assert.equal(await page.evaluate(() => document.documentElement.style.getPropertyValue("--print-page-label")), "");
  assert.deepEqual(await snapshot(), before);
}

async function checkRows(target, expected) {
  const rows = target.locator("tr[data-sku]");
  const items = [...expected.lines, ...expected.totals];
  await expect(target.locator("tbody").first().locator("tr")).toHaveCount(expected.lines.length);
  await expect(target.locator(".print-totals tbody tr")).toHaveCount(expected.totals.length);
  await expect(rows).toHaveCount(items.length);
  for (const [i, {sku, milli}] of items.entries()) {
    const row = rows.nth(i);
    await expect(row).toBeVisible();
    await expect(row).toHaveAttribute("data-sku", sku);
    const custom = sku.startsWith("LINE-");
    await expect(row.locator(custom ? "th" : "th code")).toHaveText(sku);
    if (i < expected.lines.length) await expect(row.locator("th, td").first()).toHaveText(String(i + 1));
    const quantity = row.locator("td[data-milli]");
    await expect(quantity).toHaveAttribute("data-milli", String(milli));
    await expect(quantity).toHaveText(String(milli / 1000).replace(".", ","));
    await expect(row.locator("td.unit")).toHaveText(custom ? "ед." : sku === "CABLE" ? "м" : "шт.");
  }
}

async function preview(expected) {
  const before = await snapshot();
  await expect(open).toBeVisible();
  await open.press("Enter");
  await expect(dialog).toBeVisible();
  await expect(element("#print-title")).toBeFocused();
  await expect(error).toBeHidden();
  await expect(sheet).toBeVisible();
  await expect(sheet).toContainText("Учебный образец");
  for (const [id, key] of [
    ["warehouse", "warehouse"], ["document", "document"], ["revision", "revision"],
    ["issued-at", "issued_at"], ["verified-through", "verified_through"], ["sha256", "scenario_sha256"],
  ]) {
    const field = element("#print-" + id);
    await expect(field).toBeVisible();
    await expect(field).toHaveText(String(expected[key]));
  }
  await expect(element("#print-lines tr")).toHaveCount(expected.lines.length);
  await expect(element("#print-totals tr")).toHaveCount(expected.totals.length);
  await checkRows(sheet, expected);
  await expect(submit).toBeVisible();
  await expect(submit).toBeEnabled();
  await expect(paper).toBeHidden();
  const [client, content, box] = await dialog.evaluate(node =>
    [node.clientWidth, node.scrollWidth, node.getBoundingClientRect().width]);
  assert.ok(content <= client + 1 && box <= page.viewportSize().width + 1);
  return before;
}

async function refuse(code, tamper = false) {
  const before = await snapshot();
  await open.focus();
  if (tamper) {
    // Change just this reply. The next click uses the original Wasm host.
    await page.evaluate(() => {
      const original = window.expensePrintForm;
      try {
        window.expensePrintForm = (...args) => {
          const reply = original(...args);
          reply.print_form.totals[0].milli++;
          return reply;
        };
        document.getElementById("print-open").click();
      } finally {
        window.expensePrintForm = original;
      }
    });
  } else {
    await page.keyboard.press("Enter");
  }
  await expect(element("#print-title")).toBeFocused();
  await expect(error).toBeVisible();
  await expect(error).toHaveAttribute("data-error", code);
  await expect(error).toHaveText(/\S/);
  await expect(sheet).toBeHidden();
  await expect(element("#print-lines tr, #print-totals tr, #print-page *")).toHaveCount(0);
  await expect(submit).toBeHidden();
  await expect(submit).toBeDisabled();
  await page.emulateMedia({media: "print"});
  await expect(paper).toBeHidden();
  await page.emulateMedia({media: "screen"});
  await close(before);
}

async function printPreview(selected, {multipage = false} = {}) {
  // Observe the command without invoking the host's native print dialog.
  const calls = await page.evaluate(() => {
    const original = window.print;
    let calls = 0;
    try {
      window.print = () => { calls++; };
      document.getElementById("print-submit").click();
      return calls;
    } finally {
      window.print = original;
    }
  });
  assert.equal(calls, 1);
  const normalize = text => text.replace(/\s+/gu, "").toLowerCase();
  const expected = normalize(await sheet.innerText());
  await page.emulateMedia({media: "print"});
  await expect(paper).toBeVisible();
  await expect(element("body > :not(#print-page):visible")).toHaveCount(0);
  await expect(element("#print-page button, #print-page input, #print-page select")).toHaveCount(0);
  await checkRows(paper, selected);
  const label = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--print-page-label"));
  assert.equal(JSON.parse(label), "Накладная " + selected.document + " · Лист ");
  const printed = normalize(await element("body").innerText());
  assert.equal(printed, expected);
  assert.ok(printed.includes(selected.document.toLowerCase()) && printed.includes(selected.scenario_sha256));
  assert.doesNotMatch(printed, /rn-002|draft-print|7,333|33,333|insufficient_stock/);

  // Chromium's Skia writer emits plain page dictionaries. Check each page
  // in memory and let CSS choose the paper size without a PDF path or format.
  const bytes = await page.pdf({preferCSSPageSize: true, printBackground: true, displayHeaderFooter: false});
  const raw = bytes.toString("latin1");
  assert.ok(raw.startsWith("%PDF-") && raw.includes("%%EOF"));
  const pages = raw.match(/\/Type\s*\/Page\b/g)?.length;
  if (multipage) assert.ok(pages >= 2);
  else assert.equal(pages, 1);
  assert.ok(/\/Type\s*\/Font\b/.test(raw));
  const boxes = [...raw.matchAll(/\/MediaBox\s*\[([^\]]+)\]/g)];
  assert.equal(boxes.length, pages);
  const mm = points => Math.round(points * 25.4 / 72 * 10) / 10;
  const sizes = boxes.map(([, box]) => {
    const [left, bottom, right, top] = box.trim().split(/\s+/).map(Number);
    const width_mm = mm(right - left), height_mm = mm(top - bottom);
    assert.ok(Math.abs(width_mm - 210) <= 1 && Math.abs(height_mm - 297) <= 1);
    return {width_mm, height_mm};
  });
  await page.emulateMedia({media: "screen"});
  await expect(sheet).toBeVisible();
  await expect(paper).toBeHidden();
  return {pdf: {pages, paper: "A4", ...sizes[0], bytes: bytes.length}, bytes};
}

async function verifyScenario(expected) {
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.inputValue("#scenario-json")), expected);
  await page.click("#copy-close");
}

async function longInvoice() {
  const totals = Array.from({length: 32}, (_, index) => {
    const n = index + 1;
    return {sku: "LINE-" + String(n).padStart(2, "0"), milli: n * 1000 + n};
  });
  const lines = [...totals].reverse();
  const input = {
    schema: "rentgen.expense/1", warehouse: "SKLAD-01",
    opening: totals.map(({sku}) => ({sku, milli: 100000})),
    commands: [{op: "post", document: "RN-LONG", expected_revision: 0, lines}],
  };
  const buffer = Buffer.from(JSON.stringify(input));
  const expected = {
    schema: "rentgen.expense.print-form/1", warehouse: "SKLAD-01", document: "RN-LONG", revision: 1,
    issued_at: 1, verified_through: 1, scenario_sha256: digest(buffer), lines, totals,
  };
  await page.reload();
  assert.equal(page.viewportSize().width, widths[1]);
  await page.setInputFiles("#file", {name: "long.json", mimeType: "application/json", buffer});
  await expect(history).toHaveCount(1);
  await expect(element("#document")).toHaveValue(expected.document);
  await expect(element("#state")).toHaveText("Проведена");
  const reply = await call(input, 1);
  assert.deepEqual(reply, {ok: true, print_form: expected});

  await element("#document").fill("DRAFT-PRINT");
  await element("#document").blur();
  await expect(element("#state")).toHaveText("Черновик");
  await element("#lines input").first().fill("7,333");
  await select(1);
  const before = await preview(expected);
  const last = element("#print-totals tr").last();
  await expect(last).not.toBeInViewport();
  await last.scrollIntoViewIfNeeded();
  await expect(last).toBeInViewport();
  await expect(submit).toBeInViewport();
  const {pdf, bytes} = await printPreview(expected, {multipage: true});
  await close(before);
  await verifyScenario(input);

  const pdfPath = output("print-long.pdf"), formPath = output("print-long.json");
  writeFileSync(output("print-long-input.json"), buffer, {flag: "wx"});
  writeFileSync(pdfPath, bytes, {flag: "wx"});
  writeFileSync(formPath, JSON.stringify(reply.print_form) + "\n", {flag: "wx"});
  return {
    document: expected.document, lines: lines.length, totals: totals.length, pages: pdf.pages,
    scenario_sha256: expected.scenario_sha256, pdf_sha256: hash(pdfPath), form_sha256: hash(formPath),
  };
}

try {
  await page.goto(url);
  assert.equal(await page.evaluate(() => navigator.onLine), false);
  await expect(open).toBeHidden();
  await page.setInputFiles("#file", fixture);
  await expect(history).toHaveCount(10);
  assert.deepEqual(await call(sample, 9), {ok: true, print_form: golden});
  for (const step of [0, 11, 265]) {
    assert.deepEqual(await call(sample, step), {ok: false, error: "INVALID_STEP"});
  }
  await element("#document").fill("DRAFT-PRINT");
  await element("#document").blur();
  await expect(element("#state")).toHaveText("Черновик");
  await element("#lines input").first().fill("7,333");
  await page.click("#add-line");
  await element("#lines select").last().selectOption("SWITCH");
  await select(9);
  const before = await preview(golden);
  await expect(element("#print-totals tr").last()).toBeInViewport();
  await dialog.screenshot({path: output("print.png")});
  const {pdf} = await printPreview(golden);
  await close(before, false);
  await refuse("CALCULATION_FAILED", true);
  for (const step of [...rejected, ...cancelled, ...reversed]) {
    const code = reversed.includes(step) ? "POSTING_REVERSED" : "NOT_POSTED";
    assert.deepEqual(await call(sample, step), {ok: false, error: code});
    await select(step);
    await refuse(code);
  }
  await verifyScenario(sample);

  // Issue, cancel and reissue a document with two cable lines. A correction
  // in progress must never supply quantities to the saved posting.
  await page.reload();
  await page.setViewportSize({width: widths[1], height: 800});
  const first = {...sample, commands: sample.commands.slice(0, 1)};
  await page.setInputFiles("#file", {
    name: "invoice.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(first)),
  });
  await expect(history).toHaveCount(1);
  await page.click("#correction-open");
  await element("#lines input").first().fill("33,333");
  await close(await preview(form(first, 1, 1, 12500, 4000)));
  await page.click("#correction-discard");
  await page.click("#cancel");
  await expect(history).toHaveCount(2);
  await refuse("NOT_POSTED");
  await select(1);
  await refuse("POSTING_REVERSED");
  await element("#lines input").last().fill("6,25");
  await page.click("#post");
  await expect(history).toHaveCount(3);
  const invoice = first.commands[0];
  const updated = {...first, commands: [
    invoice, sample.commands[7],
    {...invoice, expected_revision: 2, lines: [...invoice.lines.slice(0, 2), {sku: "CABLE", milli: 6250}]},
  ]};
  const reissued = form(updated, 3, 3, 13750, 4000);
  const afterReissue = await preview(reissued);
  await printPreview(reissued);
  await close(afterReissue);
  await select(1);
  await refuse("POSTING_REVERSED");
  await verifyScenario(updated);
  const long = await longInvoice();
  assert.deepEqual(requests, []);
  assert.deepEqual(errors, []);
  const record = {
    schema: 1, scope: "expense-browser-print", source, run, attempt, html, cli, scenario, print_form,
    screenshot: hash(output("print.png")), browser: browser.version(), widths, offline: true,
    requests, errors, native_session: false, issued_at: golden.issued_at, verified_through: golden.verified_through,
    revision: golden.revision, rejected, cancelled, reversed, duplicate_lines_preserved: true,
    reissued_revision: reissued.revision, draft_unchanged: true, scenario_unchanged: true,
    focus_restored: true, print_media_isolated: true, invalid_reply_refused: true, print_command_checked: true, pdf, long,
  };
  writeFileSync(output("print-browser.json"), JSON.stringify(record, null, 2) + "\n", {flag: "wx"});
} catch (error) {
  if (page.url() === url) await page.screenshot({path: output("print-failure.png"), fullPage: true}).catch(() => {});
  throw error;
} finally {
  await context.close();
  await browser.close();
}
