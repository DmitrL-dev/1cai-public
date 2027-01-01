// Separate from the installed Core browser suite. No server, no network and
// no substitute for the library compiled into this exact offline document.
import {chromium, expect} from "@playwright/test";
import {exerciseImpact} from "./expense-impact.mjs";
import {checkReturnExample, checkReturnLinks, checkStockRule, checkTrial} from "./expense-trial.mjs";
import {pasteWorkspace, reopenWorkspace, saveEditedWorkspace} from "./expense-workspace.mjs";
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
const workbook = readFileSync(resolve(output, "Workbook.bsl"), "utf8");
const explanation = JSON.parse(readFileSync(resolve(output, "explanation.json"), "utf8"));
const recording = JSON.parse(readFileSync(resolve(output, "debug.json"), "utf8"));
const register = JSON.parse(readFileSync(resolve(output, "register.json"), "utf8"));
const trialInput = readFileSync(resolve(fixtures, "trial.json"));
const trialBytes = readFileSync(resolve(output, "trial.json"));
const trialExpected = JSON.parse(trialBytes);
const trialCopy = readFileSync(resolve(output, "trial-copy.json"));
const ruleBytes = readFileSync(resolve(output, "stock-rule.json"));
const stockRule = JSON.parse(ruleBytes);
const stockRegisterBytes = readFileSync(resolve(output, "stock-register.json"));
const stockRegister = JSON.parse(stockRegisterBytes);
const stockStepsBytes = readFileSync(resolve(output, "stock-steps.jsonl"));
const stockSteps = stockStepsBytes.toString("utf8").trimEnd().split("\n").map(row => JSON.parse(row));
assert.deepEqual(stockStepsBytes, Buffer.concat([6, 7, 10].map(step =>
  execFileSync(cli, ["compare-stock-step", "-", String(step)], {input: trialCopy, timeout: 10000}))));
const stockPathsBytes = readFileSync(resolve(output, "stock-paths.jsonl"));
const stockPaths = stockPathsBytes.toString("utf8").trimEnd().split("\n").map(row => JSON.parse(row));
assert.deepEqual(stockPathsBytes, Buffer.concat([6, 7, 10].map(step =>
  execFileSync(cli, ["compare-stock-path", "-", String(step)], {input: trialCopy, timeout: 10000}))));
assert.deepEqual(stockPaths.map(p => p.comparison), stockSteps);
assert.deepEqual(execFileSync(cli, ["compare-stock-register", "-"], {input: trialCopy, timeout: 10000}), stockRegisterBytes);
assert.deepEqual(stockRegister.rule, stockRule);
assert.deepEqual(stockRegister.original, JSON.parse(execFileSync(cli, ["register", "-", "0", "10"],
  {input: trialCopy, timeout: 10000})));
assert.deepEqual(stockRegister.edited, register);
assert.deepEqual(stockRegister.reversal_changes, [{step: 10, document: "RN-002", original: 6, edited: 7}]);
assert.deepEqual(execFileSync(cli, ["compare-stock-rule", "-"], {input: trialCopy, timeout: 10000}), ruleBytes);
assert.equal(stockRule.scenario_sha256, hash(trialCopy));
assert.deepEqual(stockRule.first.edited, expected.trace.steps[5]);
assert.deepEqual(stockRule.first.original.movements, trialExpected.steps[0].after.movements);
const returnExample = (() => {
  const path = resolve(fixtures, "stock-links.json");
  const input = readFileSync(path);
  const trial = execFileSync(cli, ["trial", path, "-"], {
    input: JSON.stringify({step: 2, line: 1, new_milli: 8000}), timeout: 10000,
  });
  const copy = execFileSync(cli, ["trial-copy", path, "-"], {input: trial, timeout: 10000});
  const variant = JSON.parse(input);
  variant.commands[1].lines[0].milli = 8000;
  assert.deepEqual(JSON.parse(copy), variant);
  assert.equal(JSON.stringify(variant), copy.toString("utf8"));
  return {input, copy};
})();
const workspaceInput = readFileSync(resolve(fixtures, "workspace.json"));
const workspace = readFileSync(resolve(output, "workspace.json"), "utf8");
const advanceHistory = readFileSync(resolve(output, "advance-history.json"));
const advanced = readFileSync(resolve(output, "advanced-workspace.json"), "utf8");
assert.deepEqual(JSON.parse(advanced), {...JSON.parse(workspace), scenario:JSON.parse(advanceHistory)});
assert.deepEqual(execFileSync(cli, ["advance-workspace", "-", resolve(output,"advance-history.json")],
  {input:workspace, timeout:10000}), Buffer.from(advanced));
assert.equal(workspace, JSON.stringify(JSON.parse(workspaceInput)));
assert.deepEqual(JSON.parse(workspace).scenario, expected.scenario);
assert.deepEqual(execFileSync(cli, ["workspace", "-"], {input: workspaceInput, timeout:10000}), Buffer.from(workspace));
assert.equal(hash(trialCopy), trialExpected.trial_sha256);
const adjusted = structuredClone(expected.scenario);
adjusted.commands[5].lines[2].milli = 47500;
assert.deepEqual(JSON.parse(trialCopy), adjusted);
assert.deepEqual(execFileSync(cli, ["trial-copy", resolve(fixtures, "expense.json"), "-"],
  {input: trialBytes, timeout: 10000}), trialCopy);
assert.deepEqual(JSON.parse(trialInput), {step: 6, line: 3, new_milli: 47500});
assert.deepEqual(trialExpected, JSON.parse(readFileSync(resolve(fixtures, "trial-expected.json"))));
assert.deepEqual(execFileSync(cli, ["trial", resolve(fixtures, "expense.json"), "-"],
  {input: trialInput, timeout: 10000}), trialBytes);
const queryInput = readFileSync(resolve(fixtures, "query.json"));
const queryBytes = readFileSync(resolve(output, "query.json"));
const query = JSON.parse(queryBytes);
const printBytes = readFileSync(resolve(output, "print-form.json"));
const printForm = JSON.parse(printBytes);
assert.deepEqual(execFileSync(cli, ["query", resolve(fixtures, "expense.json"), "-"],
  {input: queryInput, timeout: 10000}), queryBytes);
// The cancellation at step 8 restores the original issue from step 1.
assert.deepEqual(query, {
  schema: "rentgen.expense.rows/1", warehouse: "SKLAD-01", table: "Обороты", after: 6, through: 8,
  columns: [
    {name: "Товар", kind: "sku"}, {name: "НачальныйОстаток", kind: "milli"},
    {name: "Расход", kind: "milli"}, {name: "Возврат", kind: "milli"},
    {name: "КонечныйОстаток", kind: "milli"},
  ],
  rows: [["CABLE", 107500, 7500, 12500, 112500]],
});
const clientModule = readFileSync(resolve("integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl"));
const appBytes = readFileSync(resolve(output, "application.json"));
const replayBytes = readFileSync(resolve(output, "replay-receipt.json"));
const descriptor = JSON.parse(appBytes);
const replayReceipt = JSON.parse(replayBytes);
// Independently hash each typed CLI object in its emitted field order.
// The order of properties in a browser object is not part of the contract.
const typed = JSON.parse(readFileSync(resolve(output, "actual.json")));
const digestTyped = value => hash(JSON.stringify(value));
assert.deepEqual(typed, expected);
assert.equal(descriptor.schema, "rentgen.expense.application/1");
assert.equal(descriptor.model.schema, "rentgen.expense.model/1");
assert.equal(descriptor.model_sha256, digestTyped(descriptor.model));
assert.equal(descriptor.source_sha256, hash(clientModule));
assert.equal(stockRule.source_sha256, hash(clientModule));
const condition = "Если Пара.Значение > Остатки[Пара.Ключ] Тогда";
const alternate = condition.replace(" > ", " >= ");
assert.equal(stockRule.original, condition);
assert.equal(stockRule.edited, alternate);
assert.equal(clientModule.toString("utf8").split(condition).length, 2);
assert.equal(stockRule.edited_sha256, hash(Buffer.from(clientModule.toString("utf8").replace(condition, alternate))));
assert.deepEqual(replayReceipt, {
  schema: "rentgen.expense.replay-receipt/1", application: descriptor,
  scenario_sha256: digestTyped(typed.scenario), report_sha256: digestTyped(typed),
  register_sha256: digestTyped(register), decisions: explanation.decisions,
});
const correctionBytes = readFileSync(resolve(output, "correction-journal.json"));
const correction = JSON.parse(correctionBytes);
assert.equal(correction.source, source);
assert.equal(correction.run, process.env.GITHUB_RUN_ID);
assert.equal(correction.attempt, process.env.GITHUB_RUN_ATTEMPT);
assert.equal(correction.cli, hash(readFileSync(cli)));
assert.equal(correction.native_session, false);
const prefix = readFileSync(resolve(output, "before-correction.json"));
const change = readFileSync(resolve(fixtures, "correction.json"));
const corrected = readFileSync(resolve(output, "corrected.json"));
assert.equal(correction.prefix_sha256, hash(prefix));
assert.equal(correction.change_sha256, hash(change));
assert.equal(correction.corrected_sha256, hash(corrected));
assert.equal(correction.receipt.base_sha256, digestTyped(JSON.parse(prefix)));
assert.equal(correction.receipt.scenario_sha256, digestTyped(JSON.parse(corrected).scenario));
assert.deepEqual(JSON.parse(corrected).trace.steps.slice(1),
  [correction.receipt.cancel.step, correction.receipt.post.step]);
const moduleLines = clientModule.toString("utf8").split(/\r?\n/);
const start = moduleLines.indexOf("// rentgen.expense.logic.begin") + 1;
const end = moduleLines.indexOf("// rentgen.expense.logic.end");
assert.ok(start > 0 && end > start);
assert.deepEqual(explanation.source, {
  first_line: start + 1, text: moduleLines.slice(start, end).join("\n"), sha256: hash(clientModule),
});
assert.deepEqual(explanation.report, expected);
assert.equal(explanation.matched, true);
assert.equal(explanation.path, null);
assert.equal(explanation.decisions.length, expected.trace.steps.length);
for (const [i, step] of expected.trace.steps.entries()) {
  const line = explanation.decisions[i];
  assert.ok(line > start && line <= end);
  assert.equal(moduleLines[line - 1].trim(), 'Возврат "' + step.status + '";');
}

// Parse a deliberately tiny, closed set of generated statements. This test
// neither evaluates arbitrary BSL nor claims that a host can execute the form.
function unpackWorkbook(source) {
  const lines = source.split("\n");
  let i = 0;
  const requireLine = text => assert.equal(lines[i++], text);
  requireLine("\ufeff&НаКлиенте");
  requireLine("Процедура ПриОткрытии(Отказ)");
  requireLine("    Части = Новый Массив;");
  let count = 0;
  while (lines[i]?.startsWith("    Фрагмент")) {
    requireLine("    Фрагмент" + count++ + "(Части);");
  }
  assert.ok(count > 0);
  requireLine('    РентгенHTML = СтрСоединить(Части, "");');
  requireLine("КонецПроцедуры");
  const result = [];
  for (let part = 0; part < count; part++) {
    requireLine("");
    requireLine("&НаКлиенте");
    requireLine("Процедура Фрагмент" + part + "(Части)");
    let rows = 0;
    while (lines[i]?.startsWith("    Части.Добавить(")) {
      const row = lines[i++];
      assert.ok(++rows <= 96 && row.length < 1024);
      if (row === "    Части.Добавить(Символы.ПС);") result.push("\n");
      else {
        const literal = row.match(/^    Части\.Добавить\("((?:""|[^"\r\n])*)"\);$/u);
        assert.ok(literal);
        result.push(literal[1].replaceAll('""', '"'));
      }
    }
    assert.ok(rows > 0);
    requireLine("КонецПроцедуры");
  }
  assert.deepEqual(lines.slice(i), [""]);
  return result.join("");
}
const unpacked = unpackWorkbook(workbook);
assert.equal(hash(unpacked), hash(html));
assert.throws(() => unpackWorkbook(workbook.replace("Фрагмент0(Части);", "Фрагмент1(Части);")));
assert.throws(() => unpackWorkbook(workbook + "unexpected\n"));
assert.throws(() => unpackWorkbook(workbook.replace("Символы.ПС", "Вызвать()")));

async function openOffline(name, width, height, exercise) {
  const unavailable = name === "no-js" || name === "no-wasm";
  const browser = await chromium.launch({channel: "chromium", headless: true, chromiumSandbox: true});
  const errors = [];
  const requests = [];
  const context = await browser.newContext({
    viewport: {width, height}, offline: true, acceptDownloads: true,
    serviceWorkers: "block", locale: "ru-RU", javaScriptEnabled: name !== "no-js",
  });
  if (name === "no-wasm") {
    await context.addInitScript(() => Object.defineProperty(window, "WebAssembly", {value: undefined}));
  }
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
    if (name !== "workbook-html") await page.goto(url);
    assert.equal(await page.evaluate(() => navigator.onLine), false);
    if (!unavailable && name !== "workbook-html") {
      await expect(page.locator("#lines tr")).toHaveCount(2);
      await expect(page.locator("#warehouse")).toHaveText("SKLAD-01");
      await expect(page.locator("#notice")).toHaveText("");
    }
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

async function keepWorkOnEnter(page, selector) {
  await page.click("#new");
  const field = page.locator(selector);
  await field.focus();
  try {
    // Consecutive downs without a keyup generate actual auto-repeat events.
    for (let i = 0; i < 6; i++) await page.keyboard.down("Enter");
  } finally {
    await page.keyboard.up("Enter");
  }
  await expect(page.locator("#new-dialog")).toBeVisible();
  await expect(field).toBeFocused();
  await expect(page.locator("#new-dialog p")).toContainText("«Начать заново»");
  await page.keyboard.press("Escape");
  await expect(page.locator("#new-dialog")).toBeHidden();
}

async function correctDuringRead(page) {
  // A freshly opened posting has no other edits. The correction itself must
  // protect the user's input, even when the scenario came from disk.
  const file = page.locator("#file");
  await file.setInputFiles(resolve(output, "before-correction.json"));
  await expect(page.locator("#history button")).toHaveCount(1);
  const gate = await file.evaluateHandle(input => {
    let bytes, release;
    const delivery = new Promise(resolve => { release = resolve; });
    input.addEventListener("change", () => {
      const selected = input.files[0];
      const read = selected.arrayBuffer.bind(selected);
      selected.arrayBuffer = () => {
        delete selected.arrayBuffer;
        bytes = read();
        return delivery;
      };
    }, {capture: true, once: true});
    return {
      text: async () => new TextDecoder().decode(await bytes),
      finish: async () => { release(await bytes); await delivery; },
    };
  });
  const last = page.locator("#lines input").last();
  try {
    await file.setInputFiles(resolve(fixtures, "expense.json"));
    await expect(page.locator("#open")).toBeDisabled();
    // The file read succeeds. Delay only the delivery of these exact bytes.
    assert.equal(await gate.evaluate(read => read.text()), scenario);
    await page.click("#correction-open");
    await expect(page.locator("#open")).toBeEnabled();
    await expect(file).toHaveValue("");
    await last.fill("107,5");
    await gate.evaluate(read => read.finish());
  } finally {
    await gate.dispose();
  }
  await expect(page.locator("#replace-dialog")).toBeHidden();
  await expect(last).toHaveValue("107,5");
  await keepWorkOnEnter(page, "#new-warehouse");
  await expect(page.locator("#correction-apply")).toBeEnabled();
  await expect(last).toHaveValue("107,5");
  await expect(page.locator("#history button")).toHaveCount(1);
  await assertStep(page, expected.trace.steps[0]);
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.inputValue("#scenario-json")), JSON.parse(prefix));
  await page.click("#copy-close");
  await page.click("#correction-discard");
  await expect(last).toHaveValue("5");
}

async function inspectStep(page, index, status, expectedLine) {
  const button = page.locator("#inspect-open");
  await button.focus();
  await button.press("Enter");
  const dialog = page.locator("#inspect-dialog");
  await expect(dialog).toBeVisible();
  await expect(page.locator("#inspect-title")).toHaveText("Разбор шага " + (index + 1));
  await expect(page.locator("#inspect-title")).toBeFocused();
  await expect(page.locator("#inspect-status")).toHaveAttribute("data-status", status);
  await expect(page.locator("#inspect-match")).toHaveAttribute("data-matched", "true");
  await expect(page.locator("#inspect-sha256")).toHaveText(hash(clientModule));
  await expect(page.locator("#inspect-line")).toHaveText(String(expectedLine));
  const selected = page.locator("#inspect-source mark[aria-current='true']");
  await expect(selected).toHaveAttribute("data-line", String(expectedLine));
  assert.equal(await selected.textContent(), moduleLines[expectedLine - 1]);
  assert.ok(await page.locator("#inspect-source [data-line]").count() <= 7);
  assert.ok(await dialog.evaluate(node => node.scrollWidth <= node.clientWidth + 1));
  const toggle = page.locator("#source-toggle");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  if (index === 5) {
    await dialog.screenshot({path: resolve(output, "decision.png")});
    await toggle.press("Enter");
    await expect(toggle).toHaveAttribute("aria-expanded", "true");
    assert.equal(await page.locator("#inspect-source").textContent(), explanation.source.text);
    assert.equal(await selected.textContent(), moduleLines[expectedLine - 1]);
  }
  if (index % 2) await page.keyboard.press("Escape");
  else await page.click("#inspect-close");
  await expect(dialog).toBeHidden();
  await expect(button).toBeFocused();
}

await openOffline("desktop", 1440, 950, async (page, fits) => {
  await expect(page.locator("#inspect-open")).toBeHidden();
  const quantity = page.locator("#lines input").first();
  await page.click("#add-line");
  await expect(page.locator("#lines tr")).toHaveCount(3);
  await page.locator("#lines button").last().click();
  await quantity.fill("17,25");
  await keepWorkOnEnter(page, '#opening input[data-sku="CABLE"]');
  await expect(quantity).toHaveValue("17,25");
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
  await inspectStep(page, 2, denied.status, explanation.decisions[5]);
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
  await inspectStep(page, 3, "OK", explanation.decisions[0]);
  await page.click("#cancel");
  await expect(page.locator("#revision")).toHaveText("4");
  return {reopened: hash(readFileSync(saved)), steps: 5, exact_milli: 119999};
});

await openOffline("fixture", 1024, 820, async page => {
  await correctDuringRead(page);
  await page.setInputFiles("#file", resolve(fixtures, "expense.json"));
  await expect(page.locator("#history button")).toHaveCount(10);
  for (let i = 0; i < expected.trace.steps.length; i++) {
    await page.click("#history button[data-step='" + (i + 1) + "']");
    await assertStep(page, expected.trace.steps[i]);
    await inspectStep(page, i, expected.trace.steps[i].status, explanation.decisions[i]);
    await assertStep(page, expected.trace.steps[i]);
  }
  assert.deepEqual(await page.evaluate(raw => window.expenseRunText(raw), scenario), {ok: true, report: expected});
  assert.deepEqual(await page.evaluate(data => window.expenseInspect(data), expected.scenario), {ok: true, ...explanation});
  assert.deepEqual(await page.evaluate(data => window.expenseDebug(data, 6), expected.scenario), {ok: true, ...recording});
  assert.deepEqual(await page.evaluate(data => window.expenseRegister(data, 0, 10), expected.scenario), {ok: true, register});
  const printStep = step => page.evaluate(([data, n]) => window.expensePrintForm(data, n), [expected.scenario, step]);
  assert.deepEqual(await printStep(9), {ok: true, print_form: printForm});
  assert.deepEqual(await printStep(1), {ok: false, error: "POSTING_REVERSED"});
  for (const step of [6, 8]) assert.deepEqual(await printStep(step), {ok: false, error: "NOT_POSTED"});
  const ask = raw => page.evaluate(([data, text]) => window.expenseQuery(data, text), [expected.scenario, raw]);
  const request = JSON.parse(queryInput);
  const replace = fields => JSON.stringify({...request, ...fields});
  assert.deepEqual(await ask(queryInput.toString("utf8")), {ok: true, result: query});
  assert.deepEqual(await ask(replace({parameters: {Документ: "RN-001"}})),
    {ok: false, error: "INVALID_QUERY_PARAMETER"});
  assert.deepEqual(await ask(replace({text: "ВЫБРАТЬ Товар ИЗ Архив", parameters: {}})),
    {ok: false, error: "UNKNOWN_QUERY_TABLE"});
  assert.deepEqual(await ask(replace({parameters: {Товар: "FUSE"}})), {ok: true, result: {...query, rows: []}});
  for (const range of [[null, 1], ["1", 2], [0, 2.5], [0, 11], [2, 1], [-1, 1], [0, 266]]) {
    assert.deepEqual(await page.evaluate(([data, pair]) => window.expenseRegister(data, ...pair), [expected.scenario, range]),
      {ok: false, error: "INVALID_RANGE"});
  }
  for (const bad of [null, 0, 1.5, "1", 11, 65, 262]) {
    assert.deepEqual(await printStep(bad), {ok: false, error: "INVALID_STEP"});
    assert.deepEqual(await page.evaluate(([data, step]) => window.expenseDebug(data, step), [expected.scenario, bad]),
      {ok: false, error: "INVALID_STEP"});
  }
  assert.deepEqual(await page.evaluate(data => window.expenseInspect(data), expected),
    {ok: false, error: "INVALID_SCENARIO"});
  await page.click("#compare-open");
  await page.fill("#bsl", JSON.stringify(expected));
  await page.click("#compare");
  await expect(page.locator("#comparison")).toHaveAttribute("data-matched", "true");
  await page.click("#compare-close");
  return {steps: 10, cli_matched: true, manual_report_matched: true, decisions: explanation.decisions,
    print_matched: true, print_reversed_refused: true, print_unposted_refused: true,
    query_matched: true, query_parameter_refused: true, query_table_refused: true, query_empty_distinct: true};
});

// Exercise the exact HTML extracted from the BSL module in a new page with
// scripts isolated from the parent. No client, SDK or native execution here.
await openOffline("workbook-html", 1280, 970, async page => {
  await page.evaluate(markup => {
    const frame = document.createElement("iframe");
    frame.setAttribute("sandbox", "allow-scripts");
    frame.width = "960";
    frame.height = "860";
    frame.srcdoc = markup;
    document.body.replaceChildren(frame);
  }, unpacked);
  const frame = page.frameLocator("iframe");
  await expect(page.locator("iframe")).toHaveAttribute("sandbox", "allow-scripts");
  await expect(frame.locator("#lines tr")).toHaveCount(2);
  await expect(frame.locator("form, [type=submit], [autofocus]")).toHaveCount(0);
  await frame.locator("#lines input").first().fill("17,25");
  await frame.locator("#example-refusal").press("Enter");
  await expect(frame.locator("#replace-cancel")).toBeFocused();
  await expect(frame.locator("#advance-history")).toBeHidden();
  await frame.locator("#replace-cancel").click();
  await expect(frame.locator("#lines input").first()).toHaveValue("17,25");
  await frame.locator("#example-refusal").click();
  await frame.locator("#replace-confirm").click();
  await expect(frame.locator("#debug-event")).toHaveValue("24");
  await expect(frame.locator("#debug-line")).toHaveText("92");
  await expect(frame.locator("#debug-feedback")).toContainText("Не хватает 2,5 м.");
  await frame.locator("#inspect-close").click();
  await frame.locator("#copy-open").click();
  assert.deepEqual(JSON.parse(await frame.locator("#scenario-json").inputValue()), expected.scenario);
  await frame.locator("#copy-close").click();
  await frame.locator("#new").click();
  await frame.locator("#confirm-new").click();
  await expect(frame.locator("#history button")).toHaveCount(0);
  await checkReturnExample(frame, returnExample.input, returnExample.copy.toString("utf8"));
  await frame.locator("#new").click();
  await frame.locator("#confirm-new").click();
  await expect(frame.locator("#history button")).toHaveCount(0);
  await frame.locator("#new").click();
  await frame.locator("#new-warehouse").fill("TEST-ENTER");
  await frame.locator("#new-warehouse").press("Enter");
  await expect(frame.locator("#warehouse")).toHaveText("TEST-ENTER");
  await frame.locator("#lines input").first().press("Enter");
  await expect(frame.locator("#revision")).toHaveText("1");
  await expect(frame.locator("#history button")).toHaveCount(1);
  await frame.locator("#new").click();
  await frame.locator("#confirm-new").click();
  await expect(frame.locator("#warehouse")).toHaveText("SKLAD-01");
  await expect(frame.locator("#history button")).toHaveCount(0);
  await frame.locator("#post").click();
  await expect(frame.locator("#revision")).toHaveText("1");
  await frame.locator("#copy-open").click();
  const current = await frame.locator("#scenario-json").inputValue();
  assert.equal(run(current).trace.steps[0].balances[0].milli, 107500);
  await frame.locator("#paste-mode").click();
  await frame.locator("#paste-json").fill('{"schema":null}');
  await frame.locator("#paste-open").click();
  await expect(frame.locator("#paste-result")).toContainText("INVALID_SCENARIO");
  await frame.locator("#paste-json").fill(scenario);
  await frame.locator("#paste-open").click();
  await expect(frame.locator("#replace-cancel")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(frame.locator("#replace-dialog")).toBeHidden();
  await expect(frame.locator("#paste-open")).toBeFocused();
  await expect(frame.locator("#paste-json")).toHaveValue(scenario);
  await frame.locator("#export-mode").click();
  await expect(frame.locator("#scenario-json")).toHaveValue(current);
  await frame.locator("#paste-mode").click();
  await frame.locator("#paste-open").click();
  await frame.locator("#replace-confirm").click();
  await expect(frame.locator("#copy-dialog")).not.toBeVisible();
  await expect(frame.locator("#history button")).toHaveCount(10);
  for (const name of ["inspect", "register", "impact"]) {
    const open = frame.locator("#" + name + "-open");
    await open.press("Enter");
    await expect(frame.locator("#" + name + "-title")).toBeFocused();
    if (name === "impact") {
      await frame.locator("#impact-after").selectOption("6");
      await expect(frame.locator("#impact-result")).toHaveAttribute("data-state", "preview");
      await expect(frame.locator("#impact-steps li")).toHaveCount(4);
      await expect(frame.locator('#impact-movements tr[data-step="8"][data-origin="1"]')).toHaveCount(2);
    }
    await page.keyboard.press("Escape");
    await expect(frame.locator("#" + name + "-dialog")).toBeHidden();
    await expect(open).toBeFocused();
  }
  const rejectedStep = frame.locator("#history button[data-step='6']");
  await rejectedStep.click();
  await frame.locator("#inspect-open").press("Enter");
  await frame.locator("#trial-open").press("Enter");
  await expect(frame.locator("#trial-title")).toBeFocused();
  await frame.locator("#trial-fit").press("Enter");
  await expect(frame.locator("#trial-quantity")).toHaveValue("47,5");
  await frame.locator("#trial-quantity").press("Enter");
  await expect(frame.locator("#trial-steps > li")).toHaveCount(3);
  await expect(frame.locator('#trial-steps > li[data-step="7"]')).toHaveAttribute("data-after", "STALE_REVISION");
  await expect(frame.locator('#trial-steps > li[data-step="10"]')).toContainText("Отменяет шаг 6");
  await expect(frame.locator("#trial-save")).toBeHidden();
  await checkStockRule(frame, stockRule, stockRegister, trialCopy.toString("utf8"), stockSteps, stockPaths);
  await frame.locator("#trial-show").press("Enter");
  await expect(frame.locator("#trial-json")).toBeFocused();
  await expect(frame.locator("#trial-json")).toHaveValue(trialCopy.toString("utf8"));
  await page.keyboard.press("Escape");
  await expect(frame.locator("#trial-dialog")).toBeHidden();
  await expect(frame.locator("#trial-open")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(frame.locator("#inspect-open")).toBeFocused();
  await expect(rejectedStep).toHaveAttribute("aria-current", "step");
  await frame.locator("#copy-open").press("Enter");
  await frame.locator("#export-mode").click();
  assert.deepEqual(JSON.parse(await frame.locator("#scenario-json").inputValue()), expected.scenario);
  await frame.locator("#copy-close").click();
  await frame.locator("#history button[data-step='1']").click();
  await expect(frame.locator("#history-note")).toContainText("RN-002");
  await frame.locator("#latest").click();
  await frame.locator("#copy-open").click();
  assert.deepEqual(JSON.parse(await frame.locator("#scenario-json").inputValue()), expected.scenario);
  await frame.locator("#copy-close").click();
  await frame.locator("#compare-open").click();
  await expect(frame.locator("#bsl")).toBeFocused();
  await frame.locator("#bsl").fill(JSON.stringify(expected));
  await frame.locator("#compare").click();
  await expect(frame.locator("#comparison")).toHaveAttribute("data-matched", "true");
  await frame.locator("#compare-close").click();
  await frame.locator("#lines input").first().fill("2,125");
  const work = await pasteWorkspace(frame, workspace, advanced, true);
  return {...work, example: true, example_cancelled: true, returns_example: true, workspace: hash(workspace), steps: 10, text_transfer: true, native_session: false, html: hash(unpacked),
    sandbox: "allow-scripts", focus_checked: ["replace", "inspect", "register", "impact", "trial", "compare"],
    trial_history_intact: true, trial_copy: hash(trialCopy), stock_rule: hash(ruleBytes),
    stock_register: hash(stockRegisterBytes), stock_steps: hash(stockStepsBytes), stock_paths: hash(stockPathsBytes), local_actions: ["new-key", "post-key", "new-click", "post-click"]};
});

await openOffline("narrow", 360, 800, async (page, fits) => {
  const sku = "X".repeat(32);
  const input = {
    schema: "rentgen.expense/1", warehouse: "W".repeat(32),
    opening: [{sku, milli: 999999999999}],
    commands: [{document: "N".repeat(32), op: "post", expected_revision: 0,
      lines: [{sku, milli: 999999999999}]}],
  };
  const raw = JSON.stringify(input);
  await page.setInputFiles("#file", {name: "large.json", mimeType: "application/json", buffer: Buffer.from(raw)});
  await expect(page.locator("#history button")).toHaveCount(1);
  await expect(page.locator("#balances [data-milli='0']")).toHaveCount(1);
  await expect(page.locator("#document-full")).toHaveText(input.commands[0].document);
  await inspectStep(page, 0, "OK", explanation.decisions[0]);
  await fits();
  await page.click("#cancel");
  await expect(page.locator("#balances [data-milli='999999999999']")).toHaveCount(1);
  await expect(page.locator("#history button")).toHaveCount(2);
  return {steps: 2, restored_milli: 999999999999, code_length: sku.length};
});

for (const name of ["no-js", "no-wasm"]) {
  await openOffline(name, 390, 844, async page => {
    await expect(page.locator("#notice")).toBeVisible();
    await expect(page.locator("#notice")).toContainText("Расчёт недоступен");
    for (const selector of ["#post", "#open", "#save", "#workspace-open", "#cancel"]) {
      await expect(page.locator(selector)).toBeHidden();
    }
    return {steps: 0, warning_visible: true, actions_hidden: true};
  });
}

for (const [name, width, height] of [["impact", 1280, 940], ["impact-narrow", 360, 800]]) {
  await openOffline(name, width, height, async page => {
    const summary = await exerciseImpact(page);
    const screenshot = await page.screenshot({path: resolve(output, name + ".png"), animations: "disabled"});
    return {...summary, screenshot: hash(screenshot)};
  });
}

let downloadedTrial;
for (const [name, width, height] of [["trial", 1280, 960], ["trial-narrow", 360, 800]]) {
  await openOffline(name, width, height, async (page, fits) => {
    downloadedTrial = await checkTrial(page, {fits, scenario: expected.scenario, expected: trialExpected,
      copyBytes: trialCopy, rule: stockRule, stockRegister, stockSteps, stockPaths, output, narrow: width === 360});
    return {steps: expected.trace.steps.length, affected: trialExpected.steps.map(row => row.step),
      stock_rule: hash(ruleBytes), stock_rule_screen: hash(readFileSync(resolve(output, name.replace("trial", "stock-rule") + ".png"))),
      stock_register: hash(stockRegisterBytes), stock_steps: hash(stockStepsBytes), stock_paths: hash(stockPathsBytes),
      stock_return_screen: hash(readFileSync(resolve(output, name.replace("trial", "stock-return") + ".png"))),
      trial_copy: hash(downloadedTrial), history_intact: true, draft_intact: true, boundary_milli: [47500, 47501],
      screenshot: hash(readFileSync(resolve(output, name + ".png")))};
  });
}

// Open the actual browser download in a new offline process and compare each
// visible step with both native calculations. No browser storage is shared.
await openOffline("trial-reopened", 1024, 820, async page => {
  assert.deepEqual(downloadedTrial, trialCopy);
  const replayed = run(downloadedTrial);
  assert.deepEqual(JSON.parse(execFileSync(cli, ["run-bsl", "-"], {input: downloadedTrial})), replayed);
  await page.setInputFiles("#file", {name: "rentgen-SKLAD-01-trial-6.json",
    mimeType: "application/json", buffer: downloadedTrial});
  await expect(page.locator("#history button")).toHaveCount(10);
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.locator("#scenario-json").inputValue()), replayed.scenario);
  await page.click("#copy-close");
  for (const [i, step] of replayed.trace.steps.entries()) {
    await page.click('#history button[data-step="' + (i + 1) + '"]');
    await assertStep(page, step);
  }
  const ledger = await page.evaluate(data => window.expenseRegister(data, 0, 10), replayed.scenario);
  assert.equal(ledger.ok, true);
  const last = ledger.register.movements.filter(item => item.step === 10);
  assert.deepEqual(last.map(item => item.reverses_step), [6, 6]);
  assert.deepEqual(last.map(({sku, delta_milli}) => ({sku, delta_milli})),
    trialExpected.steps.at(-1).after.movements);
  return {steps: replayed.trace.steps.length, trial_copy: hash(downloadedTrial),
    selected: replayed.trace.steps[5].status, next: replayed.trace.steps[6].status,
    reverses: last.map(item => item.reverses_step)};
});

await openOffline("stock-links", 1024, 820, async page => {
  const {input, copy} = returnExample;
  const raw = execFileSync(cli, ["compare-stock-register", "-"], {input: copy, timeout: 10000});
  const books = JSON.parse(raw);
  assert.equal(books.rule.scenario_sha256, hash(copy));
  assert.deepEqual(books.rule.movement_changes, [2, 4, 6, 7, 8, 9]);
  assert.deepEqual(books.reversal_changes, [
    {step: 5, document: "RN-002", original: 2, edited: 4},
    {step: 8, document: "RN-004", original: null, edited: 7},
    {step: 9, document: "RN-003", original: 6, edited: null},
  ]);
  const returned = book => book.movements.filter(m => m.step === 5).map(m => [m.delta_milli, m.reverses_step]);
  assert.deepEqual(returned(books.original), [[8000, 2]]);
  assert.deepEqual(returned(books.edited), [[8000, 4]]);
  await checkReturnLinks(page, input, copy.toString("utf8"), books);
  writeFileSync(resolve(output, "stock-links.json"), input, {flag: "wx"});
  writeFileSync(resolve(output, "stock-links-register.json"), raw, {flag: "wx"});
  return {scenario: hash(input), trial_copy: hash(copy), stock_register: hash(raw),
    links: books.reversal_changes, history_intact: true};
});

await openOffline("stock-links-narrow", 360, 800, async (page, fits) => {
  const {input, copy} = returnExample;
  let screenshot, stepScreen, pathScreen;
  await checkReturnExample(page, input, copy.toString("utf8"), {confirm: true, capture: async () => {
    await fits();
    const result = page.locator("#stock-rule-result");
    assert.ok(await result.evaluate(node => node.scrollWidth <= node.clientWidth));
    screenshot = hash(await page.screenshot({path: resolve(output, "stock-links-narrow.png"), animations: "disabled"}));
  }, captureStep: async () => {
    await fits();
    stepScreen = hash(await page.screenshot({path: resolve(output, "stock-step-narrow.png"), animations: "disabled"}));
  }, capturePath: async () => {
    await fits();
    pathScreen = hash(await page.screenshot({path: resolve(output, "stock-path-narrow.png"), animations: "disabled"}));
  }});
  assert.ok(screenshot && stepScreen && pathScreen && stepScreen !== pathScreen);
  return {scenario: hash(input), trial_copy: hash(copy), screenshot, step_screen:stepScreen, path_screen:pathScreen, history_intact: true,
    cancelled_intact: true, confirmed: true, focus_on_reversal: true};
});

let downloadedWorkspace;
for (const [name, width, height] of [["workspace", 1280, 940], ["workspace-narrow", 360, 800]]) {
  await openOffline(name, width, height, async (page, fits) => {
    let screenshot;
    const capture = async () => {
      screenshot = hash(await page.screenshot({path:resolve(output, name + ".png"), animations:"disabled"}));
    };
    let choice;
    const captureChoice = async () => {
      await fits();
      choice = hash(await page.screenshot({path:resolve(output, name + "-choice.png"), animations:"disabled"}));
    };
    const result = await saveEditedWorkspace(page, {
      raw:workspace, sample:expected.scenario, fits, capture, advanced, captureChoice,
    });
    downloadedWorkspace = result.bytes;
    return {steps:10, drafts:2, inspected:6, correction_revision:3, invalid_input_preserved:true,
      history_intact:true, workspace:hash(downloadedWorkspace), screenshot, choice, advance:result.advance};
  });
}

await openOffline("workspace-reopened", 1024, 820, async page => {
  assert.deepEqual(downloadedWorkspace, Buffer.from(workspace));
  return {...await reopenWorkspace(page, downloadedWorkspace), workspace:hash(downloadedWorkspace)};
});

const receipt = {
  schema: 1, source, run: process.env.GITHUB_RUN_ID, attempt: process.env.GITHUB_RUN_ATTEMPT,
  scope: "expense-local-replay", native_session: false,
  html: hash(html), wasm: hash(moduleBytes), cli: hash(readFileSync(cli)),
  workbook: hash(workbook), client_module: hash(clientModule),
  notices: hash(readFileSync(resolve(output, "NOTICES.txt"))),
  explanation: hash(readFileSync(resolve(output, "explanation.json"))),
  debug: hash(readFileSync(resolve(output, "debug.json"))),
  register: hash(readFileSync(resolve(output, "register.json"))),
  query_input: hash(queryInput), query: hash(queryBytes), print_form: hash(printBytes),
  trial_input: hash(trialInput), trial: hash(trialBytes), trial_copy: hash(trialCopy), stock_rule: hash(ruleBytes),
  stock_register: hash(stockRegisterBytes), stock_steps: hash(stockStepsBytes), stock_paths: hash(stockPathsBytes), workspace_input: hash(workspaceInput), workspace: hash(workspace),
  advance_history: hash(advanceHistory), advanced_workspace: hash(advanced),
  application: hash(appBytes), replay_receipt: hash(replayBytes),
  correction_journal: hash(correctionBytes), prefix: hash(prefix), change: hash(change), corrected: hash(corrected),
  scenario: hash(scenario), expected: hash(readFileSync(resolve(fixtures, "expected.json"))),
  reports,
};
writeFileSync(resolve(output, "verification.json"), JSON.stringify(receipt, null, 2) + "\n", {flag: "wx"});
