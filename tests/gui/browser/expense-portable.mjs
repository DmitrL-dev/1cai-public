// Reopen the exact Linux artifact on a separate runner. No server or native CLI.
import {chromium, expect, firefox, webkit} from "@playwright/test";
import {pasteWorkspace} from "./expense-workspace.mjs";
import {checkReturnExample, checkStockRule} from "./expense-trial.mjs";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync, writeFileSync} from "node:fs";
import {resolve} from "node:path";
import {machine, networkInterfaces} from "node:os";
import {pathToFileURL} from "node:url";

const engine = process.argv[2];
const engines = new Map([["chromium", chromium], ["firefox", firefox], ["webkit", webkit]]);
assert.ok(process.argv.length === 3 && engines.has(engine), "Expected chromium, firefox or webkit");
// All Mac profiles exercise the same Linux-built HTML in hosted Chromium.
const macHosts = new Map([
  ["macos-26", ["ARM64", "arm64", "arm64"]],
  ["macos-15", ["ARM64", "arm64", "arm64"]],
  ["macos-15-intel", ["X64", "x64", "x86_64"]],
]);
const macProfile = process.platform === "darwin" || process.env.RUNNER_OS === "macOS" ||
  macHosts.has(process.env.HOST_LABEL);
if (macProfile) {
  assert.equal(engine, "chromium");
  assert.equal(process.env.GITHUB_ACTIONS, "true");
  assert.equal(process.env.RUNNER_ENVIRONMENT, "github-hosted");
  assert.ok(macHosts.has(process.env.HOST_LABEL));
  assert.equal(process.env.RUNNER_OS, "macOS");
  assert.equal(process.platform, "darwin");
  assert.match(process.env.MACOS_VERSION, /^\d+\.\d+(?:\.\d+)?$/);
  assert.equal(process.env.MACOS_VERSION.split(".")[0], process.env.HOST_LABEL.split("-")[1]);
  assert.deepEqual([process.env.RUNNER_ARCH, process.arch, machine()], macHosts.get(process.env.HOST_LABEL));
}
const output = resolve("output");
const artifact = name => resolve(output, "expense", name);
const fixture = name => resolve("rust/posting-core/fixtures", name);
const hash = bytes => createHash("sha256").update(bytes).digest("hex");
const receipt = JSON.parse(readFileSync(artifact("verification.json"), "utf8"));
const {source, run, attempt} = receipt;
assert.equal(receipt.schema, 1);
assert.equal(receipt.scope, "expense-local-replay");
assert.match(source, /^[a-f0-9]{40}$/);
assert.match(run, /^[1-9][0-9]*$/);
assert.match(attempt, /^[1-9][0-9]*$/);
assert.equal(source, process.env.GITHUB_SHA);
assert.equal(run, process.env.GITHUB_RUN_ID);
assert.equal(attempt, process.env.GITHUB_RUN_ATTEMPT);

function verified(path, digest) {
  const bytes = readFileSync(path);
  assert.equal(hash(bytes), digest, "Artifact digest mismatch: " + digest);
  return bytes.toString("utf8");
}

const file = artifact("rentgen-expense.html");
const html = verified(file, receipt.html);
const embedded = html.match(/atob\("([a-zA-Z0-9+/=]+)"\)/);
assert.ok(embedded);
assert.equal(hash(Buffer.from(embedded[1], "base64")), receipt.wasm);
const explanation = JSON.parse(verified(artifact("explanation.json"), receipt.explanation));
const recording = JSON.parse(verified(artifact("debug.json"), receipt.debug));
const register = JSON.parse(verified(artifact("register.json"), receipt.register));
const queryInput = verified(fixture("query.json"), receipt.query_input);
const query = JSON.parse(verified(artifact("query.json"), receipt.query));
const request = JSON.parse(queryInput);
assert.deepEqual([request.after, request.through, request.parameters], [6, 8, {Товар: "CABLE"}]);
assert.deepEqual(query.rows, [["CABLE", 107500, 7500, 12500, 112500]]);
const model = JSON.parse(verified(artifact("application.json"), receipt.application));
const attestation = verified(artifact("replay-receipt.json"), receipt.replay_receipt);
const proof = JSON.parse(attestation);
const trialInput = JSON.parse(verified(fixture("trial.json"), receipt.trial_input));
const trial = JSON.parse(verified(artifact("trial.json"), receipt.trial));
const trialCopy = verified(artifact("trial-copy.json"), receipt.trial_copy);
assert.equal(receipt.trial_copy, trial.trial_sha256);
const stockRule = JSON.parse(verified(artifact("stock-rule.json"), receipt.stock_rule));
const stockRegister = JSON.parse(verified(artifact("stock-register.json"), receipt.stock_register));
const stockSteps = verified(artifact("stock-steps.jsonl"), receipt.stock_steps).trimEnd().split("\n").map(row => JSON.parse(row));
const stockPaths = verified(artifact("stock-paths.jsonl"), receipt.stock_paths).trimEnd().split("\n").map(row => JSON.parse(row));
const links = receipt.reports.find(row => row.name === "stock-links");
const returnInput = verified(artifact("stock-links.json"), links.scenario);
const returnCopy = JSON.parse(returnInput);
returnCopy.commands[1].lines[0].milli = 8000;
const returnBytes = JSON.stringify(returnCopy);
assert.equal(hash(returnBytes), links.trial_copy);
assert.deepEqual(stockRegister.rule, stockRule);
assert.deepEqual(stockRegister.edited, register);
assert.equal(stockRule.scenario_sha256, receipt.trial_copy);
assert.equal(stockRule.source_sha256, receipt.client_module);
const workspace = verified(artifact("workspace.json"), receipt.workspace);
assert.equal(workspace, JSON.stringify(JSON.parse(verified(fixture("workspace.json"), receipt.workspace_input))));
const advanced = verified(artifact("advanced-workspace.json"), receipt.advanced_workspace);
assert.deepEqual(JSON.parse(advanced), {...JSON.parse(workspace),
  scenario:JSON.parse(verified(artifact("advance-history.json"), receipt.advance_history))});
assert.deepEqual(trialInput, {step: 6, line: 3, new_milli: 47500});
assert.deepEqual(trial, JSON.parse(readFileSync(fixture("trial-expected.json"), "utf8")));
assert.equal(trial.scenario_sha256, proof.scenario_sha256);
assert.equal(trial.source_sha256, receipt.client_module);
const printForm = JSON.parse(verified(artifact("print-form.json"), receipt.print_form));
assert.equal(printForm.scenario_sha256, proof.scenario_sha256);
assert.deepEqual([printForm.issued_at, printForm.verified_through, printForm.revision], [9, 10, 3]);
assert.deepEqual(proof.application, model);
assert.equal(model.source_sha256, receipt.client_module);
assert.deepEqual(proof.decisions, explanation.decisions);
const beforeCorrection = verified(artifact("before-correction.json"), receipt.prefix);
const change = verified(fixture("correction.json"), receipt.change);
const corrected = JSON.parse(verified(artifact("corrected.json"), receipt.corrected));
const correctionJournal = JSON.parse(verified(artifact("correction-journal.json"), receipt.correction_journal));
assert.equal(correctionJournal.source, source);
assert.equal(correctionJournal.corrected_sha256, receipt.corrected);
assert.deepEqual(corrected.trace.steps.slice(1),
  [correctionJournal.receipt.cancel.step, correctionJournal.receipt.post.step]);
const scenario = verified(fixture("expense.json"), receipt.scenario);
const expected = JSON.parse(verified(fixture("expected.json"), receipt.expected));
assert.deepEqual(JSON.parse(workspace).scenario, expected.scenario);
const actual = readFileSync(artifact("actual.json"), "utf8");
const savedPath = artifact("saved.json");
const savedHash = receipt.reports.find(item => item.name === "desktop").saved;
const saved = JSON.parse(verified(savedPath, savedHash));
assert.equal(saved.commands.length, 3);
assert.deepEqual(expected.scenario, JSON.parse(scenario));
assert.deepEqual(JSON.parse(actual), expected);
assert.deepEqual(explanation.report, expected);
assert.equal(explanation.matched, true);
assert.equal(explanation.path, null);
const steps = expected.trace.steps;
assert.equal(steps.length, 10);
assert.equal(explanation.decisions.length, steps.length);

const client = verified("integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl", receipt.client_module);
const lines = client.split(/\r?\n/);
const start = lines.indexOf("// rentgen.expense.logic.begin") + 1;
const end = lines.indexOf("// rentgen.expense.logic.end");
assert.ok(start > 0 && end > start);
assert.deepEqual(explanation.source, {
  first_line: start + 1, text: lines.slice(start, end).join("\n"), sha256: receipt.client_module,
});
const rejection = 6;
const denied = steps[rejection - 1];
const decision = explanation.decisions[rejection - 1];
assert.equal(denied.status, "INSUFFICIENT_STOCK");
assert.ok(Number.isInteger(decision) && decision > start && decision <= end);
assert.equal(lines[decision - 1].trim(), 'Возврат "INSUFFICIENT_STOCK";');

async function checkLedger(page, step) {
  await expect(page.locator("#status")).toHaveAttribute("data-status", step.status);
  for (const table of ["movements", "balances"]) {
    const rows = await page.locator("#" + table + " tr").evaluateAll(elements => elements.map(row =>
      [row.dataset.sku, Number(row.querySelector("[data-milli]").dataset.milli)]));
    assert.deepEqual(rows, step[table].map(item => [item.sku, item.delta_milli ?? item.milli]));
  }
}

async function checkPrintPreview(page, entry) {
  const open = page.locator("#print-open");
  const dialog = page.locator("#print-dialog");
  const sheet = page.locator("#print-sheet");
  const submit = page.locator("#print-submit");
  const error = page.locator("#print-error");
  // Two revisions of the same invoice. Only the selected active posting can be shown.
  for (const step of [9, 1]) {
    const row = entry(step);
    await row.click();
    await expect(row.locator("code")).toHaveText(printForm.document);
    await open.click();
    await expect(dialog).toBeVisible();
    await expect(page.locator("#print-title")).toBeFocused();
    if (step === 9) {
      await expect(sheet).toBeVisible();
      await expect(error).toBeHidden();
      await expect(submit).toBeEnabled();
      for (const [id, value] of [
        ["document", printForm.document], ["warehouse", printForm.warehouse], ["revision", printForm.revision],
        ["issued-at", printForm.issued_at], ["verified-through", printForm.verified_through],
        ["sha256", printForm.scenario_sha256],
      ]) await expect(sheet.locator("#print-" + id)).toHaveText(String(value));
      for (const key of ["lines", "totals"]) {
        const rows = sheet.locator("#print-" + key + " tr");
        await expect(rows.locator("th code")).toHaveText(printForm[key].map(item => item.sku));
        await expect(rows.locator("td[data-milli]")).toHaveText(printForm[key].map(item =>
          String(item.milli / 1000).replace(".", ",")));
      }
    } else {
      await expect(error).toBeVisible();
      await expect(error).toHaveAttribute("data-error", "POSTING_REVERSED");
      await expect(sheet).toBeHidden();
      await expect(submit).toBeDisabled();
      await expect(page.locator("#print-lines tr, #print-totals tr, #print-page *")).toHaveCount(0);
    }
    await page.click("#print-close");
    await expect(dialog).toBeHidden();
    await expect(open).toBeFocused();
    await expect(row).toHaveAttribute("aria-current", "step");
  }
  await expect(page.locator("#history button")).toHaveCount(steps.length);
  return {print_preview_matched: true, print_reversed_refused: true, print_focus_restored: true};
}

async function checkQuery(page, target) {
  const ask = raw => page.evaluate(([data, text]) => window.expenseQuery(data, text), [expected.scenario, raw]);
  const refused = [
    [{...request, parameters: {Документ: "RN-001"}}, "INVALID_QUERY_PARAMETER"],
    [{...request, text: "ВЫБРАТЬ Товар ИЗ Архив", parameters: {}}, "UNKNOWN_QUERY_TABLE"],
  ];
  const empty = {...request, parameters: {Товар: "FUSE"}};
  assert.deepEqual(await ask(queryInput), {ok: true, result: query});
  for (const [input, error] of refused) {
    assert.deepEqual(await ask(JSON.stringify(input)), {ok: false, error});
  }
  assert.deepEqual(await ask(JSON.stringify(empty)), {ok: true, result: {...query, rows: []}});

  const registerDialog = page.locator("#register-dialog");
  const dialog = page.locator("#query-dialog");
  const rows = page.locator("#query-body tr");
  const draft = () => page.locator("#invoice input, #invoice select").evaluateAll(fields =>
    fields.map(field => [field.value, field.disabled]));
  const before = await draft();
  const checkRange = async () => {
    await expect(registerDialog).toBeVisible();
    await expect(page.locator("#register-after")).toHaveValue("6");
    await expect(page.locator("#register-through")).toHaveValue("8");
    await expect(page.locator("#register-period")).toHaveText("Шаги 7–8");
    await expect(page.locator('#register-balances input[value="CABLE"]')).toBeChecked();
  };
  const checkResult = async count => {
    await expect(dialog).toBeVisible();
    await expect(page.locator("#query-product")).toHaveText("CABLE");
    await expect(page.locator("#query-result")).toBeVisible();
    await expect(page.locator("#query-error")).toBeHidden();
    await expect(page.locator("#query-empty")).toBeHidden();
    await expect(rows).toHaveCount(count);
    for (let i = 0; i < count; i++) await expect(rows.nth(i)).toBeVisible();
  };
  const checkDocuments = async () => {
    await checkResult(2);
    for (const [index, step, document, delta] of [[0, 7, "RN-002", -7500], [1, 8, "RN-001", 12500]]) {
      const row = rows.nth(index);
      await expect(row.locator("button[data-step]")).toHaveAttribute("data-step", String(step));
      await expect(row).toContainText(document);
      await expect(row.locator("td[data-milli]")).toHaveAttribute("data-milli", String(delta));
    }
    await expect(rows.first().locator("button[data-origin]")).toHaveCount(0);
    await expect(rows.last().locator("button[data-origin]")).toHaveAttribute("data-origin", "1");
  };

  await page.click("#register-open");
  await page.selectOption("#register-after", "6");
  await page.selectOption("#register-through", "8");
  await checkRange();
  await page.click("#query-open");
  await checkResult(1);
  await expect(page.locator("#query-editor")).toHaveValue(request.text);
  assert.deepEqual(JSON.parse(await page.inputValue("#query-params")), request.parameters);
  await expect(rows).toContainText("CABLE");
  const amounts = await rows.locator("td[data-milli]").evaluateAll(cells => cells.map(cell => Number(cell.dataset.milli)));
  assert.deepEqual(amounts, query.rows[0].slice(1));
  // A rejected request must never present stale rows or claim a successful empty selection.
  for (const [input, code] of [...refused, [empty, null]]) {
    await page.fill("#query-editor", input.text);
    await page.fill("#query-params", JSON.stringify(input.parameters));
    await page.click("#query-execute");
    await expect(rows).toHaveCount(0);
    await expect(page.locator("#query-result")).toBeHidden();
    await expect(page.locator("#query-empty")).toBeVisible({visible: !code});
    await expect(page.locator("#query-error")).toBeVisible({visible: Boolean(code)});
    if (code) await expect(page.locator("#query-error")).toHaveAttribute("data-error", code);
  }
  await page.click("#query-documents");
  await checkDocuments();
  const text = await page.inputValue("#query-editor");
  const parameters = await page.inputValue("#query-params");
  assert.deepEqual(JSON.parse(parameters), request.parameters);
  await rows.locator('button[data-step="8"]').click();
  await expect(dialog).toBeHidden();
  await expect(registerDialog).toBeHidden();
  await expect(target).toHaveAttribute("aria-current", "step");
  await expect(target).toBeFocused();
  await checkLedger(page, steps[7]);

  await page.click("#register-open");
  await checkRange();
  await page.click("#query-open");
  await expect(page.locator("#query-editor")).toHaveValue(text);
  await expect(page.locator("#query-params")).toHaveValue(parameters);
  await checkDocuments();
  await page.click("#query-close");
  await expect(dialog).toBeHidden();
  await checkRange();
  await page.click("#register-close");
  await expect(target).toHaveAttribute("aria-current", "step");
  assert.deepEqual(await draft(), before);
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.inputValue("#scenario-json")), expected.scenario);
  await page.click("#copy-close");
  return {
    query_matched: true, query_parameter_refused: true, query_table_refused: true, query_empty_distinct: true,
    query_documents_matched: true, query_step_8_opened: true, query_context_restored: true,
  };
}

async function checkTrial(page) {
  const snapshot = () => page.evaluate(() => ({
    draft: Array.from(document.querySelectorAll("#invoice input, #invoice select"), e => [e.value, e.disabled]),
    history: Array.from(document.querySelectorAll("#history button"), e =>
      [e.dataset.step, e.getAttribute("aria-current"), e.textContent]),
    ledger: Array.from(document.querySelectorAll("#step, #status, #movements tr, #balances tr"), e => e.textContent),
  }));
  const before = await snapshot();
  assert.deepEqual(await page.evaluate(([data, edit]) => window.expenseTrial(data, edit),
    [expected.scenario, trialInput]), {ok: true, trial});
  assert.deepEqual(await page.evaluate(([data, review]) => window.expenseTrialCopy(data, review),
    [expected.scenario, JSON.stringify(trial)]), {ok: true, scenario_json: trialCopy});

  const open = page.locator("#trial-open");
  const dialog = page.locator("#trial-dialog");
  const quantity = page.locator("#trial-quantity");
  const rows = page.locator("#trial-steps > li");
  // Keyboard activation gives the nested dialog a focused opener in WebKit too.
  await expect(open).toBeVisible();
  await open.press("Enter");
  await expect(dialog).toBeVisible();
  await expect(page.locator("#trial-line")).toHaveValue(String(trialInput.line));
  await expect(quantity).toHaveValue("50");
  await page.click("#trial-fit");
  await expect(quantity).toHaveValue("47,5");
  await expect(page.locator("#trial-result")).toBeHidden();
  await page.click("#trial-run");
  await expect(page.locator("#trial-result")).toBeVisible();
  await expect(page.locator("#trial-error")).toBeHidden();
  await expect(page.locator("#trial-total")).toContainText("110 → 107,5 м");
  const transitions = await rows.evaluateAll(items =>
    items.map(({dataset}) => [Number(dataset.step), dataset.before, dataset.after]));
  assert.deepEqual(transitions, trial.steps.map(row => [row.step, row.before.status, row.after.status]));
  await expect(rows.locator("[data-ok] strong")).toHaveText([
    "Недостаточно товара на складе", "Проведено", "Проведено", "Ревизия документа устарела",
    "Отменяет шаг 7", "Отменяет шаг 6",
  ]);
  assert.deepEqual(await snapshot(), before);
  await expect(page.locator("#trial-save")).toBeVisible();
  assert.deepEqual(await page.evaluate(raw => window.expenseStockRule(raw), trialCopy), {ok: true, rule: stockRule});
  await checkStockRule(page, stockRule, stockRegister, trialCopy, stockSteps, stockPaths);
  await page.locator("#trial-show").press("Enter");
  await expect(page.locator("#trial-json")).toBeFocused();
  await expect(page.locator("#trial-json")).toHaveValue(trialCopy);
  await quantity.fill("47,501");
  await expect(page.locator("#stock-rule-result")).toBeEmpty();
  await expect(page.locator("#stock-rule")).toHaveJSProperty("open", false);
  await expect(page.locator("#trial-json")).toHaveValue("");
  await page.click("#trial-run");
  await expect(rows).toHaveCount(1);
  await expect(page.locator("#trial-export")).toBeHidden();
  await page.click("#trial-close");
  await expect(dialog).toBeHidden();
  await expect(page.locator("#inspect-dialog")).toBeVisible();
  await expect(open).toBeFocused();
  assert.deepEqual(await snapshot(), before);
}

async function exercise(page) {
  const history = page.locator("#history button");
  const entry = n => page.locator("#history button[data-step='" + n + "']");
  await expect(page.locator("#notice")).toHaveText("");
  await expect(page.locator("#lines tr")).toHaveCount(2);
  await expect(history).toHaveCount(0);
  const correct = text => page.evaluate(([input, patch]) => window.expenseCorrect(input, patch),
    [beforeCorrection, text]);
  const excessive = {...JSON.parse(change), lines: [{sku: "CABLE", milli: 121000}]};
  assert.deepEqual(await correct(JSON.stringify(excessive)), {ok: false, error: "INSUFFICIENT_STOCK"});
  assert.deepEqual(await correct(change), {ok: true, report: corrected});
  await expect(history).toHaveCount(0);
  await expect(page.locator("#inspect-open")).toBeHidden();
  await page.click("#copy-open");
  await page.click("#paste-mode");
  await page.fill("#paste-json", scenario);
  await page.click("#paste-open");
  await expect(page.locator("#copy-dialog")).toBeHidden();
  await expect(history).toHaveCount(steps.length);
  assert.deepEqual(await page.evaluate(([data, step]) => window.expenseDebug(data, step),
    [expected.scenario, rejection]), {ok: true, ...recording});
  assert.deepEqual(await page.evaluate(data => window.expenseRegister(data, 0, 10), expected.scenario),
    {ok: true, register});
  await page.click("#receipt-open");
  await expect(page.locator("#receipt-title")).toBeFocused();
  assert.deepEqual(JSON.parse(await page.inputValue("#receipt-json")), proof);
  const result = page.locator("#receipt-result");
  const verify = async (text, success) => {
    await page.fill("#receipt-input", text);
    assert.equal(await result.getAttribute("data-matched"), null);
    await page.click("#receipt-verify");
    await expect(result).toHaveAttribute("data-matched", String(success));
  };
  await verify(attestation, true);
  const changed = {...proof, decisions: [...proof.decisions]};
  changed.decisions[5]++;
  await verify(JSON.stringify(changed), false);
  await expect(result).toHaveAttribute("data-error", "RECEIPT_MISMATCH");
  await page.click("#receipt-close");
  const printChecks = await checkPrintPreview(page, entry);
  const queryChecks = await checkQuery(page, entry(8));
  for (const [i, step] of steps.entries()) {
    const row = entry(i + 1);
    await row.click();
    await expect(row).toHaveAttribute("aria-current", "step");
    await expect(row.locator("code")).toHaveText(step.document);
    await expect(row).toContainText(step.op === "post" ? "Проведение" : "Отмена");
    await expect(row).toContainText("Рев. " + step.revision);
    await checkLedger(page, step);
  }

  await entry(rejection).click();
  await page.click("#inspect-open");
  await expect(page.locator("#inspect-dialog")).toBeVisible();
  await expect(page.locator("#inspect-title")).toHaveText("Разбор шага " + rejection);
  await expect(page.locator("#inspect-context")).toContainText(denied.document);
  await checkTrial(page);
  await expect(page.locator("#inspect-status")).toHaveAttribute("data-status", denied.status);
  await expect(page.locator("#inspect-match")).toHaveAttribute("data-matched", "true");
  await expect(page.locator("#inspect-sha256")).toHaveText(receipt.client_module);
  await expect(page.locator("#inspect-line")).toHaveText(String(decision));
  const selected = page.locator("#inspect-source mark[aria-current='true']");
  await expect(selected).toBeVisible();
  await expect(selected).toHaveAttribute("data-line", String(decision));
  assert.equal(await selected.textContent(), lines[decision - 1]);
  const toggle = page.locator("#source-toggle");
  await page.click("#debug-open");
  await page.click("#debug-shortage");
  await expect(page.locator("#debug-target")).toHaveValue("92");
  await expect(page.locator("#debug-event")).toHaveValue("24");
  await expect(page.locator("#debug-feedback")).toContainText("CABLE · нужно 110 м, есть 107,5 м. Не хватает 2,5 м.");
  await page.fill("#debug-target", "89");
  await page.fill("#debug-condition", 'Позиция.sku = "CABLE"');
  await page.click("#debug-earlier");
  await expect(page.locator("#debug-event")).toHaveValue("21");
  await expect(page.locator("#debug-feedback")).toHaveText("Совпадение 2 из 2.");
  await page.click("#debug-back");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  assert.equal(await page.locator("#inspect-source").textContent(), explanation.source.text);
  assert.equal(await selected.textContent(), lines[decision - 1]);
  await page.click("#inspect-close");
  await expect(entry(rejection)).toHaveAttribute("aria-current", "step");
  await checkLedger(page, denied);
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.inputValue("#scenario-json")), expected.scenario);
  await page.click("#copy-close");
  await page.click("#latest");
  await expect(entry(steps.length)).toHaveAttribute("aria-current", "step");
  await checkLedger(page, steps.at(-1));
  await page.click("#compare-open");
  await page.fill("#bsl", actual);
  await page.click("#compare");
  await expect(page.locator("#comparison")).toHaveAttribute("data-matched", "true");
  await page.click("#compare-close");

  // A real filesystem-backed file must be usable even after a failed read.
  // A successful paste above must not count as opening the saved scenario.
  await page.setInputFiles("#file", {
    name: "invalid.json", mimeType: "application/json", buffer: Buffer.from([0x7b, 0xff, 0x7d]),
  });
  await expect(page.locator("#notice")).toContainText("UTF-8");
  await expect(history).toHaveCount(steps.length);
  await checkLedger(page, steps.at(-1));
  await expect(page.locator("#file")).toHaveValue("");
  let fileReopens = 0;
  for (let i = 0; i < 2; i++) {
    if (i === 1) {
      // Leave the last step without editing the saved scenario. Clearing the
      // file input alone would leave this earlier posting selected.
      await entry(1).click();
      await expect(entry(1)).toHaveAttribute("aria-current", "step");
      await expect(entry(saved.commands.length)).toHaveAttribute("aria-current", "false");
      await checkLedger(page, steps[0]);
    }
    await page.setInputFiles("#file", savedPath);
    await expect(page.locator("#file")).toHaveValue("");
    await expect(page.locator("#notice")).toContainText("Сценарий открыт");
    await expect(history).toHaveCount(saved.commands.length);
    await expect(page.locator("#open")).toBeEnabled();
    await expect(entry(saved.commands.length)).toHaveAttribute("aria-current", "step");
    await expect(page.locator("#revision")).toHaveText("2");
    await checkLedger(page, {status: denied.status, movements: [], balances: saved.opening});
    fileReopens++;
  }
  await page.click("#replay");
  await expect(page.locator("#notice")).toContainText("Сценарий повторён");
  await expect(history).toHaveCount(saved.commands.length);
  await page.locator("#lines input").first().fill("0,001");
  await page.click("#post");
  await expect(history).toHaveCount(4);
  await expect(page.locator("#revision")).toHaveText("3");
  await expect(page.locator("#status")).toHaveAttribute("data-status", "OK");
  await expect(page.locator("#balances [data-sku='CABLE'] [data-milli='119999']")).toHaveCount(1);
  await page.click("#copy-open");
  const continued = JSON.parse(await page.inputValue("#scenario-json"));
  assert.deepEqual(continued, {...saved, commands: [...saved.commands, {
    document: "RN-001", expected_revision: 2, op: "post",
    lines: [{sku: "CABLE", milli: 1}, {sku: "SOCKET", milli: 4000}],
  }]});
  await page.click("#copy-close");
  const work = await pasteWorkspace(page, workspace, advanced);
  return {
    ...work,
    text_steps: steps.length, rejection_step: rejection, rejection_line: decision, full_fragment: true,
    latest_step: steps.length, trace_matched: true, reopened_steps: saved.commands.length,
    receipt_verified: true, changed_decision_refused: true,
    example: true, returns_example: true, conditional_shortage: true, conditional_reverse: true,
    ...printChecks, ...queryChecks, stock_rule_matched: true, stock_register_matched: true, stock_steps_matched: true, stock_paths_matched: true,
    trial_matched: true, trial_copy_matched: true, trial_history_intact: true,
    correction_matched: true, correction_refused: true, invalid_utf8_preserved: true, file_reopens: fileReopens,
    replayed: true, posted_revision: 3, cable_milli: 119999,
  };
}

// Linux WebKit offline emulation interferes with file: navigation and Blob reads.
// Keep system isolation for the entire run, including the file chooser.
// In that job the browser starts in an OS network namespace with only a down
// loopback interface. Keep the real file URL, CSP and request assertions.
const kernelOffline = engine === "webkit";
function verifyNetwork() {
  if (!kernelOffline) return;
  assert.equal(process.platform, "linux");
  const names = readFileSync("/proc/self/net/dev", "ascii").trimEnd().split("\n").slice(2)
    .map(line => line.split(":")[0].trim());
  assert.deepEqual(names, ["lo"], "Expected a fresh network namespace");
  assert.equal(readFileSync("/proc/self/net/route", "ascii").trimEnd().split("\n").length, 1);
  assert.equal(readFileSync("/proc/self/net/if_inet6", "ascii").trim(), "");
  assert.deepEqual(Object.values(networkInterfaces()).flat(), [], "Unexpected assigned address");
}
verifyNetwork();
const url = pathToFileURL(file).href;
const browser = await engines.get(engine).launch({
  headless: true, ...(engine === "chromium" ? {channel: "chromium", chromiumSandbox: true} : {}),
});
const requests = [];
const pageErrors = [];
let page;
try {
  if (macProfile) {
    // Inspect the launched Chromium without storing its arguments or profile path.
    const session = await browser.newBrowserCDPSession();
    try {
      const {arguments: flags} = await session.send("Browser.getBrowserCommandLine");
      const unsafe = new Set(["--no-sandbox", "--disable-gpu-sandbox", "--single-process"]);
      assert.ok(flags.length > 0, "Missing Chromium command line");
      assert.ok(!flags.some(flag => unsafe.has(flag.split("=")[0])), "Unexpected Chromium sandbox override");
    } finally {
      await session.detach();
    }
  }
  const context = await browser.newContext({offline: !kernelOffline, serviceWorkers: "block", locale: "ru-RU"});
  context.on("request", request => {
    if (request.url() !== url) requests.push(request.resourceType());
  });
  page = await context.newPage();
  page.setDefaultTimeout(10000);
  page.on("pageerror", error => pageErrors.push(error.name));
  page.on("websocket", () => requests.push("websocket"));
  await page.goto(url);
  assert.equal(page.url(), url);
  if (!kernelOffline) assert.equal(await page.evaluate(() => navigator.onLine), false);
  verifyNetwork();
  await page.click("#example-refusal");
  await expect(page.locator("#debug-event")).toHaveValue("24");
  await expect(page.locator("#debug-line")).toHaveText("92");
  await expect(page.locator("#debug-feedback")).toContainText("Не хватает 2,5 м.");
  await page.click("#inspect-close");
  await expect(page.locator("#history button[data-step='6']")).toHaveAttribute("aria-current", "step");
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.inputValue("#scenario-json")), expected.scenario);
  await page.click("#copy-close");
  await page.reload();
  assert.equal(page.url(), url);
  await checkReturnExample(page, returnInput, returnBytes);
  await page.reload();
  assert.equal(page.url(), url);
  const checks = await exercise(page);
  verifyNetwork();
  if (macProfile) {
    assert.equal(page.url(), url);
    assert.equal(context.pages().length, 1);
    assert.equal(await page.evaluate(() => navigator.onLine), false);
  }
  assert.deepEqual(requests, []);
  assert.deepEqual(pageErrors, []);
  const report = {
    schema: 1, scope: "expense-portable", source, run, attempt, platform: process.platform,
    ...(macProfile ? {arch: process.arch, runner_label: process.env.HOST_LABEL,
      product_version: process.env.MACOS_VERSION, sandbox_flags_checked: true} : {}),
    isolation: kernelOffline ? "linux-netns" : "browser-offline",
    engine, browser: browser.version(), html: receipt.html, wasm: receipt.wasm,
    client_module: receipt.client_module, explanation: receipt.explanation, debug: receipt.debug,
    register: receipt.register, saved: savedHash,
    query_input: receipt.query_input, query: receipt.query, print_form: receipt.print_form,
    trial_input: receipt.trial_input, trial: receipt.trial, trial_copy: receipt.trial_copy, stock_rule: receipt.stock_rule,
    stock_register: receipt.stock_register, stock_steps: receipt.stock_steps, stock_paths: receipt.stock_paths, workspace_input: receipt.workspace_input, workspace: receipt.workspace,
    advance_history: receipt.advance_history, advanced_workspace: receipt.advanced_workspace,
    application: receipt.application, replay_receipt: receipt.replay_receipt,
    corrected: receipt.corrected, correction_journal: receipt.correction_journal,
    native_session: false, offline: true, requests, page_errors: pageErrors, checks,
  };
  writeFileSync(resolve(output, "portable.json"), JSON.stringify(report, null, 2) + "\n", {flag: "wx"});
} catch (error) {
  console.error({engine, requests, pageErrors});
  if (page) await page.screenshot({path: resolve(output, "portable-failure.png"), fullPage: true}).catch(() => {});
  throw error;
} finally {
  await browser.close();
}
