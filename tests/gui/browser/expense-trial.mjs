// Run on a fresh offline Chromium page. The expected trial comes from the CLI.
import {expect} from "@playwright/test";
import assert from "node:assert/strict";
import {resolve} from "node:path";

export async function checkTrial(page, {fits, scenario, expected, output, narrow}) {
  const el = selector => page.locator(selector);
  const inspect = el("#inspect-open");
  const inspection = el("#inspect-dialog");
  const opener = el("#inspect-result #trial-open");
  const dialog = el("#trial-dialog");
  const line = el("select#trial-line");
  const quantity = el("#trial-quantity");
  const result = el("#trial-result");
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
  assert.deepEqual(await snapshot(), before);

  // Both CABLE lines can reach the same total, but require different edits.
  const transitions = expected.steps.map(row => [String(row.step), row.before.status, row.after.status]);
  await line.selectOption("1");
  await expect(result).toBeHidden();
  await expect(quantity).toHaveValue("2");
  await line.selectOption("2");
  await expect(quantity).toHaveValue("60");
  await quantity.fill("57,5");
  await quantity.press("Enter");
  await checkSteps(transitions);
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
  await quantity.fill("47,5001");
  await expect(result).toBeHidden();
  await el("#trial-run").click();
  await expect(result).toBeHidden();
  if (!await quantity.evaluate(field => field.validationMessage)) {
    await expect(el("#trial-error")).toBeVisible();
    await expect(el("#trial-error")).toHaveText(/\S/);
  }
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
}
