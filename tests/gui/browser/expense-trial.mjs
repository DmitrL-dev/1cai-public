// Run on a fresh offline Chromium page. The expected trial comes from the CLI.
import {expect} from "@playwright/test";
import assert from "node:assert/strict";
import {resolve} from "node:path";

async function checkPath(panel, line, visit, headings, notes, paths, capture) {
  const box = panel.locator(".step-path");
  const open = box.locator(":scope > summary");
  await expect(open).toHaveText("Где разошлись пути · строка " + line);
  await expect(box).toHaveJSProperty("open", false);
  await open.press("Enter");
  await expect(box).toHaveJSProperty("open", true);
  await expect(box.locator(".path-intro")).toHaveText(visit);
  const sides = box.locator(".path-side");
  await expect(sides.locator("strong")).toHaveText(headings);
  await expect(sides.locator(".path-value")).toHaveText(notes);
  await expect(box.locator(".path-source code")).toHaveCount(4);
  assert.ok(await box.evaluate(node => [node, ...node.querySelectorAll(".path-side,.path-source")]
    .every(part => part.scrollWidth <= part.clientWidth + 1)));
  if (capture) {
    await box.evaluate(node => node.scrollIntoView({block:"start"}));
    await capture();
  }
  await box.locator(".path-all summary").press("Enter");
  if (paths) {
    await expect(box.locator(".path-lines")).toHaveText([paths.original_lines.join(" → "), paths.edited_lines.join(" → ")]);
  } else {
    await expect(box.locator(".path-lines")).toHaveCount(2);
  }
  assert.ok(await box.evaluate(node => node.scrollWidth <= node.clientWidth + 1));
  await open.press("Enter");
  await expect(box).toHaveJSProperty("open", false);
  return box;
}

// Reuse the same visible check in the saved page and the Workbook frame.
export async function checkStockRule(target, expected, comparison, raw, executions, paths) {
  const panel = target.locator("#stock-rule");
  const result = panel.locator("#stock-rule-result");
  await expect(panel.locator(":scope > summary")).toBeVisible();
  await panel.locator(":scope > summary").press("Enter");
  await expect(result).toBeVisible();
  await expect(result.locator(":scope > strong")).toHaveText("Шаг 6 · RN-002 · CABLE · Весь остаток 107,5 м");
  await expect(result.locator("mark")).toHaveText([">", ">="]);
  await expect(result.locator("code")).toHaveText([expected.original, expected.edited]);
  await expect(result.locator(".rule-variants span")).toHaveText(["Исходный код · Строка 92", "Копия · Строка 92"]);
  await expect(result.locator("[data-ok=true]")).toHaveText("Проведено · Строка 112");
  await expect(result.locator("[data-ok=false]")).toHaveText("Отказ · Строка 93");
  const goods = result.locator(".rule-goods");
  await expect(goods.locator("table")).toHaveCount(2);
  for (const [sku, total, cells] of [
    ["CABLE", "60 + 47,5 = 107,5 м", ["107,5 м", "0 м", "0 м", "107,5 м"]],
    ["SWITCH", "2 шт.", ["2 шт.", "22 шт.", "0 шт.", "24 шт."]],
  ]) {
    const table = goods.locator('table[data-sku="' + sku + '"]');
    await expect(table).toBeVisible();
    await expect(table.locator("caption")).toHaveText(sku + " · " + total);
    await expect(table.locator('th[scope="col"]')).toHaveText(["Версия", "Выдано", "Осталось"]);
    await expect(table.locator('th[scope="row"]')).toHaveText(["Исходный код", "Копия"]);
    await expect(table.locator("td")).toHaveText(cells);
    assert.ok(await table.evaluate(node => node.scrollWidth <= node.clientWidth + 1));
  }
  assert.deepEqual(await panel.evaluate((node, input) =>
    node.ownerDocument.defaultView.expenseStockRegister(input), raw), {ok: true, comparison});
  const reversal = result.locator(".rule-return");
  await expect(reversal).toHaveCount(1);
  await expect(reversal).toHaveAttribute("data-step", "10");
  await expect(reversal.locator("h3")).toHaveText("Шаг 10 · Отмена RN-002");
  for (const [version, label, total, origin, items] of [
    ["original", "Исходный код", "CABLE +107,5 м · SWITCH +2 шт.", 6,
      ["SWITCH · 2 шт.", "CABLE · 60 м", "CABLE · 47,5 м"]],
    ["edited", "Копия", "CABLE +7,5 м · SWITCH +3 шт. · DUCT +15 м", 7,
      ["DUCT · 15 м", "SWITCH · 3 шт.", "CABLE · 7,5 м"]],
  ]) {
    const side = reversal.locator('[data-version="' + version + '"]');
    await expect(side.locator("span")).toHaveText(label);
    await expect(side.locator("p")).toHaveText(total);
    const details = side.locator("details");
    const summary = details.locator("summary");
    await expect(details).toHaveJSProperty("open", false);
    await expect(summary).toHaveText("Выдача на шаге " + origin);
    await summary.press("Enter");
    await expect(details).toHaveJSProperty("open", true);
    await expect(details.locator("li")).toHaveText(items);
    await expect(details.locator("ol")).toBeVisible();
    assert.ok(await side.evaluate(node => node.scrollWidth <= node.clientWidth + 1));
  }
  await expect(reversal.locator("details[open]")).toHaveCount(2);
  assert.deepEqual(executions.map(row => row.step), [6, 7, 10]);
  for (const comparison of executions) {
    assert.deepEqual(await panel.evaluate((node, args) =>
      node.ownerDocument.defaultView.expenseStockStep(...args), [raw, comparison.step]), {ok:true, comparison});
  }
  assert.deepEqual(paths.map(path => path.comparison), executions);
  for (const path of paths) {
    assert.equal(path.schema, "rentgen.expense.stock-path/1");
    assert.deepEqual(await panel.evaluate((node, args) =>
      node.ownerDocument.defaultView.expenseStockPath(...args), [raw, path.comparison.step]), {ok:true, path});
  }
  assert.deepEqual(await panel.evaluate((node, value) =>
    node.ownerDocument.defaultView.expenseStockPath(value, 6), JSON.stringify(paths[0])), {ok:false, error:"INVALID_SCENARIO"});
  for (const value of [0, -1, 6.5, "6", 11, 65, 262]) {
    assert.deepEqual(await panel.evaluate((node, args) =>
      node.ownerDocument.defaultView.expenseStockStep(...args), [raw, value]), {ok:false, error:"INVALID_STEP"});
    assert.deepEqual(await panel.evaluate((node, args) =>
      node.ownerDocument.defaultView.expenseStockPath(...args), [raw, value]), {ok:false, error:"INVALID_STEP"});
  }
  const selector = result.locator(".step-actions select");
  const details = result.locator("#stock-step-all");
  const action = result.locator('[aria-controls="stock-step-all"]');
  await expect(selector).toHaveValue("6");
  await expect(selector.locator("option")).toHaveCount(10);
  await action.press("Enter");
  await expect(details.locator("h4")).toBeFocused();
  await expect(details.locator(".step-side ol").first().locator("li")).toHaveText([
    "SWITCH · нужно 2 шт., есть 24 шт.", "CABLE · нужно 107,5 м, есть 107,5 м",
  ]);
  await expect(details.locator(".step-side [data-ok] strong")).toHaveText(["Проведено", "Недостаточно товара на складе"]);
  const secondGuard = await checkPath(details, 92, "Остаток товара · проход 2",
    ["Исходный код · 92 → 101", "Копия · 92 → 93"],
    ["CABLE · нужно 107,5 м, есть 107,5 м", "CABLE · нужно 107,5 м, есть 107,5 м"], paths[0]);
  await expect(secondGuard.locator(".path-source code")).toHaveText([
    expected.original, "Для Каждого Позиция Из НачальныеОстатки Цикл", expected.edited, 'Возврат "INSUFFICIENT_STOCK";',
  ]);
  await selector.selectOption("7");
  await expect(details).toBeEmpty();
  await expect(details).toBeHidden();
  await expect(action).toHaveAttribute("aria-expanded", "false");
  await action.press("Enter");
  await expect(details.locator(".step-side ol")).toHaveCount(1);
  await expect(details.locator(".step-side li")).toHaveText([
    "DUCT · нужно 15 м, есть 75 м", "SWITCH · нужно 3 шт., есть 24 шт.", "CABLE · нужно 7,5 м, есть 107,5 м",
  ]);
  await expect(details.locator(".step-side [data-ok] strong")).toHaveText(["Ревизия документа устарела", "Проведено"]);
  await checkPath(details, 67, "Ревизия документа · проход 1",
    ["Исходный код · 67 → 68", "Копия · 67 → 71"],
    ["Ожидали 0, в документе 1. Ревизия изменилась.", "Ожидали 0, в документе 0. Ревизия совпала."], paths[1]);
  await selector.selectOption("10");
  await action.press("Enter");
  await expect(details.locator(".step-side [data-ok] strong")).toHaveText(["Отменяет шаг 6", "Отменяет шаг 7"]);
  await expect(details.locator(".step-side li")).toHaveCount(0);
  await checkPath(details, 103, "Движение товара · проход 4",
    ["Исходный код · 103 → 109", "Копия · 103 → 104"],
    ["DUCT · нет движения", "DUCT · возврат 15 м"], paths[2]);
  await details.locator("button").press("Enter");
  await expect(action).toBeFocused();
  await expect(details).toBeEmpty();

  await expect(panel).toHaveJSProperty("open", true);
  const [left, right] = await result.locator(".rule-variants [data-ok]").evaluateAll(nodes =>
    nodes.map(node => ({left: node.getBoundingClientRect().left, top: node.getBoundingClientRect().top})));
  if (Math.abs(left.left - right.left) > 1) assert.ok(Math.abs(left.top - right.top) <= 1);
  await expect(result.locator("dd")).toHaveText(["Шаги 6, 7", "Шаги 6, 7, 10", "Шаги 6, 7, 8, 9"]);
  await expect(result).toContainText("В конце истории остатки снова совпадают");
  assert.ok(await result.evaluate(el => el.scrollWidth <= el.clientWidth + 1));
}

// A return can change origin without changing its amount. The last two
// cancellations in this example are accepted on opposite sides only.
export async function checkReturnLinks(page, input, copy, expected) {
  const el = selector => page.locator(selector);
  await el("#file").setInputFiles({name: "stock-links.json", mimeType: "application/json", buffer: input});
  await expect(el("#history button")).toHaveCount(9);
  const rejected = el('#history button[data-step="2"]');
  await rejected.click();
  await expect(el("#status")).toHaveAttribute("data-status", "INSUFFICIENT_STOCK");
  await el("#inspect-open").press("Enter");
  await el("#inspect-result #trial-open").press("Enter");
  await expect(el("#trial-fit")).toHaveText("Подставить 8 м");
  await el("#trial-fit").press("Enter");
  await expect(el("#trial-quantity")).toHaveValue("8");
  await el("#trial-run").click();
  await el("#stock-rule > summary").press("Enter");
  await verifyReturns(el, input, copy);
  assert.deepEqual(await page.evaluate(raw => window.expenseStockRegister(raw), copy), {ok: true, comparison: expected});
}

// Use the embedded teaching example with no file picker. Both saved-page
// and isolated Workbook checks must finish on the untouched rejection.
export async function checkReturnExample(root, input, copy, {confirm = false, capture, captureStep, capturePath} = {}) {
  const el = selector => root.locator(selector);
  const open = el("#example-returns");
  await expect(open).toHaveText("Сравнить возврат 8 м");
  if (confirm) {
    const field = el("#lines input").first();
    await field.fill("17,25");
    await open.press("Enter");
    await expect(el("#replace-cancel")).toBeFocused();
    await expect(el("#advance-history")).toBeHidden();
    await el("#replace-cancel").press("Enter");
    await expect(field).toHaveValue("17,25");
    await expect(el("#history button")).toHaveCount(0);
    await open.press("Enter");
    await expect(el("#replace-cancel")).toBeFocused();
    await el("#replace-confirm").press("Enter");
  } else {
    await open.press("Enter");
  }
  const title = el("#stock-rule-result .rule-return h3").first();
  await expect(title).toBeFocused();
  await expect(title).toBeInViewport();
  await expect(el("#trial-quantity")).toHaveValue("8");
  await expect(el("#history button")).toHaveCount(9);
  await expect(open).toBeHidden();
  if (capture) await capture();
  await verifyReturns(el, input, copy, captureStep, capturePath);
}

async function verifyReturns(el, input, copy, captureStep, capturePath) {
  const changes = el("#stock-rule-result .rule-return");
  await expect(changes.locator("h3")).toHaveText([
    "Шаг 5 · Отмена RN-002", "Шаг 8 · Отмена RN-004", "Шаг 9 · Отмена RN-003",
  ]);
  const refused = "Отмена отклонена. Товар не вернулся.";
  await expect(changes.locator(":scope > p")).toHaveCount(1);
  await expect(changes.first().locator(":scope > p")).toContainText("Товары и количество совпадают.");
  await expect(changes.locator(".rule-side p")).toHaveText([
    "CABLE +8 м", "CABLE +8 м", refused, "CABLE +5 м", "CABLE +10 м", refused,
  ]);
  for (const [i, origins] of [[0, [2, 4]], [1, [null, 7]], [2, [6, null]]]) {
    for (const [column, step] of origins.entries()) {
      const side = changes.nth(i).locator(".rule-side").nth(column);
      await expect(side).toHaveAttribute("data-version", column === 0 ? "original" : "edited");
      const summary = side.locator("summary");
      if (step === null) {
        await expect(side.locator("details")).toHaveCount(0);
      } else {
        await expect(summary).toHaveText("Выдача на шаге " + step);
        await summary.press("Enter");
        await expect(side.locator("li")).toHaveText("CABLE · " + [8, 5, 10][i] + " м");
        await expect(side.locator("li")).toBeVisible();
      }
    }
  }
  await expect(changes.locator("details[open]")).toHaveCount(4);
  const links = changes.first().locator(".step-actions button");
  const panel = changes.first().locator("#stock-step-5");
  await expect(links).toHaveText(["Шаг 2", "Шаг 4", "Шаг 5"]);
  await expect(changes.nth(1).locator(".step-actions button")).toHaveText(["Шаг 7", "Шаг 8"]);
  await expect(changes.nth(2).locator(".step-actions button")).toHaveText(["Шаг 6", "Шаг 9"]);
  await links.first().press("Enter");
  await expect(panel.locator("h4")).toHaveText("Шаг 2 · RN-002 · Проведение");
  await expect(panel.locator(".step-side li")).toHaveText([
    "CABLE · нужно 8 м, есть 8 м", "CABLE · нужно 8 м, есть 8 м",
  ]);
  await expect(panel.locator("[data-ok] strong")).toHaveText(["Проведено", "Недостаточно товара на складе"]);
  await checkPath(panel, 92, "Остаток товара · проход 1",
    ["Исходный код · 92 → 101", "Копия · 92 → 93"],
    ["CABLE · нужно 8 м, есть 8 м", "CABLE · нужно 8 м, есть 8 м"]);
  await links.nth(1).press("Enter");
  await expect(links.first()).toHaveAttribute("aria-expanded", "false");
  await expect(links.nth(1)).toHaveAttribute("aria-expanded", "true");
  await expect(panel.locator("h4")).toBeFocused();
  await expect(panel.locator("h4")).toHaveText("Шаг 4 · RN-002 · Проведение");
  await expect(panel.locator(".step-side > div:first-of-type")).toHaveText([
    "До команды · ревизия 1 · проведена", "До команды · ревизия 0 · не проведена",
  ]);
  await expect(panel.locator(".step-side > small")).toHaveText([
    "Строка 92 не выполнялась", "Строка 92 · порядок проверок",
  ]);
  await expect(panel.locator(".step-side li")).toHaveText("CABLE · нужно 8 м, есть 10 м");
  await expect(panel.locator("[data-ok] strong")).toHaveText(["Ревизия документа устарела", "Проведено"]);
  await expect(panel.locator("[data-ok] small")).toHaveText([
    "BSL · стр. 68 · Рев. 1 · Проведена ранее", "BSL · стр. 112 · Рев. 1",
  ]);
  assert.ok(await panel.evaluate(node => node.scrollWidth <= node.clientWidth + 1));
  if (captureStep) await captureStep();
  const mismatch = await checkPath(panel, 67, "Ревизия документа · проход 1",
    ["Исходный код · 67 → 68", "Копия · 67 → 71"],
    ["Ожидали 0, в документе 1. Ревизия изменилась.", "Ожидали 0, в документе 0. Ревизия совпала."], null, capturePath);
  const revisionGuard = "Если Действие.expected_revision <> Состояние.Ревизия Тогда";
  await expect(mismatch.locator(".path-source code")).toHaveText([
    revisionGuard, 'Возврат "STALE_REVISION";', revisionGuard, 'Проведение = Действие.op = "post";',
  ]);
  await links.last().press("Enter");
  await expect(panel.locator("[data-ok] strong")).toHaveText(["Отменяет шаг 2", "Отменяет шаг 4"]);
  await expect(panel.locator("li")).toHaveCount(0);
  const same = panel.locator(".step-path");
  await expect(same.locator(":scope > summary")).toHaveText("Путь по строкам совпал");
  await same.locator(":scope > summary").press("Enter");
  await expect(same.locator(".path-side")).toHaveCount(0);
  await expect(same.locator(".path-intro")).toHaveText(
    "Обе версии выполнили одни и те же строки. Исходный код отменил выдачу с шага 2, копия — с шага 4.");
  await same.locator(".path-all summary").press("Enter");
  await expect(same.locator(".path-lines")).toHaveText(
    "67 → 71 → 72 → 74 → 78 → 97 → 101 → 102 → 103 → 104 → 105 → 106 → 109 → 110 → 111 → 112");
  await panel.locator("button").press("Enter");
  await expect(links.last()).toBeFocused();
  await expect(panel).toBeEmpty();

  await el("#trial-show").press("Enter");
  await expect(el("#trial-json")).toHaveValue(copy);
  await el("#trial-close").click();
  await el("#inspect-close").click();
  await expect(el('#history button[data-step="2"]')).toHaveAttribute("aria-current", "step");
  await expect(el("#status")).toHaveAttribute("data-status", "INSUFFICIENT_STOCK");
  await el("#copy-open").click();
  assert.deepEqual(JSON.parse(await el("#scenario-json").inputValue()), JSON.parse(input));
  await el("#copy-close").click();
}

export async function checkTrial(page, {fits, scenario, expected, copyBytes, rule, stockRegister, stockSteps, stockPaths, output, narrow}) {
  const el = selector => page.locator(selector);
  const inspect = el("#inspect-open");
  const inspection = el("#inspect-dialog");
  const opener = el("#inspect-result #trial-open");
  const dialog = el("#trial-dialog");
  const line = el("select#trial-line");
  const quantity = el("#trial-quantity");
  const result = el("#trial-result");
  const show = el("#trial-show");
  const json = el("#trial-json");
  const save = el("#trial-save");
  const steps = el("#trial-steps > [data-step]");
  const balances = el("#trial-balances > [data-sku]");
  const history = n => el('#history button[data-step="' + n + '"]');
  const snapshot = () => page.evaluate(() => ({
    draft: Array.from(document.querySelectorAll("#invoice input, #invoice select"), e => [e.value, e.disabled]),
    history: Array.from(document.querySelectorAll("#history button"), e =>
      [e.dataset.step, e.getAttribute("aria-current"), e.textContent]),
    stock: Array.from(document.querySelectorAll("#step, #status, #balances tr, #movements tr"), e => e.textContent),
  }));

  async function checkWidth(box) {
    await fits();
    const [client, content, width] = await box.evaluate(node =>
      [node.clientWidth, node.scrollWidth, node.getBoundingClientRect().width]);
    assert.ok(client > 0 && content <= client + 1 && width <= page.viewportSize().width + 1);
  }

  async function openTrial() {
    await opener.press("Enter");
    await expect(dialog).toBeVisible();
    assert.ok(await dialog.evaluate(node => node.matches(":modal")));
    await expect(el("#trial-title")).toBeFocused();
    await expect(line).toHaveValue("3");
    await expect(quantity).toHaveValue("50");
    await expect(result).toBeHidden();
    await checkWidth(dialog);
  }

  async function checkSteps(rows) {
    await expect(result).toBeVisible();
    await expect(el("#trial-error")).toBeHidden();
    await expect(el("#trial-summary")).toBeVisible();
    await expect(el("#trial-summary")).toHaveText(/\S/);
    await expect(steps).toHaveText(rows.map(() => /\S/));
    assert.deepEqual(await steps.evaluateAll(items =>
      items.map(({dataset}) => [dataset.step, dataset.before, dataset.after])), rows);
    await checkWidth(dialog);
  }

  await el("#file").setInputFiles({name: "expense.json", mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify(scenario))});
  await expect(el("#history button")).toHaveCount(10);
  assert.deepEqual(await page.evaluate(input =>
    window.expenseTrial(input, {step: 6, line: 3, new_milli: 47500}), scenario), {ok: true, trial: expected});

  const verifyCopy = (data, raw) => page.evaluate(([input, text]) =>
    window.expenseTrialCopy(input, text), [data, raw]);
  const raw = JSON.stringify(expected);
  const copy = await verifyCopy(scenario, raw);
  assert.deepEqual(copy, {ok: true, scenario_json: copyBytes.toString("utf8")});
  const compare = input => page.evaluate(raw => window.expenseStockRule(raw), input);
  assert.deepEqual(await compare(copy.scenario_json), {ok: true, rule});
  assert.deepEqual(await page.evaluate(raw => window.expenseStockRegister(raw), JSON.stringify(stockRegister)),
    {ok: false, error: "INVALID_SCENARIO"});
  const noChange = await compare(JSON.stringify(scenario));
  assert.equal(noChange.ok, true);
  assert.equal(noChange.rule.first, null);
  assert.deepEqual(noChange.rule.movement_changes, []);
  assert.deepEqual(await compare(JSON.stringify(rule)), {ok: false, error: "INVALID_SCENARIO"});
  const reordered = Object.fromEntries(Object.entries(scenario).reverse());
  assert.deepEqual(await verifyCopy(reordered, JSON.stringify(expected, null, 2)), copy);
  const changed = structuredClone(scenario);
  changed.commands[5].lines[2].milli = 51000;
  assert.deepEqual(await verifyCopy(changed, raw), {ok: false, error: "TRIAL_MISMATCH"});
  const forged = structuredClone(expected);
  forged.steps.at(-1).after.reverses_step = 7;
  assert.deepEqual(await verifyCopy(scenario, JSON.stringify(forged)), {ok: false, error: "TRIAL_MISMATCH"});
  assert.deepEqual(await verifyCopy(scenario, '{"step":6,' + raw.slice(1)), {ok: false, error: "INVALID_TRIAL"});
  const refused = await page.evaluate(input =>
    window.expenseTrial(input, {step: 6, line: 3, new_milli: 47501}), scenario);
  assert.equal(refused.ok, true);
  assert.deepEqual(await verifyCopy(scenario, JSON.stringify(refused.trial)), {ok: false, error: "TRIAL_REFUSED"});

  // The button must disappear again for both other refusals and successes.
  for (const [step, status] of [[6, "INSUFFICIENT_STOCK"], [5, "UNKNOWN_SKU"], [7, "OK"]]) {
    await history(step).click();
    await inspect.press("Enter");
    await expect(el("#inspect-status")).toHaveAttribute("data-status", status);
    await expect(opener).toBeVisible({visible: status === "INSUFFICIENT_STOCK"});
    await el("#inspect-close").click();
  }

  await el("#lines input").first().fill("3,333");
  await el("#lines select").nth(1).selectOption("SOCKET");
  await history(6).click();
  await expect(el("#lines input").first()).toHaveValue("3,333");
  await expect(el("#lines select").nth(1)).toHaveValue("SOCKET");
  await expect(history(6)).toHaveAttribute("aria-current", "step");
  await expect(el("#status")).toHaveAttribute("data-status", "INSUFFICIENT_STOCK");
  const before = await snapshot();
  assert.ok(before.draft.some(([value]) => value === "3,333"));
  await inspect.press("Enter");
  await expect(el("#inspect-title")).toHaveText("Разбор шага 6");
  await expect(el("#inspect-match")).toHaveAttribute("data-matched", "true");
  await expect(opener).toBeVisible();
  await checkWidth(inspection);
  await openTrial();
  assert.deepEqual(await line.locator("option").evaluateAll(items => items.map(item => item.value)), ["1", "2", "3"]);

  // A shortage by one thousandth is a successful calculation with a refusal.
  await quantity.fill("47,501");
  await el("#trial-run").click();
  await checkSteps([["6", "INSUFFICIENT_STOCK", "INSUFFICIENT_STOCK"]]);
  await expect(el("#trial-total")).toContainText("107,501");
  await expect(save).toBeHidden();
  await expect(show).toBeHidden();
  assert.deepEqual(await snapshot(), before);

  // Both CABLE lines can reach the same total, but require different edits.
  const transitions = expected.steps.map(row => [String(row.step), row.before.status, row.after.status]);
  await line.selectOption("1");
  await expect(result).toBeHidden();
  await expect(quantity).toHaveValue("2");
  await line.selectOption("2");
  await expect(quantity).toHaveValue("60");
  await quantity.fill("57,499");
  await quantity.press("Enter");
  await el("#stock-rule > summary").press("Enter");
  await expect(el("#stock-rule-result")).toContainText("На этой копии результаты совпали");
  await expect(el("#stock-rule-result dd, #stock-rule-result table, #stock-rule-result .rule-return")).toHaveCount(0);
  await quantity.fill("57,5");
  await expect(el("#stock-rule-result")).toBeEmpty();
  await quantity.press("Enter");
  await checkSteps(transitions);
  await el("#stock-rule > summary").press("Enter");
  await expect(el('#stock-rule-result [data-sku="CABLE"] caption')).toHaveText("CABLE · 57,5 + 50 = 107,5 м");
  assert.deepEqual(await snapshot(), before);
  await line.selectOption("3");
  await expect(result).toBeHidden();
  await expect(quantity).toHaveValue("50");
  await expect(el("#trial-fit")).toHaveText("Подставить 47,5 м");
  await el("#trial-fit").click();
  await expect(quantity).toHaveValue("47,5");
  await expect(result).toBeHidden();
  await el("#trial-run").click();
  await checkSteps(transitions);
  await expect(el("#trial-total")).toContainText("110");
  await expect(el("#trial-total")).toContainText(/107,5(?!\d)/);
  const reversal = el('#trial-steps > [data-step="10"]');
  // Adjacent DOM elements have no separator in textContent (e.g. "7BSL").
  // Check the exact reversal and its movements in each named column.
  const cancellation = expected.steps.find(row => row.step === 10);
  for (const [column, outcome] of [["В истории", cancellation.before], ["В пробном расчёте", cancellation.after]]) {
    const cell = reversal.getByRole("group", {name: column, exact: true});
    await expect(cell.locator("strong")).toHaveText("Отменяет шаг " + outcome.reverses_step);
    await expect(cell.locator("small")).toHaveText("BSL · стр. " + outcome.decision + " · Рев. " + outcome.revision);
    await expect(cell.locator(".trial-changes")).toHaveText(outcome.movements.map(({sku, delta_milli}) =>
      sku + " +" + String(delta_milli / 1000).replace(".", ",") + (sku === "SWITCH" ? " шт." : " м")).join(" · "));
  }
  await dialog.evaluate(node => node.scrollTo({top: 0, behavior: "instant"}));
  await expect(el("#trial-title")).toBeInViewport();
  await page.screenshot({path: resolve(output, narrow ? "trial-narrow.png" : "trial.png"), animations: "disabled"});

  await expect(save).toBeVisible();
  await checkStockRule(page, rule, stockRegister, copy.scenario_json, stockSteps, stockPaths);
  await checkWidth(dialog);
  assert.deepEqual(await snapshot(), before);
  await el("#stock-rule").evaluate(node => node.scrollIntoView({block: "start", behavior: "instant"}));
  await page.screenshot({path: resolve(output, narrow ? "stock-rule-narrow.png" : "stock-rule.png"), animations: "disabled"});
  await el(".rule-return").evaluate(node => node.scrollIntoView({block: "center", behavior: "instant"}));
  await page.screenshot({path: resolve(output, narrow ? "stock-return-narrow.png" : "stock-return.png"), animations: "disabled"});
  const [download] = await Promise.all([page.waitForEvent("download"), save.click()]);
  assert.equal(download.suggestedFilename(), "rentgen-SKLAD-01-trial-6.json");
  assert.equal(await download.failure(), null);
  const bytes = [];
  for await (const chunk of await download.createReadStream()) bytes.push(chunk);
  const downloaded = Buffer.concat(bytes);
  assert.deepEqual(downloaded, copyBytes);
  await show.press("Enter");
  await expect(show).toHaveAttribute("aria-expanded", "true");
  await expect(json).toBeFocused();
  await expect(json).toHaveValue(downloaded.toString("utf8"));
  assert.ok(await json.evaluate(node => node.readOnly && node.selectionStart === 0 &&
    node.selectionEnd === node.value.length));
  await checkWidth(dialog);
  await show.click();
  await expect(show).toHaveAttribute("aria-expanded", "false");
  await expect(json).toBeHidden();
  await expect(json).toHaveValue("");
  assert.deepEqual(await snapshot(), before);

  const details = dialog.locator("details").filter({has: balances});
  if (!await details.evaluate(node => node.open)) await details.locator("summary").click();
  assert.deepEqual(await balances.evaluateAll(items => items.map(item => item.dataset.sku)),
    expected.balances.map(item => item.sku));
  for (const [i, balance] of expected.balances.entries()) {
    await expect(balances.nth(i)).toBeVisible();
    await expect(balances.nth(i)).toContainText(String(balance.after_milli / 1000).replace(".", ","));
  }
  await checkWidth(dialog);
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(opener).toBeFocused();
  await expect(el("#inspect-line")).toHaveText("93");
  assert.deepEqual(await snapshot(), before);

  // Check native validation only after the screenshot. A failed edit must
  // remove the preceding result even before the user tries to run it again.
  await openTrial();
  await el("#trial-run").click();
  await expect(result).toBeHidden();
  assert.ok(await quantity.evaluate(field => field.validationMessage));
  await quantity.fill("47,5");
  await quantity.press("Enter");
  await checkSteps(transitions);
  await show.press("Enter");
  await expect(json).toHaveValue(copyBytes.toString("utf8"));
  await el("#stock-rule > summary").press("Enter");
  await expect(el("#stock-rule-result mark")).toHaveCount(2);
  await quantity.fill("47,5001");
  await expect(el("#stock-rule-result")).toBeEmpty();
  await expect(el("#stock-rule")).toHaveJSProperty("open", false);
  await expect(save).toBeHidden();
  await expect(json).toHaveValue("");
  await expect(result).toBeHidden();
  await el("#trial-run").click();
  await expect(result).toBeHidden();
  if (!await quantity.evaluate(field => field.validationMessage)) {
    await expect(el("#trial-error")).toBeVisible();
    await expect(el("#trial-error")).toHaveText(/\S/);
  }
  // A changed amount can also precede the request for a different step.
  await quantity.fill("47,5");
  await quantity.press("Enter");
  await expect(show).toBeVisible();
  await el("#stock-rule > summary").press("Enter");
  const shortcuts = el(".rule-return .step-actions button");
  await expect(shortcuts).toHaveText(["Шаг 6", "Шаг 7", "Шаг 10"]);
  await shortcuts.first().press("Enter");
  await expect(el("#stock-step-10 h4")).toBeFocused();
  await quantity.evaluate(node => { node.value = "47,4"; });
  await shortcuts.nth(1).press("Enter");
  await expect(el("#trial-error")).toBeVisible();
  await expect(el("#stock-rule-result")).toBeEmpty();
  await expect(el("#stock-rule")).toHaveJSProperty("open", false);
  await expect(el("#trial-run")).toBeFocused();
  await expect(save).toBeHidden();
  await expect(json).toHaveValue("");
  assert.deepEqual(await snapshot(), before);
  // Even a change with no input event must not export a stale result.
  await quantity.fill("47,5");
  await quantity.press("Enter");
  await expect(show).toBeVisible();
  await quantity.evaluate(node => { node.value = "47,4"; });
  await show.click();
  await expect(el("#trial-error")).toBeVisible();
  await expect(save).toBeHidden();
  await expect(json).toHaveValue("");
  await el("#trial-close").click();
  await expect(dialog).toBeHidden();
  await expect(opener).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(inspection).toBeHidden();
  await expect(inspect).toBeFocused();
  await expect(history(6)).toHaveAttribute("aria-current", "step");
  await el("#copy-open").click();
  assert.deepEqual(JSON.parse(await el("#scenario-json").inputValue()), scenario);
  await el("#copy-close").click();
  assert.deepEqual(await snapshot(), before);
  return downloaded;
}
