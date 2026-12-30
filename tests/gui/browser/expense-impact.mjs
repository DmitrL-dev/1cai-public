// Called on a fresh offline page at each width. Only the report crosses the
// browser boundary. The synthetic pins do not identify or authenticate backups.
import {expect} from "@playwright/test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import {resolve} from "node:path";

const fixture = resolve("rust/posting-core/fixtures/expense.json");
const limit = 1024 * 1024;
const json = file => JSON.parse(readFileSync(file, "utf8"));

// Project the hand-checked trace and the independent CLI register, never the
// WASM response. Keep absolute step numbers, including origins before 'after'.
function projection({scenario, trace}, full, after, through = 10) {
  const missing = trace.steps.slice(after, through).map(({document, op, revision, status, posted}, i) =>
    ({step: after + i + 1, document, op, revision, status, posted}));
  const result = {warehouse: scenario.warehouse, base_entries: after, current_entries: through,
    status: missing.length ? "extended" : "identical", missing, register: null};
  if (!missing.length) return result;
  const movements = full.movements.filter(move => move.step > after && move.step <= through);
  const opening = after ? trace.steps[after - 1].balances : scenario.opening;
  const balances = opening.map(({sku, milli}, i) => {
    const deltas = movements.filter(move => move.sku === sku).map(move => move.delta_milli);
    const issued = deltas.reduce((total, n) => total - Math.min(n, 0), 0);
    const returned = deltas.reduce((total, n) => total + Math.max(n, 0), 0);
    const closing = trace.steps[through - 1].balances[i];
    assert.deepEqual(closing, {sku, milli: milli - issued + returned});
    return {sku, opening_milli: milli, issued_milli: issued, returned_milli: returned, closing_milli: closing.milli};
  });
  const accepted = missing.filter(step => step.status === "OK");
  result.register = {...full, after, through, balances, movements,
    posted: accepted.filter(step => step.op === "post").length,
    cancelled: accepted.filter(step => step.op === "cancel").length, rejected: missing.length - accepted.length};
  return result;
}

function comparison(preview) {
  return {schema: "rentgen.expense.backup-comparison/1", base_sha256: "a".repeat(64),
    current_sha256: (preview.status === "identical" ? "a" : "b").repeat(64), ...preview};
}

export async function exerciseImpact(page) {
  const scenario = json(fixture);
  const expected = json("rust/posting-core/fixtures/expected.json");
  const full = json("output/expense/register.json");
  assert.deepEqual(expected.scenario, scenario);
  assert.deepEqual(projection(expected, full, 0).register, full);
  assert.equal(await page.evaluate(() => navigator.onLine), false);
  const el = selector => page.locator(selector);
  const dialog = el("#impact-dialog");
  const opener = el("#impact-open");
  const after = el("select#impact-after");
  const result = el('#impact-result[role="status"]');
  const data = (selector, keys) => el(selector).evaluateAll((items, fields) =>
    items.map(row => fields.map(field => row.dataset[field])), keys);
  const draft = () => el("#invoice input, #invoice select").evaluateAll(fields =>
    fields.map(field => [field.value, field.disabled]));

  async function check(view, state) {
    await expect(result).toHaveAttribute("data-state", state);
    await expect(result).toBeVisible();
    await expect(result).toHaveText(/\S/);
    await expect(after).toHaveValue(String(view.base_entries));
    await expect(el("#impact-empty")).toBeVisible({visible: !view.missing.length});
    if (view.missing.length) await expect(el("#impact-content")).toBeVisible();
    assert.deepEqual(await data("#impact-steps li", ["step", "status", "document"]),
      view.missing.map(item => [String(item.step), item.status, item.document]));
    assert.deepEqual(await data("#impact-balances tr", ["sku", "current", "return"]),
      (view.register?.balances ?? []).map(item => [item.sku, String(item.closing_milli), String(item.opening_milli)]));
    assert.deepEqual(await data("#impact-movements tr", ["step", "sku", "milli", "origin"]),
      (view.register?.movements ?? []).map(move =>
        [String(move.step), move.sku, String(move.delta_milli), String(move.reverses_step ?? "")]));
    assert.ok(await dialog.evaluate(node => node.clientWidth > 0 && node.scrollWidth <= node.clientWidth + 1));
  }

  async function preview(boundary, through = 10) {
    const view = projection(expected, full, boundary, through);
    const input = {...scenario, commands: scenario.commands.slice(0, through)};
    const actual = await page.evaluate(([s, n]) => window.expenseImpact(s, n), [input, boundary]);
    assert.deepEqual(actual, {ok: true, preview: view});
    await check(view, "preview");
    return view;
  }

  async function open(count) {
    await expect(el("#history button[data-step]")).toHaveCount(count);
    await opener.press("Enter");
    await expect(dialog).toBeVisible();
    await expect(el("#impact-title")).toBeFocused();
    assert.deepEqual(await after.locator("option").evaluateAll(items => items.map(item => item.value)),
      Array.from({length: count + 1}, (_, i) => String(i)));
    await preview(Math.max(0, count - 1), count);
  }

  async function close(escape) {
    if (escape) await page.keyboard.press("Escape");
    else await el("#impact-close").click();
    await expect(dialog).toBeHidden();
    await expect(opener).toBeFocused();
  }

  const load = raw => el('input[type="file"]#impact-file').setInputFiles({
    name: "comparison.json", mimeType: "application/json", buffer: Buffer.from(raw),
  });
  const verify = raw => page.evaluate(([s, text]) => window.expenseVerifyComparison(s, text), [scenario, raw]);
  async function valid(view, padded = false) {
    const supplied = comparison(view);
    const raw = JSON.stringify(supplied) + "\n";
    const text = padded ? raw + " ".repeat(limit - Buffer.byteLength(raw)) : raw;
    assert.deepEqual(await verify(text), {ok: true, comparison: supplied});
    await load(text);
    await check(view, "verified");
    return text;
  }

  async function lateComparison(raw) {
    // Delay delivery of the real bytes for this selection only. Finish the
    // native read before changing steps, since the change clears the input.
    const gate = await el("#impact-file").evaluateHandle(input => {
      let bytes, delivery, release;
      input.addEventListener("change", () => {
        const file = input.files[0];
        file.arrayBuffer = () => {
          delete file.arrayBuffer;
          bytes = file.arrayBuffer();
          delivery = new Promise(resolve => { release = resolve; });
          return delivery;
        };
      }, {capture: true, once: true});
      return {
        text: async () => new TextDecoder().decode(await bytes),
        // The app is already awaiting delivery, so its handler resumes first.
        finish: async () => { release(await bytes); await delivery; },
      };
    });
    try {
      await load(raw);
      await expect(result).toHaveAttribute("data-state", "pending");
      assert.equal(await gate.evaluate(read => read.text()), raw);
      await after.selectOption("7");
      const view = await preview(7);
      const visible = await dialog.innerText();
      await gate.evaluate(read => read.finish());
      await check(view, "preview");
      await expect(el("#impact-pins")).toBeHidden();
      await expect(el('#impact-balances tr[data-sku="CABLE"] td')).toHaveText(["117,5", "100", "-17,5"]);
      assert.equal(await dialog.innerText(), visible);
    } finally {
      await gate.dispose();
    }
  }

  async function refused(raw) {
    // Every bad file replaces a visible success. An old error cannot pass twice.
    await expect(result).toHaveAttribute("data-state", "verified");
    assert.equal((await verify(raw)).ok, false);
    await load(raw);
    await expect(result).toHaveAttribute("data-state", "error");
    await expect(el("#impact-content")).toBeHidden();
  }

  await open(0);
  await close(true);
  // A stale request leaves the first posting active. It is still a rejection.
  const prefix = {...scenario, commands: scenario.commands.slice(0, 2)};
  await el("#file").setInputFiles({name: "prefix.json", mimeType: "application/json",
    buffer: Buffer.from(JSON.stringify(prefix))});
  await open(2);
  await expect(el("#impact-steps li")).toHaveAttribute("data-status", "STALE_REVISION");
  await close(false);

  await el("#file").setInputFiles(fixture);
  await expect(el("#history button[data-step]")).toHaveCount(10);
  await el("#lines input").first().fill("3,333");
  await el("#lines select").nth(1).selectOption("SOCKET");
  const selected = el('#history button[data-step="6"]');
  await selected.click();
  await expect(el("#lines input").first()).toHaveValue("3,333");
  await expect(el("#lines select").nth(1)).toHaveValue("SOCKET");
  const before = await draft();
  await open(10);
  await after.selectOption("0");
  await preview(0);
  await after.selectOption("1");
  const all = await preview(1);
  const rejected = all.missing.filter(item => item.status !== "OK").map(item => item.step);
  assert.deepEqual(rejected, [2, 3, 4, 5, 6]);
  const tail = projection(expected, full, 6);
  assert.deepEqual(tail.register.movements.filter(move => move.step === 8 && move.sku === "CABLE")
    .map(move => [move.delta_milli, move.reverses_step]), [[12500, 1]]);
  await lateComparison(await valid(tail));
  await after.selectOption("10");
  await valid(await preview(10));
  await after.selectOption("6");
  await preview(6);

  const changed = JSON.parse(await valid(all));
  changed.missing[0].status = "OK";
  await refused(JSON.stringify(changed));
  const wrong = JSON.parse(await valid(tail));
  wrong.register.balances[0].closing_milli++;
  await refused(JSON.stringify(wrong));
  const raw = await valid(tail);
  const duplicate = raw.replace('"after":6', '"after":6,"after":6');
  assert.notEqual(duplicate, raw);
  await refused(duplicate);
  const boundary = await valid(tail, true);
  await refused(boundary + " ");
  await close(true);

  await expect(selected).toHaveAttribute("aria-current", "step");
  await expect(el("#status")).toHaveAttribute("data-status", "INSUFFICIENT_STOCK");
  await el("#copy-open").click();
  assert.deepEqual(JSON.parse(await el("#scenario-json").inputValue()), scenario);
  await el("#copy-close").click();
  assert.deepEqual(await draft(), before);
  await open(10);
  await valid(tail);
  await dialog.evaluate(node => node.scrollTo({top: 0, behavior: "instant"}));
  await expect(el("#impact-title")).toBeInViewport();
  return {
    steps: tail.current_entries, after: tail.base_entries, missing: tail.missing.length,
    movements: tail.register.movements.length, reversal: [8, 1], rejected_steps: rejected,
    empty_history: true, single_rejection: true, register_matched: true, comparison_matched: true,
    synthetic_pins: true, changed_register_rejected: true, changed_rejection_rejected: true,
    duplicate_rejected: true, limit_bytes: limit, stale_result_cleared: true,
    scenario_unchanged: true, draft_unchanged: true, focus_restored: true,
  };
}
