// Exercise the shipped form and its embedded Wasm. No server or substitute ledger.
import {chromium, expect} from "@playwright/test";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync, writeFileSync} from "node:fs";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";

const output = name => resolve("output/expense", name);
const hash = path => createHash("sha256").update(readFileSync(path)).digest("hex");
const file = output("rentgen-expense.html");
const url = pathToFileURL(file).href;
const fixture = resolve("rust/posting-core/fixtures/expense.json");
const sample = JSON.parse(readFileSync(fixture, "utf8"));
const {source, run, attempt, html, scenario: inputHash, client_module} =
  JSON.parse(readFileSync(output("verification.json"), "utf8"));
assert.equal(source, process.env.GITHUB_SHA);
assert.equal(run, process.env.GITHUB_RUN_ID);
assert.equal(attempt, process.env.GITHUB_RUN_ATTEMPT);
assert.equal(html, hash(file));
assert.equal(inputHash, hash(fixture));
assert.equal(client_module, hash("integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl"));

const widths = [1280, 360];
const requests = [];
const errors = [];
const browser = await chromium.launch({channel: "chromium", headless: true, chromiumSandbox: true});
const context = await browser.newContext({
  offline: true, serviceWorkers: "block", locale: "ru-RU", viewport: {width: widths[0], height: 1024},
});
const page = await context.newPage();
page.setDefaultTimeout(10000);
context.on("request", request => {
  if (request.url() !== url) requests.push(request.resourceType());
});
page.on("websocket", () => requests.push("websocket"));
page.on("pageerror", error => errors.push(error.name));
page.on("console", item => { if (item.type() === "error") errors.push("console.error"); });

const element = selector => page.locator(selector);
const history = element("#history button");
const number = element("#document");
const quantity = element("#lines input").first();
const open = element("#correction-open");
const apply = element("#correction-apply");
const failure = element("#correction-error");
const rows = () => element("#lines tr").evaluateAll(items => items.map(row =>
  [row.querySelector("select").value, row.querySelector("input").value]));
const stock = selector => element(selector + " tr").evaluateAll(items => items.map(row =>
  [row.dataset.sku, Number(row.querySelector("[data-milli]").dataset.milli)]));
const scenarioFile = scenario => ({
  name: "invoice.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(scenario)),
});

async function exportScenario() {
  await page.click("#copy-open");
  const scenario = JSON.parse(await page.inputValue("#scenario-json"));
  await page.click("#copy-close");
  return scenario;
}

async function reopen(scenario) {
  await page.reload();
  await expect(history).toHaveCount(0);
  await page.setInputFiles("#file", scenarioFile(scenario));
  await expect(history).toHaveCount(scenario.commands.length);
}

async function chooseDocument(code) {
  await number.fill(code);
  await number.blur();
}

async function edit() {
  await open.press("Enter");
  await expect(quantity).toBeFocused();
  await expect(number).toBeDisabled();
  await expect(element("#post")).toBeDisabled();
  await expect(element("#cancel")).toBeDisabled();
  await expect(element("#correction-note")).toBeVisible();
  await expect(apply).toBeEnabled();
  await expect(failure).toHaveText("");
}

async function committed(revision, issued, balance) {
  await expect(history).toHaveCount(revision);
  await expect(element("#revision")).toHaveText(String(revision));
  await expect(element("#state")).toHaveText("Проведена");
  await expect(element("#status")).toHaveAttribute("data-status", "OK");
  assert.deepEqual(await stock("#movements"), [["CABLE", -issued], ["SOCKET", -4000]]);
  assert.deepEqual(await stock("#balances"), [
    ["CABLE", balance], ["SOCKET", 36000], ["SWITCH", 24000], ["DUCT", 75000],
  ]);
}

async function turnover(counts, cable, movements) {
  await element("#register-open").press("Enter");
  await expect(element("#register-result")).toBeVisible();
  await expect(element("#register-posted, #register-cancelled, #register-rejected")).toHaveText(counts.map(String));
  assert.deepEqual(await element('#register-balances [data-sku="CABLE"] td').evaluateAll(cells =>
    cells.map(cell => Number(cell.dataset.milli))), cable);
  assert.deepEqual(await element("#register-movements tr").evaluateAll(items => items.map(row => [
    Number(row.dataset.step), row.dataset.op, Number(row.querySelector("[data-milli]").dataset.milli),
    Number(row.querySelector("button[data-origin]")?.dataset.origin) || null,
  ])), movements);
  await page.keyboard.press("Escape");
  await expect(element("#register-dialog")).toBeHidden();
}

async function checkWidth(width) {
  const boxes = await page.evaluate(() => [
    document.documentElement, ...document.querySelectorAll(
      "#invoice, #invoice .actions, .fields, .goods, #correction-note:not([hidden]), #correction-error:not(:empty)"),
  ].map(node => [node.id || node.className, node.clientWidth, node.scrollWidth]));
  assert.equal(boxes[0][1], width);
  for (const [name, client, content] of boxes) {
    assert.ok(client > 0 && content <= client + 1, [name, client, content].join(" "));
  }
}

try {
  await page.goto(url);
  assert.equal(await page.evaluate(() => navigator.onLine), false);
  await expect(element("form, [type=submit], [autofocus]")).toHaveCount(0);
  await expect(open).toBeHidden();
  await page.click("#post");
  await committed(1, 12500, 107500);
  const original = await exportScenario();
  const invoice = original.commands[0];
  assert.deepEqual(original.opening, sample.opening);
  assert.deepEqual(invoice, {
    op: "post", document: "RN-001", expected_revision: 0,
    lines: [{sku: "CABLE", milli: 12500}, {sku: "SOCKET", milli: 4000}],
  });
  await chooseDocument("DRAFT");
  await expect(open).toBeHidden();
  await quantity.fill("8,");
  await page.click("#add-line");
  const draft = await rows();
  await chooseDocument(invoice.document);
  await edit();
  assert.deepEqual(await rows(), [["CABLE", "12,5"], ["SOCKET", "4"]]);
  await quantity.fill("12,50");
  await apply.click();
  await expect(failure).toContainText("Строки не изменились");
  await quantity.fill("0,0001");
  await apply.click();
  await expect(quantity).toBeFocused();
  await quantity.fill("121");
  await quantity.press("Enter");
  await expect(failure).toHaveAttribute("data-error", "INSUFFICIENT_STOCK");
  await expect(failure).toContainText("История и остатки не изменились");
  await committed(1, 12500, 107500);
  assert.deepEqual(await exportScenario(), original);
  await turnover([1, 0, 0], [120000, 12500, 0, 107500], [[1, "post", -12500, null]]);
  await expect(quantity).toHaveValue("121");
  await checkWidth(widths[0]);

  // 115 m exceeds the current 107.5 m. Only the return within the pair makes it possible.
  await quantity.fill("115");
  await expect(failure).toHaveText("");
  await apply.click();
  await committed(3, 115000, 5000);
  await expect(open).toBeFocused();
  await expect(quantity).toBeDisabled();
  await expect(element("#notice")).toContainText("Накладная исправлена");
  const corrected = await exportScenario();
  assert.deepEqual(corrected.commands, [
    invoice, {op: "cancel", document: invoice.document, expected_revision: 1, lines: []},
    {...invoice, expected_revision: 2, lines: [{sku: "CABLE", milli: 115000}, invoice.lines[1]]},
  ]);
  await turnover([2, 1, 0], [120000, 127500, 12500, 5000], [
    [1, "post", -12500, null], [2, "cancel", 12500, 1], [3, "post", -115000, null],
  ]);
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.screenshot({path: output("correction.png"), fullPage: true});
  await chooseDocument("DRAFT");
  assert.deepEqual(await rows(), draft);
  await chooseDocument(invoice.document);
  await expect(quantity).toHaveValue("115");

  await page.setViewportSize({width: widths[1], height: 800});
  await reopen(corrected);
  await committed(3, 115000, 5000);
  await page.click('#history button[data-step="1"]');
  await edit();
  await expect(quantity).toHaveValue("115");
  await quantity.fill("121");
  await apply.click();
  await expect(failure).toHaveAttribute("data-error", "INSUFFICIENT_STOCK");
  await checkWidth(widths[1]);
  await page.setInputFiles("#file", scenarioFile(original));
  await expect(element("#replace-cancel")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(quantity).toHaveValue("121");
  await page.click("#add-line");
  await element("#lines button").first().click();
  await element("#correction-discard").press("Enter");
  await expect(open).toBeFocused();
  await expect(number).toBeEnabled();
  await expect(element('#history button[data-step="1"]')).toHaveAttribute("aria-current", "step");
  assert.deepEqual(await rows(), [["CABLE", "115"], ["SOCKET", "4"]]);
  assert.deepEqual(await exportScenario(), corrected);
  await page.click("#replay");
  await committed(3, 115000, 5000);
  await checkWidth(widths[1]);

  // The latest attempts are rejected. Recover the original lines, including both cable rows.
  await reopen({...sample, commands: sample.commands.slice(0, 3)});
  await expect(element("#status")).toHaveAttribute("data-status", "ALREADY_POSTED");
  await edit();
  assert.deepEqual(await rows(), [["SOCKET", "4"], ["CABLE", "7,5"], ["CABLE", "5"]]);
  await element("#lines input").last().fill("6");
  await element("#lines input").last().press("Enter");
  await expect(history).toHaveCount(5);
  await expect(element("#revision")).toHaveText("3");
  assert.deepEqual((await exportScenario()).commands.at(-1).lines,
    [{sku: "SOCKET", milli: 4000}, {sku: "CABLE", milli: 7500}, {sku: "CABLE", milli: 6000}]);
  await checkWidth(widths[1]);

  const nearLimit = n => ({...original, commands: [invoice, ...Array(n - 1).fill(sample.commands[2])]});
  await reopen(nearLimit(62));
  await edit();
  await quantity.fill("115");
  await apply.click();
  await expect(history).toHaveCount(64);
  await expect(element("#limit")).toBeVisible();
  await expect(open).toBeDisabled();
  await reopen(nearLimit(63));
  await expect(open).toBeDisabled();
  await expect(element("#correction-limit")).toBeVisible();
  await expect(element("#cancel")).toBeEnabled();
  await page.click("#cancel");
  await expect(history).toHaveCount(64);
  await expect(element("#revision")).toHaveText("2");
  await expect(open).toBeHidden();
  await checkWidth(widths[1]);

  // The form prevents these requests. Check the raw host boundary against the same embedded module.
  const change = {
    warehouse: original.warehouse, document: invoice.document, expected_revision: 1,
    lines: corrected.commands.at(-1).lines,
  };
  const raw = JSON.stringify(change);
  for (const [scenario, input, error] of [
    [corrected, raw, "STALE_REVISION"],
    [original, JSON.stringify({...change, warehouse: "OTHER"}), "WAREHOUSE_MISMATCH"],
    [original, JSON.stringify({...change, document: "NEW", expected_revision: 0}), "NOT_POSTED"],
    [original, JSON.stringify({...change, lines: [{sku: "FUSE", milli: 1}]}), "UNKNOWN_SKU"],
    [original, raw.replace("{", '{"expected_revision":1,'), "INVALID_CORRECTION"],
    [original, raw + " ".repeat(16384), "INVALID_CORRECTION"],
    [nearLimit(63), raw, "HISTORY_FULL"],
  ]) {
    const result = await page.evaluate(([source, request]) => window.expenseCorrect(source, request),
      [JSON.stringify(scenario), input]);
    assert.deepEqual(result, {ok: false, error});
  }

  assert.deepEqual(errors, []);
  assert.deepEqual(requests, []);
  const record = {
    schema: 1, scope: "expense-browser-correction", source, run, attempt, html, client_module,
    scenario: inputHash, screenshot: hash(output("correction.png")), browser: browser.version(),
    widths, offline: true, requests, errors, native_session: false,
    rejected_milli: 121000, preserved_revision: 1, preserved_balance_milli: 107500,
    corrected_milli: 115000, corrected_revision: 3, closing_milli: 5000, commands: corrected.commands,
    turnover_checked: true, reopened: true, draft_preserved: true, discard_preserved: true,
    duplicate_lines_preserved: true, history_limits: [62, 63, 64],
  };
  writeFileSync(output("correction-browser.json"), JSON.stringify(record, null, 2) + "\n", {flag: "wx"});
} catch (error) {
  console.error({errors, requests});
  await page.screenshot({path: output("correction-failure.png"), fullPage: true}).catch(() => {});
  throw error;
} finally {
  await context.close();
  await browser.close();
}
