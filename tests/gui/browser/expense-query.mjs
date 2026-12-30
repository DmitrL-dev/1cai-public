// Compare the offline query engine and editor with the same run's Linux CLI.
import {chromium, expect} from "@playwright/test";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {readFileSync, writeFileSync} from "node:fs";
import {resolve} from "node:path";
import {pathToFileURL} from "node:url";

const output = name => resolve("output/expense", name);
const fixture = name => resolve("rust/posting-core/fixtures", name);
const json = path => JSON.parse(readFileSync(path, "utf8"));
const hash = path => createHash("sha256").update(readFileSync(path)).digest("hex");
const file = output("rentgen-expense.html");
const url = pathToFileURL(file).href;
const scenario = json(fixture("expense.json"));
const raw = readFileSync(fixture("query.json"), "utf8");
const request = JSON.parse(raw);
const golden = json(output("query.json"));
const {source, run, attempt, html, scenario: inputHash, query_input, query} = json(output("verification.json"));
assert.equal(source, process.env.GITHUB_SHA);
assert.equal(run, process.env.GITHUB_RUN_ID);
assert.equal(attempt, process.env.GITHUB_RUN_ATTEMPT);
assert.equal(html, hash(file));
assert.equal(inputHash, hash(fixture("expense.json")));
assert.equal(query_input, hash(fixture("query.json")));
assert.equal(query, hash(output("query.json")));
assert.deepEqual([request.after, request.through, request.parameters], [6, 8, {Товар: "CABLE"}]);
assert.deepEqual(golden.rows, [["CABLE", 107500, 7500, 12500, 112500]]);

const widths = [1280, 360];
const browser = await chromium.launch({channel: "chromium", headless: true, chromiumSandbox: true});
const context = await browser.newContext({
  viewport: {width: widths[0], height: 960}, locale: "ru-RU", offline: true, serviceWorkers: "block",
});
const page = await context.newPage();
page.setDefaultTimeout(10000);
const requests = [];
const errors = [];
context.on("request", item => { if (item.url() !== url) requests.push(item.resourceType()); });
page.on("websocket", () => requests.push("websocket"));
page.on("pageerror", () => errors.push("pageerror"));
page.on("console", item => { if (item.type() === "error") errors.push("console.error"); });
const element = selector => page.locator(selector);
const register = element("#register-dialog");
const dialog = element("#query-dialog");
const editor = element("textarea#query-editor");
const params = element("textarea#query-params");
const result = element("#query-result");
const rows = element("#query-body tr");
const error = element('#query-error[role="alert"]');
const draft = () => element("#invoice input, #invoice select").evaluateAll(fields =>
  fields.map(field => [field.value, field.disabled]));
const call = text => page.evaluate(([input, payload]) => window.expenseQuery(input, payload), [scenario, text]);
const duplicate = '{"Товар":"SOCKET","Товар":"CABLE"}';
const badFilter = "ВЫБРАТЬ Товар ИЗ Обороты ГДЕ Товар = &Документ";
const descending = "ВЫБРАТЬ Шаг, Документ, Количество, ОтменяетШаг ИЗ Движения\n" +
  "ГДЕ Товар = &Товар УПОРЯДОЧИТЬ ПО Шаг УБЫВ";
const moves = [[7, "RN-002", -7500, null], [8, "RN-001", 12500, 1]];

async function openQuery() {
  await expect(register).toBeVisible();
  await expect(element("#register-after")).toHaveValue("6");
  await expect(element("#register-through")).toHaveValue("8");
  await expect(element('#register-balances input[value="CABLE"]')).toBeChecked();
  await register.locator("#query-open").press("Enter");
  await expect(dialog).toBeVisible();
  await expect(editor).toBeVisible();
  await expect(params).toBeVisible();
}

async function populated(count) {
  await expect(result).toBeVisible();
  await expect(error).toBeHidden();
  await expect(element("#query-empty")).toBeHidden();
  await expect(rows).toHaveCount(count);
}

async function balances() {
  await populated(1);
  const normalize = text => text.trim().replace(/\s+/g, " ");
  assert.equal(normalize(await editor.inputValue()), normalize(request.text));
  assert.deepEqual(JSON.parse(await params.inputValue()), request.parameters);
  await expect(rows).toContainText("CABLE");
  const amounts = await rows.locator("td[data-milli]").evaluateAll(cells => cells.map(cell => Number(cell.dataset.milli)));
  assert.deepEqual(amounts, golden.rows[0].slice(1));
}

async function documents(expected) {
  await populated(expected.length);
  for (const [i, [step, document, amount, origin]] of expected.entries()) {
    const row = rows.nth(i);
    await expect(row.locator("button[data-step]")).toHaveAttribute("data-step", String(step));
    await expect(row).toContainText(document);
    await expect(row.locator("td[data-milli]")).toHaveAttribute("data-milli", String(amount));
    const link = row.locator("button[data-origin]");
    if (origin === null) await expect(link).toHaveCount(0);
    else await expect(link).toHaveAttribute("data-origin", String(origin));
  }
}

async function rejectEdit(field, value, code) {
  await field.fill(value);
  await expect(result).toBeHidden();
  await page.click("#query-execute");
  await expect(error).toBeVisible();
  await expect(error).toHaveAttribute("data-error", code);
  await expect(error).toHaveText(/\S/);
  await expect(result).toBeHidden();
  await expect(rows).toHaveCount(0);
}

async function rejectChangedResponses() {
  // Corrupt only the reply to this one click. The next request uses the real host again.
  for (const change of ["kind", "warehouse", "after", "through", "origin", "message"]) {
    await page.evaluate(change => {
      const original = window.expenseQuery;
      try {
        window.expenseQuery = (...args) => {
          const reply = original(...args);
          const data = reply.result;
          if (change === "kind") data.columns[0].kind = "unsupported";
          else if (change === "warehouse") data.warehouse = "SKLAD-02";
          else if (change === "origin") data.rows[1][data.columns.findIndex(c => c.kind === "origin")] = 7;
          else if (change === "message") return {ok: false, error: "<b>UNTRUSTED_QUERY_TEXT</b>"};
          else data[change]--;
          return reply;
        };
        document.getElementById("query-execute").click();
      } finally {
        window.expenseQuery = original;
      }
    }, change);
    await expect(error).toBeVisible();
    await expect(error).toHaveAttribute("data-error", change === "message" ? "QUERY_FAILED" : "QUERY_RESULT_MISMATCH");
    await expect(error).not.toContainText("UNTRUSTED_QUERY_TEXT");
    await expect(result).toBeHidden();
    await expect(rows).toHaveCount(0);
  }
  await page.click("#query-execute");
  await documents(moves);
}

async function checkWidth(width) {
  const boxes = await page.evaluate(() => [document.documentElement, document.querySelector("#query-dialog")]
    .map(node => [node.clientWidth, node.scrollWidth, node.getBoundingClientRect().width]));
  assert.equal(boxes[0][0], width);
  for (const [client, content, box] of boxes) {
    assert.ok(client > 0 && content <= client + 1 && box <= width + 1, [width, client, content, box].join(" "));
  }
}

async function follow(link, step, delta, before) {
  await rows.locator(link).click();
  await expect(dialog).toBeHidden();
  await expect(register).toBeHidden();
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
  await page.click("#register-open");
  await page.click("#query-open");
  await editor.fill("ВЫБРАТЬ Товар ИЗ Обороты");
  await params.fill("{}");
  await page.click("#query-execute");
  await populated(4);
  await page.click("#query-close");
  await page.click("#register-close");
  await page.setInputFiles("#file", fixture("expense.json"));
  await expect(element("#history button")).toHaveCount(10);
  await expect(editor).toHaveValue("");
  await expect(params).toHaveValue("");
  await expect(rows).toHaveCount(0);
  assert.deepEqual(await call(raw), {ok: true, result: golden});
  const reverse = await call(JSON.stringify({...request, text: descending}));
  assert.equal(reverse.ok, true);
  assert.deepEqual(reverse.result.rows, moves.toReversed());
  // Keep duplicate keys intact until the Rust decoder sees the original bytes.
  const changed = fields => JSON.stringify({...request, ...fields});
  const repeated = changed({parameters: null}).replace('"parameters":null', '"parameters":' + duplicate);
  for (const [invalid, code] of [
    [changed({parameters: {}}), "INVALID_QUERY_PARAMETER"],
    [changed({parameters: {Товар: 7}}), "INVALID_QUERY_PARAMETER"],
    [repeated, "INVALID_QUERY"],
    [changed({text: badFilter}), "INVALID_QUERY_PARAMETER"],
    [changed({text: "ВЫБРАТЬ Товар ИЗ Обороты ГДЕ Товар > &Товар"}), "INVALID_QUERY_OPERATOR"],
    [changed({after: 9}), "INVALID_RANGE"],
    [changed({through: 4294967296}), "INVALID_RANGE"],
  ]) {
    assert.deepEqual(await call(invalid), {ok: false, error: code});
  }

  await element("#lines input").first().fill("3,333");
  await element("#lines select").nth(1).selectOption("SOCKET");
  const before = await draft();
  await page.click("#register-open");
  await element("#register-after").selectOption("6");
  await element("#register-through").selectOption("8");
  await openQuery();
  await balances();
  await expect(element("#query-period")).toContainText("SKLAD-01 · Шаги 7–8");
  await expect(element("#query-title")).toBeFocused();
  for (const id of ["close", "balances", "documents", "editor", "params", "execute"]) {
    await page.keyboard.press("Tab");
    await expect(element("#query-" + id)).toBeFocused();
  }
  await page.keyboard.press("Shift+Tab");
  await expect(params).toBeFocused();
  await rejectEdit(params, duplicate, "INVALID_QUERY");
  await page.click("#query-balances");
  await balances();
  await rejectEdit(editor, badFilter, "INVALID_QUERY_PARAMETER");
  await editor.fill("ВЫБРАТЬ Шаг ИЗ Движения ГДЕ Шаг > &Шаг");
  // Parsing and stringifying before the Rust call would turn 8.0 into an accepted integer.
  await rejectEdit(params, '{"Шаг":8.0}', "INVALID_QUERY_PARAMETER");
  await params.fill('{"Шаг":8}');
  await page.click("#query-execute");
  await expect(error).toBeHidden();
  await expect(element("#query-empty")).toBeVisible();
  await expect(rows).toHaveCount(0);

  await page.click("#query-documents");
  await documents(moves);
  await rejectChangedResponses();
  await expect(editor).toHaveValue(/ИЗ\s+Движения/iu);
  assert.deepEqual(JSON.parse(await params.inputValue()), request.parameters);
  await expect(rows.locator("td[data-milli]")).toHaveText(["-7,5 м", "+12,5 м"]);
  await expect(rows.last().locator('td[data-kind="origin"]')).toContainText("до интервала");
  await checkWidth(widths[0]);
  await expect(editor).toBeInViewport();
  await expect(rows.first()).toBeInViewport();
  await expect(rows.last()).toBeInViewport();
  await page.screenshot({path: output("query.png")});
  await editor.fill(descending);
  await expect(result).toBeHidden();
  await editor.press("Control+Enter");
  await documents(moves.toReversed());
  await params.fill('{"Товар":"SOCKET"}');
  await expect(result).toBeHidden();
  await params.press("Meta+Enter");
  await documents([[8, "RN-001", 4000, 1]]);
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(element("#query-open")).toBeFocused();
  await openQuery();
  await expect(editor).toHaveValue(descending);
  await expect(params).toHaveValue('{"Товар":"SOCKET"}');
  await params.fill('{"Товар":"CABLE"}');
  await page.click("#query-close");
  await expect(dialog).toBeHidden();
  await expect(element("#query-open")).toBeFocused();
  await openQuery();
  await expect(editor).toHaveValue(descending);
  await expect(params).toHaveValue('{"Товар":"CABLE"}');
  await expect(result).toBeHidden();
  await page.click("#query-documents");
  await documents(moves);
  await follow('button[data-step="8"]', 8, 12500, before);

  await page.setViewportSize({width: widths[1], height: 800});
  await page.click("#register-open");
  await openQuery();
  await page.click("#query-documents");
  await documents(moves);
  await checkWidth(widths[1]);
  await follow('button[data-origin="1"]', 1, -12500, before);
  await page.click("#copy-open");
  assert.deepEqual(JSON.parse(await page.inputValue("#scenario-json")), scenario);
  await page.click("#copy-close");
  assert.deepEqual(requests, []);
  assert.deepEqual(errors, []);
  const receipt = {
    schema: 1, scope: "expense-browser-query", source, run, attempt, html, scenario: inputHash,
    query_input, query, screenshot: hash(output("query.png")), browser: browser.version(), widths,
    offline: true, requests, native_session: false, interval: [6, 8], steps: [7, 8], reversal: [8, 1],
    scenario_unchanged: true, draft_unchanged: true,
  };
  writeFileSync(output("query-browser.json"), JSON.stringify(receipt, null, 2) + "\n", {flag: "wx"});
} catch (failure) {
  if (page.url() === url) await page.screenshot({path: output("query-failure.png"), fullPage: true}).catch(() => {});
  throw failure;
} finally {
  await context.close();
  await browser.close();
}
