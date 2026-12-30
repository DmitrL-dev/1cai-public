// Reconcile the offline form with the Linux CLI record and fixed interval examples.
import {chromium, expect} from "@playwright/test";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync, writeFileSync} from "node:fs";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";

const output = name => resolve("output/expense", name);
const json = path => JSON.parse(readFileSync(path, "utf8"));
const hash = path => createHash("sha256").update(readFileSync(path)).digest("hex");
const file = output("rentgen-expense.html");
const url = pathToFileURL(file).href;
const fixture = resolve("rust/posting-core/fixtures/expense.json");
const scenario = json(fixture);
const golden = json(output("register.json"));
const {source, run, attempt, html, scenario: inputHash, register: registerHash} = json(output("verification.json"));
assert.equal(source, process.env.GITHUB_SHA);
assert.equal(run, process.env.GITHUB_RUN_ID);
assert.equal(attempt, process.env.GITHUB_RUN_ATTEMPT);
assert.equal(html, hash(file));
assert.equal(inputHash, hash(fixture));
assert.equal(registerHash, hash(output("register.json")));
const opening = scenario.opening.map(item => [item.sku, item.milli, 0, 0, item.milli]);
const full = [
  ["CABLE", 120000, 22500, 20000, 117500], ["SOCKET", 40000, 10000, 4000, 34000],
  ["SWITCH", 24000, 3000, 3000, 24000], ["DUCT", 75000, 15000, 15000, 75000],
];
const middle = [
  ["CABLE", 107500, 7500, 12500, 112500], ["SOCKET", 36000, 0, 4000, 40000],
  ["SWITCH", 24000, 3000, 0, 21000], ["DUCT", 75000, 15000, 0, 60000],
];
const cableMoves = [
  [7, "RN-002", "Рев. 1", "post", -7500, null],
  [8, "RN-001", "Рев. 2", "cancel", 12500, 1],
];

const widths = [1280, 360];
const browser = await chromium.launch({channel: "chromium", headless: true, chromiumSandbox: true});
const context = await browser.newContext({
  viewport: {width: widths[0], height: 960}, locale: "ru-RU", offline: true, serviceWorkers: "block",
});
const page = await context.newPage();
page.setDefaultTimeout(10000);
const requests = [];
const errors = [];
context.on("request", request => {
  if (request.url() !== url) requests.push(request.resourceType());
});
page.on("websocket", () => requests.push("websocket"));
page.on("pageerror", error => errors.push(error.name));
page.on("console", item => { if (item.type() === "error") errors.push("console.error"); });
const element = selector => page.locator(selector);
const dialog = element("#register-dialog");
const after = element("#register-after");
const through = element("#register-through");
const radio = sku => element('#register-balances input[value="' + sku + '"]');
const draft = () => element("#invoice input, #invoice select").evaluateAll(fields =>
  fields.map(field => [field.value, field.disabled]));

async function openRegister() {
  await element("#register-open").press("Enter");
  await expect(dialog).toBeVisible();
  await expect(element("#register-result")).toBeVisible();
  await expect(element("#register-error")).toBeHidden();
}

async function totals(left, right, counts, rows) {
  await expect(after).toHaveValue(String(left));
  await expect(through).toHaveValue(String(right));
  const counters = element("#register-posted, #register-cancelled, #register-rejected");
  await expect(counters).toHaveText(counts.map(String));
  const balances = await element("#register-balances tr").evaluateAll(items =>
    items.map(row => [row.dataset.sku, ...Array.from(row.cells).slice(1).map(cell => Number(cell.dataset.milli))]));
  assert.deepEqual(balances, rows);
}

async function movements(sku, records) {
  await expect(radio(sku)).toBeChecked();
  await expect(element("#register-product")).toHaveText(sku);
  const rows = await element("#register-movements tr").evaluateAll(items => items.map(row => [
    Number(row.querySelector("button[data-step]").dataset.step), row.querySelector("code").textContent,
    row.querySelector(".sku").textContent, row.dataset.op, Number(row.querySelector("[data-milli]").dataset.milli),
    Number(row.querySelector("button[data-origin]")?.dataset.origin) || null,
  ]));
  assert.deepEqual(rows, records);
  await expect(element("#register-empty")).toBeVisible({visible: !records.length});
}

async function checkWidth(width) {
  const boxes = await page.evaluate(() => [
    document.documentElement, ...document.querySelectorAll("#register-dialog, .register-table, .register-range"),
  ].map(node => [node.id || node.className, node.clientWidth, node.scrollWidth]));
  assert.equal(boxes[0][1], width);
  for (const [name, client, content] of boxes) {
    assert.ok(client > 0 && content <= client + 1, [name, client, content].join(" "));
  }
}

async function follow(link, step, delta, before) {
  await element("#register-movements " + link).press("Enter");
  await expect(dialog).toBeHidden();
  const entry = element('#history button[data-step="' + step + '"]');
  await expect(entry).toBeFocused();
  await expect(entry).toHaveAttribute("aria-current", "step");
  await expect(element("#movements [data-sku='CABLE'] [data-milli]")).toHaveAttribute("data-milli", String(delta));
  await expect(element("#history button")).toHaveCount(10);
  assert.deepEqual(await draft(), before);
}

try {
  await page.goto(url);
  assert.equal(await page.evaluate(() => navigator.onLine), false);
  await openRegister();
  await totals(0, 0, [0, 0, 0], opening);
  await movements("CABLE", []);
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await page.setInputFiles("#file", fixture);
  await expect(element("#history button")).toHaveCount(10);
  const result = await page.evaluate(input => window.expenseRegister(input, 0, 10), scenario);
  assert.deepEqual(result, {ok: true, register: golden});
  for (const range of [[-1, 0], [8, 6], [0, 11]]) {
    const invalid = await page.evaluate(args => window.expenseRegister(...args), [scenario, ...range]);
    assert.deepEqual(invalid, {ok: false, error: "INVALID_RANGE"});
  }

  // Keep an unsaved change in RN-002 while visiting movements of RN-001.
  await element("#lines input").first().fill("3,333");
  await element("#lines select").nth(1).selectOption("SOCKET");
  await expect(element("#lines input").first()).toHaveValue("3,333");
  await expect(element("#lines select").nth(1)).toHaveValue("SOCKET");
  const before = await draft();
  await openRegister();
  await totals(0, 10, [3, 2, 5], full);
  await movements("CABLE", golden.movements.filter(move => move.sku === "CABLE").map(move =>
    [move.step, move.document, "Рев. " + move.revision, move.op, move.delta_milli, move.reverses_step]));
  await after.selectOption("6");
  await through.selectOption("8");
  await totals(6, 8, [1, 1, 0], middle);
  await movements("CABLE", cableMoves);
  await expect(element("#register-period")).toHaveText("Шаги 7–8");
  await expect(element("#register-movements .origin-note")).toHaveText("до интервала");
  await expect(element("#register-balances [data-sku='CABLE'] td")).toHaveText(["107,5", "7,5", "12,5", "112,5"]);
  await checkWidth(widths[0]);
  await dialog.screenshot({path: output("register.png")});
  await follow("button[data-step='8']", 8, 12500, before);
  await openRegister();
  await totals(6, 8, [1, 1, 0], middle);
  await follow("button[data-origin='1']", 1, -12500, before);
  await openRegister();
  await radio("CABLE").press("ArrowDown");
  await movements("SOCKET", [[8, "RN-001", "Рев. 2", "cancel", 4000, 1]]);
  await after.selectOption("8");
  await totals(8, 8, [0, 0, 0], middle.map(([sku, , , , closing]) => [sku, closing, 0, 0, closing]));
  await movements("SOCKET", []);
  await page.click("#register-all");
  await after.selectOption("1");
  await through.selectOption("6");
  await totals(1, 6, [0, 0, 5], middle.map(([sku, initial]) => [sku, initial, 0, 0, initial]));
  await movements("SOCKET", []);
  await page.click("#register-all");
  await totals(0, 10, [3, 2, 5], full);
  await radio("DUCT").check();
  await movements("DUCT", [[7, "RN-002", "Рев. 1", "post", -15000, null], [10, "RN-002", "Рев. 2", "cancel", 15000, 7]]);
  await page.click("#register-close");

  await page.setViewportSize({width: widths[1], height: 800});
  await openRegister();
  await expect(radio("DUCT")).toBeChecked();
  await after.selectOption("6");
  await through.selectOption("8");
  await radio("CABLE").check();
  await totals(6, 8, [1, 1, 0], middle);
  await movements("CABLE", cableMoves);
  await checkWidth(widths[1]);
  await follow("button[data-origin='1']", 1, -12500, before);
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.inputValue("#scenario-json")), scenario);
  await page.click("#copy-close");
  assert.deepEqual(requests, []);
  assert.deepEqual(errors, []);
  const receipt = {
    schema: 1, scope: "expense-browser-register", source, run, attempt, html, scenario: inputHash,
    register: registerHash, screenshot: hash(output("register.png")),
    browser: browser.version(), widths, offline: true, requests, native_session: false,
    intervals: [[0, 0], [0, 10], [6, 8], [8, 8], [1, 6]], reversal: [8, 1],
    scenario_unchanged: true, draft_unchanged: true,
  };
  writeFileSync(output("register-browser.json"), JSON.stringify(receipt, null, 2) + "\n", {flag: "wx"});
} catch (error) {
  console.error({errors, requests});
  await page.screenshot({path: output("register-failure.png"), fullPage: true}).catch(() => {});
  throw error;
} finally {
  await context.close();
  await browser.close();
}
