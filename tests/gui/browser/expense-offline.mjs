// Separate from the installed Core browser suite. No server, no network and
// no substitute for the library compiled into this exact offline document.
import {chromium, expect} from "@playwright/test";
import assert from "node:assert/strict";
import {execFileSync} from "node:child_process";
import {createHash} from "node:crypto";
import {readFileSync, writeFileSync} from "node:fs";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";

const output = resolve("output/expense");
const pageFile = resolve(output, "rentgen-expense.html");
const url = pathToFileURL(pageFile).href;
const cli = resolve(output, "rentgen-expense");
const fixtures = resolve("rust/posting-core/fixtures");
const scenario = readFileSync(resolve(fixtures, "expense.json"), "utf8");
const expected = JSON.parse(readFileSync(resolve(fixtures, "expected.json")));
const run = raw => JSON.parse(execFileSync(cli, ["run", "-"], {input: raw}));
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const reports = [];
const source = execFileSync("git", ["rev-parse", "HEAD"], {encoding: "utf8"}).trim();
assert.equal(source, process.env.GITHUB_SHA);
assert.deepEqual(expected.scenario, JSON.parse(scenario));
assert.deepEqual(run(scenario), expected);
assert.equal(expected.trace.steps.length, 10);
const html = readFileSync(pageFile, "utf8");
const embedded = html.match(/atob\("([a-zA-Z0-9+/=]+)"\)/);
assert.ok(embedded && !html.includes("unsafe-inline"));
const moduleBytes = Buffer.from(embedded[1], "base64");
assert.equal(hash(moduleBytes), hash(readFileSync(resolve(output, "module.wasm"))));
assert.deepEqual(WebAssembly.Module.imports(new WebAssembly.Module(moduleBytes)), []);
const saved = resolve(output, "saved.json");

async function openOffline(name, width, height, exercise) {
  const browser = await chromium.launch({channel: "chromium", headless: true, chromiumSandbox: true});
  const errors = [];
  const requests = [];
  const context = await browser.newContext({
    viewport: {width, height}, offline: true, acceptDownloads: true,
    serviceWorkers: "block", locale: "ru-RU",
  });
  const page = await context.newPage();
  page.setDefaultTimeout(8000);
  page.on("pageerror", error => errors.push(error.message));
  page.on("console", item => {
    if (item.type() === "error") errors.push(item.text().slice(0, 220));
  });
  context.on("request", request => {
    if (request.url() !== url && !request.url().startsWith("blob:")) requests.push(request.method());
  });
  try {
    await page.goto(url);
    assert.equal(await page.evaluate(() => navigator.onLine), false);
    await expect(page.locator("#lines tr")).toHaveCount(2);
    await expect(page.locator("#warehouse")).toHaveText("SKLAD-01");
    await expect(page.locator("#notice")).toHaveText("");
    const dimensions = () => page.evaluate(() => ({
      client: document.documentElement.clientWidth,
      content: document.documentElement.scrollWidth,
    }));
    const fits = async () => {
      const {client, content} = await dimensions();
      assert.ok(client === width && content <= client, [name, width, client, content].join(" "));
    };
    await fits();
    const summary = await exercise(page, fits);
    await fits();
    assert.deepEqual(requests, []);
    assert.deepEqual(errors, []);
    reports.push({name, width, height, browser: browser.version(), offline: true, requests, ...summary});
  } catch (error) {
    console.error({name, errors, requests});
    await page.screenshot({path: resolve(output, name + "-failure.png"), fullPage: true}).catch(() => {});
    throw error;
  } finally {
    await context.close();
    await browser.close();
  }
}

async function assertStep(page, step) {
  await expect(page.locator("#status")).toHaveAttribute("data-status", step.status);
  for (const [table, rows] of [["balances", step.balances], ["movements", step.movements]]) {
    const actual = await page.locator("#" + table + " tr").evaluateAll(elements => elements.map(row =>
      [row.dataset.sku, Number(row.querySelector("[data-milli]").dataset.milli)]));
    assert.deepEqual(actual, rows.map(item => [item.sku, item.milli ?? item.delta_milli]));
  }
}

await openOffline("desktop", 1440, 950, async (page, fits) => {
  const quantity = page.locator("#lines input").first();
  await page.click("#add-line");
  await expect(page.locator("#lines tr")).toHaveCount(3);
  await page.locator("#lines button").last().click();
  await quantity.fill("0,0009");
  await page.click("#post");
  await expect(page.locator("#history button")).toHaveCount(0);
  await quantity.fill("12,5");
  await page.click("#post");
  await assertStep(page, expected.trace.steps[0]);
  await expect(page.locator("#revision")).toHaveText("1");
  await expect(page.locator("#post")).toBeDisabled();
  await expect(quantity).toBeDisabled();
  await fits();
  await page.evaluate(() => window.scrollTo(0, 0));
  await page.screenshot({path: resolve(output, "invoice.png"), fullPage: true});
  await page.click("#cancel");
  await expect(page.locator("#revision")).toHaveText("2");
  await expect(page.locator("#cancel")).toBeDisabled();
  await assertStep(page, {status: "OK", balances: expected.scenario.opening,
    movements: [{sku: "CABLE", delta_milli: 12500}, {sku: "SOCKET", delta_milli: 4000}]});
  await quantity.fill("121");
  await page.click("#post");
  const denied = {status: "INSUFFICIENT_STOCK", balances: expected.scenario.opening, movements: []};
  await assertStep(page, denied);
  await expect(page.locator("#revision")).toHaveText("2");
  await page.click("#history button[data-step='1']");
  await assertStep(page, expected.trace.steps[0]);
  await page.click("#latest");
  await page.click("#replay");
  await assertStep(page, denied);
  await page.click("#copy-open");
  const raw = await page.inputValue("#scenario-json");
  await page.click("#copy-close");
  const result = run(raw);
  assert.deepEqual(result.trace.steps.map(s => [s.status, s.revision]),
    [["OK", 1], ["OK", 2], ["INSUFFICIENT_STOCK", 2]]);
  const [download] = await Promise.all([page.waitForEvent("download"), page.click("#save")]);
  await download.saveAs(saved);
  assert.equal(readFileSync(saved, "utf8"), raw);
  await page.click("#new");
  await page.click("#confirm-new");
  await expect(page.locator("#history button")).toHaveCount(0);
  await page.setInputFiles("#file", saved);
  await expect(page.locator("#history button")).toHaveCount(3);
  await assertStep(page, denied);
  await page.click("#compare-open");
  const check = async (text, outcome) => {
    await page.fill("#bsl", text);
    await page.click("#compare");
    await expect(page.locator("#comparison")).toHaveAttribute("data-matched", outcome);
  };
  await check(JSON.stringify(result), "true");
  result.trace.steps[1].balances[0].milli++;
  await check(JSON.stringify(result), "false");
  await expect(page.locator("#comparison")).toContainText("$.trace.steps[1].balances[0].milli");
  await page.fill("#bsl", "{}");
  await page.click("#compare");
  await expect(page.locator("#comparison")).toContainText("INVALID_REPORT");
  await page.click("#compare-close");
  await page.setInputFiles("#file", {
    name: "duplicate.json", mimeType: "application/json",
    buffer: Buffer.from(raw.replace("{", '{"warehouse":"WRONG",')),
  });
  await expect(page.locator("#notice")).toContainText("INVALID_SCENARIO");
  await assertStep(page, denied);
  return {steps: 3, saved: hash(raw), invalid_input_preserved: true, compare: ["equal", "different", "invalid"]};
});

await openOffline("phone", 390, 844, async (page, fits) => {
  await page.setInputFiles("#file", saved);
  await expect(page.locator("#history button")).toHaveCount(3);
  await expect(page.locator("#revision")).toHaveText("2");
  await expect(page.locator("#status")).toHaveAttribute("data-status", "INSUFFICIENT_STOCK");
  await fits();
  await page.locator("#lines input").first().fill("0.001");
  await page.click("#post");
  await expect(page.locator("#revision")).toHaveText("3");
  await expect(page.locator("#balances [data-sku='CABLE'] [data-milli='119999']")).toHaveCount(1);
  await page.screenshot({path: resolve(output, "phone.png"), fullPage: true});
  await page.click("#cancel");
  await expect(page.locator("#revision")).toHaveText("4");
  return {reopened: hash(readFileSync(saved)), steps: 5, exact_milli: 119999};
});

await openOffline("fixture", 1024, 820, async page => {
  await page.setInputFiles("#file", resolve(fixtures, "expense.json"));
  await expect(page.locator("#history button")).toHaveCount(10);
  for (let i = 0; i < expected.trace.steps.length; i++) {
    await page.click("#history button[data-step='" + (i + 1) + "']");
    await assertStep(page, expected.trace.steps[i]);
  }
  assert.deepEqual(await page.evaluate(raw => window.expenseRunText(raw), scenario), {ok: true, report: expected});
  await page.click("#compare-open");
  await page.fill("#bsl", JSON.stringify(expected));
  await page.click("#compare");
  await expect(page.locator("#comparison")).toHaveAttribute("data-matched", "true");
  await page.click("#compare-close");
  return {steps: 10, cli_matched: true, manual_report_matched: true};
});

const receipt = {
  schema: 1, source, run: process.env.GITHUB_RUN_ID, attempt: process.env.GITHUB_RUN_ATTEMPT,
  scope: "expense-local-replay", native_session: false,
  html: hash(html), wasm: hash(moduleBytes), cli: hash(readFileSync(cli)),
  scenario: hash(scenario), expected: hash(readFileSync(resolve(fixtures, "expected.json"))),
  reports,
};
writeFileSync(resolve(output, "verification.json"), JSON.stringify(receipt, null, 2) + "\n", {flag: "wx"});
