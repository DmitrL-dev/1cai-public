// Exercise the recording in the shipped offline HTML. No server or API stubs.
import {chromium, expect} from "@playwright/test";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync, writeFileSync} from "node:fs";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";

const output = name => resolve("output/expense", name);
const file = output("rentgen-expense.html");
const url = pathToFileURL(file).href;
const fixture = resolve("rust/posting-core/fixtures/expense.json");
const scenario = JSON.parse(readFileSync(fixture, "utf8"));
const moduleFile = "integrations/expense-bsl/ExpenseDemo/Forms/Check/Ext/Form/Module.bsl";
const lines = readFileSync(moduleFile, "utf8").split(/\r?\n/);
const hash = path => createHash("sha256").update(readFileSync(path)).digest("hex");
const widths = [1280, 360];
const requests = [];
const errors = [];
const browser = await chromium.launch({channel: "chromium", headless: true, chromiumSandbox: true});
const context = await browser.newContext({
  offline: true, serviceWorkers: "block", locale: "ru-RU", viewport: {width: widths[0], height: 960},
});
const page = await context.newPage();
page.setDefaultTimeout(10000);
context.on("request", request => {
  if (request.url() !== url) requests.push(request.resourceType());
});
page.on("websocket", () => requests.push("websocket"));
page.on("pageerror", error => errors.push(error.name));
page.on("console", message => { if (message.type() === "error") errors.push("console.error"); });

const element = selector => page.locator(selector);
const choice = element("#debug-event");
const target = element("#debug-target");
const variable = name => element('#debug-locals [data-name="' + name + '"] dd');
const history = number => element("#history button[data-step='" + number + "']");
const panel = element("#debug-panel");
const condition = element("#debug-condition");
const feedback = element("#debug-feedback");
const shortage = element("#debug-shortage");
const lack = "Пара.Значение > Остатки[Пара.Ключ]";

async function checkShortage() {
  await shortage.click();
  await expect(target).toHaveValue("92");
  await expect(condition).toHaveValue(lack);
  await checkPosition(92);
  await expect(choice).toHaveValue("24");
  await expect(feedback).toHaveText("Совпадение 1 из 1. CABLE · нужно 110 м, есть 107,5 м. Не хватает 2,5 м.");
  await expect(variable("Пара.Ключ")).toHaveText("CABLE");
  await expect(variable("Пара.Значение")).toHaveText("110000");
  await expect(variable("Остатки[Пара.Ключ]")).toHaveText("107500");
}

async function checkConditions() {
  await choice.selectOption("1");
  await target.fill("89");
  const cable = 'Позиция.sku = "CABLE"';
  await condition.fill(cable);
  const hits = [];
  for (const [key, visit, number] of [
    ["Enter", 17, 1], ["Enter", 21, 2], ["Shift+Enter", 17, 1],
  ]) {
    await condition.press(key);
    await checkPosition(89);
    await expect(choice).toHaveValue(String(visit));
    await expect(variable("Позиция.sku")).toHaveText("CABLE");
    await expect(feedback).toHaveText("Совпадение " + number + " из 2.");
    hits.push(Number(await choice.inputValue()));
  }
  await page.click("#debug-earlier");
  await expect(feedback).toHaveText("Раньше совпадений нет.");
  await expect(choice).toHaveValue("17");
  await condition.fill("Сумма > 0");
  await expect(feedback).toBeEmpty();
  await page.click("#debug-go");
  await expect(choice).toHaveValue("21");
  await expect(variable("Сумма")).toHaveText("60000");
  await expect(feedback).toHaveText("Совпадение 1 из 1.");
  await target.press("Enter");
  await expect(feedback).toHaveText("Дальше совпадений нет.");
  await condition.fill("Сумма < 0");
  await condition.press("Shift+Enter");
  await expect(feedback).toHaveText("На строке 89 нет совпадений.");
  await expect(choice).toHaveValue("21");
  const invalid = ["Сумма = Истина", "Нет = 1", "Сумма > 0" + " ".repeat(243)];
  for (const expression of invalid) {
    await condition.fill(expression);
    await condition.press("Enter");
    await expect(feedback).toContainText("Проверьте имена");
    await expect(choice).toHaveValue("21");
    await checkPosition(89);
  }
  await target.fill("112");
  await condition.fill("Сумма >= 0");
  await target.press("Enter");
  await expect(feedback).toHaveText("Строка 112 на этом шаге не выполнялась.");
  await expect(choice).toHaveValue("21");
  await condition.fill("");
  await target.fill("89");
  await target.press("Shift+Enter");
  await expect(choice).toHaveValue("17");
  await page.click("#debug-earlier");
  await expect(variable("Позиция.sku")).toHaveText("SWITCH");
  await expect(feedback).toBeEmpty();
  return {hits, invalid: invalid.length, no_wrap: true, unchanged_on_error: true, reverse_plain: true};
}


async function checkPosition(line) {
  await expect(element("#debug-line")).toHaveText(String(line));
  const selected = element("#debug-source mark[aria-current='true']");
  await expect(selected).toHaveAttribute("data-line", String(line));
  assert.equal(await selected.textContent(), lines[line - 1]);
  assert.ok(await selected.evaluate(row => {
    const box = row.getBoundingClientRect();
    const code = row.parentElement.getBoundingClientRect();
    return box.top >= code.top && box.bottom <= code.bottom;
  }));
  await expect(element("#debug-stack code")).toHaveText(["ПрименитьКоманду", "РассчитатьШаги"]);
  await expect(element("#debug-stack span")).toHaveText(["стр. " + line, "стр. 48"]);
}

async function openRecording(step, input = scenario) {
  await history(step).click();
  await page.click("#inspect-open");
  await expect(element("#inspect-sha256")).toHaveText(hash(moduleFile));
  await expect(panel).toBeHidden();
  await element("#debug-open").press("Enter");
  await expect(panel).toBeVisible();
  await expect(choice).toHaveValue("1");
  await expect(element("#debug-prev")).toBeDisabled();
  await expect(target).toHaveValue("");
  await expect(condition).toHaveValue("");
  await expect(feedback).toBeEmpty();
  await checkPosition(67);
  await expect(variable("Действие.document")).toHaveText(input.commands[step - 1].document);
}

async function checkWidth(width) {
  const dimensions = await page.evaluate(() => [
    document.documentElement, ...document.querySelectorAll("#inspect-dialog, #debug-panel, .debug-heading, .debug-tools, .debug-jump, .debug-filter, .debug-buttons, #debug-source, #debug-locals, #debug-stack"),
  ].map(node => [node.id, node.clientWidth, node.scrollWidth]));
  assert.equal(dimensions[0][1], width);
  for (const [id, client, scroll] of dimensions) {
    assert.ok(client > 0 && scroll <= client + 1, [id, client, scroll].join(" "));
  }
}

async function checkReturn() {
  await page.click("#debug-return");
  await checkPosition(93);
  assert.equal(lines[92].trim(), 'Возврат "INSUFFICIENT_STOCK";');
  await expect(element("#debug-next")).toBeDisabled();
  await expect(element("#debug-return")).toBeDisabled();
  await expect(choice).toHaveValue(String(await choice.locator("option").count()));
  await expect(variable("Пара.Ключ")).toHaveText("CABLE");
  await expect(variable("Пара.Значение")).toHaveText("110000");
  await expect(variable("Остатки[Пара.Ключ]")).toHaveText("107500");
  await expect(variable("Движения.Количество()")).toHaveText("0");
}

try {
  await page.goto(url);
  assert.equal(await page.evaluate(() => navigator.onLine), false);
  await expect(element("#inspect-open")).toBeHidden();
  const example = element("#example-refusal");
  const qty = element("#lines input").first();
  assert.deepEqual(Buffer.from(await example.getAttribute("data-scenario"), "base64"), readFileSync(fixture));
  await qty.fill("17,25");
  await example.press("Enter");
  await expect(element("#replace-cancel")).toBeFocused();
  await expect(element("#advance-history")).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(qty).toHaveValue("17,25");
  await expect(element("#history button")).toHaveCount(0);
  await example.click();
  await page.click("#replace-confirm");
  await expect(example).toBeHidden();
  await expect(choice).toHaveValue("24");
  await checkPosition(92);
  await expect(feedback).toContainText("Не хватает 2,5 м.");
  await page.keyboard.press("Escape");
  await expect(element("#inspect-open")).toBeFocused();
  await expect(history(6)).toHaveAttribute("aria-current", "step");
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.inputValue("#scenario-json")), scenario);
  await page.click("#copy-close");
  await page.setInputFiles("#file", fixture);
  await expect(element("#history button")).toHaveCount(10);
  for (const step of [0, 11, 65]) {
    const rejected = await page.evaluate(args => window.expenseDebug(...args), [scenario, step]);
    assert.deepEqual(rejected, {ok: false, error: "INVALID_STEP"});
  }
  await openRecording(6);
  const events = await choice.locator("option").count();
  assert.ok(events > 1 && events <= 768);
  await expect(variable("Состояние.Проведен")).toHaveText("Ложь");
  await expect(variable("Состояние.Списание")).toHaveText("Неопределено");
  await page.click("#debug-next");
  await checkPosition(71);
  await expect(variable("Проведение")).toHaveCount(0);
  await page.click("#debug-next");
  await checkPosition(72);
  await expect(variable("Проведение")).toHaveText("Истина");
  await page.click("#debug-prev");
  await checkPosition(71);
  await expect(variable("Проведение")).toHaveCount(0);
  await choice.selectOption("1");
  await target.fill("0");
  await target.press("Enter");
  await expect(element("#debug-feedback")).toContainText("Укажите строку");
  await checkPosition(67);

  const visits = [];
  await target.fill("89");
  for (const [sku, milli, previous] of [["SWITCH", 2000, 0], ["CABLE", 60000, 0], ["CABLE", 50000, 60000]]) {
    await target.press("Enter");
    await checkPosition(89);
    await expect(variable("Позиция.sku")).toHaveText(sku);
    await expect(variable("Позиция.milli")).toHaveText(String(milli));
    await expect(variable("Сумма")).toHaveText(String(previous));
    visits.push(Number(await choice.inputValue()));
  }
  assert.ok(visits[0] < visits[1] && visits[1] < visits[2]);
  await page.click("#debug-go");
  await expect(element("#debug-feedback")).toContainText("не выполняется");
  await expect(choice).toHaveValue(String(visits[2]));
  await choice.selectOption(String(visits[0]));
  await expect(variable("Позиция.sku")).toHaveText("SWITCH");
  await target.fill("92");
  for (const key of ["SWITCH", "CABLE"]) {
    await page.click("#debug-go");
    await checkPosition(92);
    await expect(variable("Пара.Ключ")).toHaveText(key);
  }
  const conditions = await checkConditions();
  await checkReturn();
  await checkShortage();
  await checkShortage();
  conditions.shortage = Number(await choice.inputValue());
  await checkWidth(widths[0]);
  await element("#inspect-dialog").screenshot({path: output("debug.png")});
  await page.click("#debug-back");
  await expect(panel).toBeHidden();
  await expect(element("#inspect-line")).toHaveText("93");
  await expect(element("#debug-open")).toBeFocused();
  await page.click("#debug-open");
  await checkPosition(67);
  await page.keyboard.press("Escape");
  await expect(element("#inspect-dialog")).toBeHidden();
  await expect(element("#debug-locals dd")).toHaveCount(0);
  await expect(history(6)).toHaveAttribute("aria-current", "step");
  await expect(element("#status")).toHaveAttribute("data-status", "INSUFFICIENT_STOCK");

  await openRecording(5);
  await expect(shortage).toBeHidden();
  await page.click("#inspect-close");
  await openRecording(1);
  await expect(shortage).toBeHidden();
  await page.click("#debug-return");
  await checkPosition(112);
  await expect(variable("Состояние.Ревизия")).toHaveText("1");
  await expect(variable("Движения.Количество()")).toHaveText("2");
  await page.click("#inspect-close");
  await page.setViewportSize({width: widths[1], height: 800});
  await openRecording(6);
  await checkWidth(widths[1]);
  await checkReturn();
  await checkWidth(widths[1]);
  await checkShortage();
  await checkWidth(widths[1]);
  await feedback.scrollIntoViewIfNeeded();
  await expect(feedback).toBeInViewport({ratio: 0.95});
  await page.screenshot({path: output("debug-narrow.png")});
  await page.click("#inspect-close");
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.inputValue("#scenario-json")), scenario);
  await page.click("#copy-close");
  // The shortage can also be the first and only stock check, in pieces.
  const single = {...scenario, commands: [{...scenario.commands[0], lines: [{sku: "SOCKET", milli: 41000}]}]};
  await page.setInputFiles("#file", {
    name: "single.json", mimeType: "application/json", buffer: Buffer.from(JSON.stringify(single)),
  });
  await expect(element("#history button")).toHaveCount(1);
  await openRecording(1, single);
  await shortage.click();
  await checkPosition(92);
  const first = Number(await choice.inputValue());
  assert.ok(first > 1 && first < 24 && first + 1 === await choice.locator("option").count());
  await expect(variable("Пара.Ключ")).toHaveText("SOCKET");
  await expect(variable("Пара.Значение")).toHaveText("41000");
  await expect(variable("Остатки[Пара.Ключ]")).toHaveText("40000");
  await expect(feedback).toHaveText("Совпадение 1 из 1. SOCKET · нужно 41 шт., есть 40 шт. Не хватает 1 шт.");
  await checkWidth(widths[1]);
  await page.click("#inspect-close");
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.inputValue("#scenario-json")), single);
  await page.click("#copy-close");
  assert.deepEqual(errors, []);
  assert.deepEqual(requests, []);
  const receipt = {
    schema: 1, scope: "expense-browser-debug", source: process.env.GITHUB_SHA,
    run: process.env.GITHUB_RUN_ID, attempt: process.env.GITHUB_RUN_ATTEMPT,
    html: hash(file), client_module: hash(moduleFile), scenario: hash(fixture), screenshot: hash(output("debug.png")),
    narrow: hash(output("debug-narrow.png")), example: true, example_cancelled: true,
    browser: browser.version(), widths, offline: true, requests, native_session: false,
    step: 6, events, conditions, single_shortage: {sku: "SOCKET", event: first}, visits_at_89: visits, decision: 93, stack_depth: 2, scenario_unchanged: true,
  };
  writeFileSync(output("debug-browser.json"), JSON.stringify(receipt, null, 2) + "\n", {flag: "wx"});
} catch (error) {
  console.error({errors, requests});
  await page.screenshot({path: output("debug-failure.png"), fullPage: true}).catch(() => {});
  throw error;
} finally {
  await context.close();
  await browser.close();
}
