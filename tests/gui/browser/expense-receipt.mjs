// Compare the offline form with a receipt issued by the independently built CLI.
import {chromium, expect} from "@playwright/test";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync, writeFileSync} from "node:fs";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";

const output = name => resolve("output/expense", name);
const digest = bytes => createHash("sha256").update(bytes).digest("hex");
const hash = path => digest(readFileSync(path));
const file = output("rentgen-expense.html");
const url = pathToFileURL(file).href;
const fixture = resolve("rust/posting-core/fixtures/expense.json");
const scenario = JSON.parse(readFileSync(fixture, "utf8"));
const moduleFile = "integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl";
const raw = readFileSync(output("replay-receipt.json"), "utf8");
const cli = JSON.parse(raw);
const {source, run, attempt, html, client_module, replay_receipt, scenario: inputHash} =
  JSON.parse(readFileSync(output("verification.json"), "utf8"));
assert.equal(source, process.env.GITHUB_SHA);
assert.equal(run, process.env.GITHUB_RUN_ID);
assert.equal(attempt, process.env.GITHUB_RUN_ATTEMPT);
assert.equal(html, hash(file));
assert.equal(inputHash, hash(fixture));
assert.equal(client_module, hash(moduleFile));
assert.equal(replay_receipt, digest(raw));
assert.equal(cli.application.source_sha256, client_module);
assert.equal(cli.decisions[5], 93);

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
const dialog = element("#receipt-dialog");
const issued = element("#receipt-json");
const input = element("#receipt-input");
const result = element("#receipt-result");
const history = element("#receipt-history summary");
const details = element("#receipt-details summary");
const draft = () => element("#invoice input, #invoice select").evaluateAll(fields =>
  fields.map(field => [field.value, field.disabled]));

async function checkCleared() {
  await expect(result).toHaveText("");
  assert.equal(await result.getAttribute("data-matched"), null);
  assert.equal(await result.getAttribute("data-error"), null);
}

async function openReceipt() {
  await element("#receipt-open").press("Enter");
  await expect(dialog).toBeVisible();
  await expect(element("#receipt-title")).toBeFocused();
  await checkCleared();
  await expect(issued).toBeVisible();
  assert.equal(await issued.evaluate(node => node.readOnly), true);
  return JSON.parse(await issued.inputValue());
}

async function verify(text, error) {
  await input.fill(text);
  await checkCleared();
  await element("#receipt-verify").press("Enter");
  await expect(result).toHaveAttribute("data-matched", String(!error));
  if (error) {
    await expect(result).toHaveAttribute("data-error", error);
    await expect(result).toHaveAttribute("data-tone", "error");
  } else {
    await expect(result).toContainText("совпадает с повторным расчётом");
    assert.equal(await result.getAttribute("data-error"), null);
  }
}

async function checkWidth(width) {
  const boxes = await page.evaluate(() => [
    document.documentElement, ...document.querySelectorAll(
      "#receipt-dialog, .receipt-overview, .receipt-records, #receipt-hashes, .receipt-exchange"),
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
  const empty = await openReceipt();
  assert.deepEqual(empty.decisions, []);
  await history.press("Enter");
  await expect(element("#receipt-empty")).toBeVisible();
  await expect(element("#receipt-steps li")).toHaveCount(0);
  await verify(JSON.stringify(empty));
  await page.keyboard.press("Escape");
  await expect(element("#receipt-open")).toBeFocused();
  await checkCleared();

  await page.setInputFiles("#file", fixture);
  await expect(element("#history button")).toHaveCount(10);
  await element("#lines input").first().fill("1000");
  const rejected = element("#history button[data-step='6']");
  await rejected.click();
  const before = await draft();
  assert.deepEqual(await openReceipt(), cli);
  await expect(input).toHaveValue("");
  await expect(element("#receipt-document")).toHaveText("РасходнаяНакладная");
  await expect(element("#receipt-register")).toHaveText("ОстаткиТоваров");
  await expect(element("#receipt-model")).toHaveText("rentgen.expense.model/1");
  await expect(element("#receipt-warehouse")).toHaveText(scenario.warehouse);
  await expect(element("#receipt-counts")).toContainText("Шагов 10 / 64 · Отказов 5");
  await history.press("Enter");
  await expect(element("#receipt-opening")).toContainText("CABLE × 120");
  const rows = element("#receipt-steps li");
  assert.deepEqual(await rows.evaluateAll(items => items.map(item =>
    [Number(item.dataset.step), item.querySelector("code").textContent, Number(item.dataset.line)])),
    scenario.commands.map((cmd, i) => [i + 1, cmd.document, cli.decisions[i]]));
  await expect(rows.nth(5)).toHaveAttribute("data-status", "INSUFFICIENT_STOCK");
  await expect(rows.nth(5)).toContainText("CABLE × 60 · CABLE × 50");
  await expect(rows.nth(5)).toContainText("Недостаточно товара");
  await expect(rows.nth(5)).toContainText("BSL · стр. 93");
  await details.press("Enter");
  await expect(element("#receipt-limits")).toContainText("от 1 до 32 строк");
  await expect(element("#receipt-hashes dd")).toHaveText([
    cli.application.model_sha256, client_module, cli.scenario_sha256, cli.report_sha256, cli.register_sha256,
  ]);
  await checkWidth(widths[0]);
  await details.press("Enter");
  await element("#receipt-select").press("Enter");
  await expect(issued).toBeFocused();
  assert.ok(await issued.evaluate(node => node.selectionStart === 0 && node.selectionEnd === node.value.length));
  await verify(raw);
  await rows.nth(5).evaluate(row => row.scrollIntoView({block: "center"}));
  await dialog.screenshot({path: output("receipt.png")});

  // Duplicate keys would pass if the form parsed and re-serialized the pasted JSON.
  const duplicate = raw.replace(/"max_commands"\s*:\s*64/, '"max_commands":64,"max_commands":64');
  assert.notEqual(duplicate, raw);
  await verify(duplicate, "INVALID_RECEIPT");
  await verify(JSON.stringify({...cli, schema: "future/2"}), "UNSUPPORTED_RECEIPT");
  const decisions = [...cli.decisions];
  decisions[5]++;
  await verify(JSON.stringify({...cli, decisions}), "RECEIPT_MISMATCH");
  const changed = JSON.parse(raw);
  changed.application.model.register.name = "OTHER_REGISTER";
  // Use the typed CLI order for this digest. Browser JSON key order is immaterial.
  changed.application.model_sha256 = digest(JSON.stringify(changed.application.model));
  await verify(JSON.stringify(changed), "RECEIPT_MISMATCH");
  assert.ok(!(await dialog.textContent()).includes("OTHER_REGISTER"));
  assert.deepEqual(JSON.parse(await issued.inputValue()), cli);
  const boundary = raw + " ".repeat(65536 - Buffer.byteLength(raw));
  await verify(boundary);
  await verify(boundary + " ", "INVALID_RECEIPT");
  await expect(result).toContainText("64 КиБ");
  await verify(await issued.inputValue());
  await page.click("#receipt-close");
  await checkCleared();
  assert.deepEqual(await draft(), before);
  await expect(rejected).toHaveAttribute("aria-current", "step");
  await expect(element("#status")).toHaveAttribute("data-status", "INSUFFICIENT_STOCK");
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.inputValue("#scenario-json")), scenario);
  await page.click("#copy-close");

  await page.setViewportSize({width: widths[1], height: 800});
  await page.click("#post");
  await expect(element("#history button")).toHaveCount(11);
  await expect(element("#status")).toHaveAttribute("data-status", "INSUFFICIENT_STOCK");
  const extended = await openReceipt();
  assert.notEqual(extended.scenario_sha256, cli.scenario_sha256);
  assert.deepEqual(extended.decisions, [...cli.decisions, 93]);
  await history.press("Enter");
  await details.press("Enter");
  await checkWidth(widths[1]);
  await verify(raw, "RECEIPT_MISMATCH");
  await verify(JSON.stringify(extended));
  await checkWidth(widths[1]);
  await page.keyboard.press("Escape");
  await expect(element("#receipt-open")).toBeFocused();
  await checkCleared();
  assert.deepEqual(errors, []);
  assert.deepEqual(requests, []);
  const record = {
    schema: 1, scope: "expense-browser-receipt", source, run, attempt, html, client_module,
    scenario: inputHash, replay_receipt, screenshot: hash(output("receipt.png")),
    browser: browser.version(), widths, offline: true, requests, native_session: false,
    steps: cli.decisions.length, rejection_step: 6, decision: cli.decisions[5], empty_history: true,
    draft_preserved: true, changed_model_rejected: true, changed_decision_rejected: true,
    duplicate_rejected: true, limit_bytes: 65536,
    changed_history_rejected: true, corrected_receipt_matched: true,
  };
  writeFileSync(output("receipt-browser.json"), JSON.stringify(record, null, 2) + "\n", {flag: "wx"});
} catch (error) {
  console.error({errors, requests});
  await page.screenshot({path: output("receipt-failure.png"), fullPage: true}).catch(() => {});
  throw error;
} finally {
  await context.close();
  await browser.close();
}
