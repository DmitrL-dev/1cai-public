// The CLI output comes from two pinned, independently restored Linux journals.
// The page receives only their public comparison and the synthetic scenario.
import {chromium, expect} from "@playwright/test";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync, writeFileSync} from "node:fs";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";

const output = resolve("output/expense");
const get = name => readFileSync(resolve(output, name));
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const update = JSON.parse(get("warehouse-upgrade.json"));
const replay = JSON.parse(get("verification.json"));
const prior = JSON.parse(readFileSync("docs/product/evidence/expense-fb8fb41.json"));
const html = resolve(output, "rentgen-expense.html");
const url = pathToFileURL(html).href;
const scenario = get("upgrade-scenario.json");
const comparison = get("upgrade-comparison.json");
for (const receipt of [update, replay]) {
  assert.equal(receipt.source, process.env.GITHUB_SHA);
  assert.equal(receipt.run, process.env.GITHUB_RUN_ID);
  assert.equal(receipt.attempt, process.env.GITHUB_RUN_ATTEMPT);
  assert.equal(receipt.cli, hash(get("rentgen-expense")));
  assert.equal(receipt.native_session, false);
}
assert.equal(prior.source, update.previous_source);
assert.equal(replay.html, hash(readFileSync(html)));
assert.equal(hash(scenario), update.scenario_sha256);
assert.equal(hash(comparison), update.comparison_sha256);
const report = JSON.parse(comparison);
assert.equal(report.base_sha256, update.base_sha256);
assert.equal(report.current_sha256, update.current_sha256);
assert.deepEqual(report.missing.map(row => row.step), [2, 3]);
const browser = await chromium.launch({channel: "chromium", chromiumSandbox: true});
try {
  const context = await browser.newContext({offline: true, serviceWorkers: "block", locale: "ru-RU",
    viewport: {width: 1280, height: 960}});
  const page = await context.newPage();
  page.setDefaultTimeout(8000);
  const errors = [], requests = [];
  context.on("request", request => { if (request.url() !== url) requests.push(request.method()); });
  page.on("pageerror", e => errors.push(e.name));
  page.on("console", m => { if (m.type() === "error") errors.push(m.type()); });
  const el = selector => page.locator(selector);
  await page.goto(url);
  assert.equal(await page.evaluate(() => navigator.onLine), false);
  await el("#file").setInputFiles(resolve(output, "upgrade-scenario.json"));
  await expect(el("#history button[data-step]")).toHaveCount(3);
  await el("#correction-open").click();
  await expect(el("#lines input").first()).toBeEditable();
  await el("#lines input").first().fill("3,333");
  await el("#impact-open").click();
  await expect(el("#impact-title")).toBeFocused();
  await expect(el("#impact-after")).toHaveValue("2");
  await el("#impact-file").setInputFiles(resolve(output, "upgrade-comparison.json"));
  await expect(el("#impact-result")).toHaveAttribute("data-state", "verified");
  await expect(el("#impact-after")).toHaveValue("1");
  await expect(el("#impact-base-pin")).toHaveText(update.base_sha256);
  await expect(el("#impact-current-pin")).toHaveText(update.current_sha256);
  await expect(el("#impact-steps li")).toHaveCount(2);
  const balances = await el("#impact-balances tr").evaluateAll(rows =>
    rows.map(r => [r.dataset.sku, Number(r.dataset.current), Number(r.dataset.return)]));
  assert.deepEqual(balances, [
    ["CABLE",5000,107500],["SOCKET",36000,36000],["SWITCH",24000,24000],["DUCT",75000,75000],
  ]);
  await expect(el('#impact-balances tr[data-sku="CABLE"] td')).toHaveText(["5", "107,5", "+102,5"]);
  await el("#impact-trace summary").click();
  await expect(el("#impact-movements tr")).toHaveCount(4);
  await expect(el('#impact-movements tr[data-step="2"][data-origin="1"]')).toHaveCount(2);
  const checked = await page.evaluate(([input, raw]) => window.expenseVerifyComparison(input, raw),
    [JSON.parse(scenario), comparison.toString("utf8")]);
  assert.deepEqual(checked, {ok: true, comparison: report});
  await el("#impact-dialog").evaluate(node => { node.scrollTop = 0; });
  const screen = await page.screenshot({path: resolve(output, "upgrade.png"), animations: "disabled"});
  await page.keyboard.press("Escape");
  await expect(el("#impact-open")).toBeFocused();
  await expect(el("#correction-apply")).toBeVisible();
  await expect(el("#lines input").first()).toBeEditable();
  await expect(el("#lines input").first()).toHaveValue("3,333");
  await el("#copy-open").click();
  assert.deepEqual(JSON.parse(await el("#scenario-json").inputValue()), JSON.parse(scenario));
  await context.close();
  assert.deepEqual(errors, []);
  assert.deepEqual(requests, []);
  const result = {
    schema: 1, scope: "expense-upgrade-browser", source: update.source, run: update.run, attempt: update.attempt,
    previous_source: update.previous_source, previous_cli: update.previous_cli,
    previous_matches_recorded_cli: prior.local.cli === update.previous_cli,
    cli: update.cli, html: replay.html, wasm: replay.wasm, upgrade: hash(get("warehouse-upgrade.json")),
    screenshot: hash(screen), browser: browser.version(), offline: true, requests, balances,
    report_matched: true, focus_restored: true, draft_preserved: true, scenario_unchanged: true,
    native_session: false, backup_bytes_in_browser: false,
  };
  writeFileSync(resolve(output, "upgrade-browser.json"), JSON.stringify(result, null, 2) + "\n", {flag: "wx"});
} finally {
  await browser.close();
}
