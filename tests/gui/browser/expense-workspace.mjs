// The same work is recovered from a download, pasted text and a sandboxed HTML
// field. Every check drives the offline form. No injected storage or server.
import {expect} from "@playwright/test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";

async function documentCode(form, code) {
  const number = form.locator("#document");
  await number.fill(code);
  await number.press("Tab");
  await expect(number).toHaveValue(code);
}

async function rows(form) {
  return form.locator("#lines tr").evaluateAll(all => all.map(row => ({
    sku: row.querySelector("select").value, value: row.querySelector("input").value,
  })));
}

async function exportScenario(form, expected) {
  await form.locator("#copy-open").click();
  assert.deepEqual(JSON.parse(await form.locator("#scenario-json").inputValue()), expected);
  await form.locator("#copy-close").click();
}

async function intact(form, expected) {
  await expect(form.locator("#warehouse")).toHaveText("SKLAD-01");
  await expect(form.locator("#document")).toHaveValue("RN-001");
  await expect(form.locator("#document")).toBeDisabled();
  await expect(form.locator("#correction-apply")).toBeEnabled();
  await expect(form.locator("#revision")).toHaveText("3");
  await expect(form.locator("#state")).toHaveText("Проведена");
  await expect(form.locator("#history button")).toHaveCount(10);
  await expect(form.locator("#history button[data-step='6']")).toHaveAttribute("aria-current", "step");
  await expect(form.locator("#status")).toHaveAttribute("data-status", "INSUFFICIENT_STOCK");
  await expect(form.locator("#balances [data-sku='CABLE'] [data-milli='107500']")).toHaveCount(1);
  assert.deepEqual(await rows(form), expected.correction.rows);
}

async function preview(form, raw, sandbox = false) {
  await form.locator("#workspace-open").press("Enter");
  await expect(form.locator("#workspace-dialog")).toBeVisible();
  await expect(form.locator("#workspace-error")).toBeEmpty();
  await expect(form.locator("#workspace-list li")).toHaveCount(3);
  await expect(form.locator("#workspace-active")).toHaveText("RN-001");
  await expect(form.locator("#workspace-step")).toHaveText("6 из 10");
  await expect(form.locator("#workspace-step-document")).toHaveText("RN-002");
  await expect(form.locator("#workspace-step-document")).toBeVisible();
  await expect(form.locator("#workspace-list li span")).toHaveText([
    "Исправление · 2 строки", "Черновик · 3 строки", "Черновик · 1 строка",
  ]);
  if (sandbox) await expect(form.locator("#workspace-save")).toBeHidden();
  await form.locator("#workspace-show").press("Enter");
  await expect(form.locator("#workspace-json")).toHaveValue(raw);
  await form.locator("#workspace-show").click();
  await expect(form.locator("#workspace-json")).toHaveValue("");
  await expect(form.locator("#workspace-json")).toBeHidden();
}

// The file picker and the text-only embedded field use the same Rust gate.
// A choice to replace is distinct from accepting a continuation.
async function advanceWorkspace(form, raw, advanced, captureChoice = null) {
  const original = JSON.parse(raw);
  const after = JSON.parse(advanced);
  const next = structuredClone(original.scenario);
  const issue = document => ({op:"post",document,expected_revision:0,lines:[{sku:"SOCKET",milli:1000}]});
  next.commands.push(issue("RN-004"), issue("RN-002"));
  assert.deepEqual(after, {...original, scenario:next});
  const open = async value => {
    const text = JSON.stringify(value);
    if (captureChoice) {
      await form.setInputFiles("#file", {name:"history.json", mimeType:"application/json", buffer:Buffer.from(text)});
    } else {
      await form.locator("#copy-open").click();
      await form.locator("#paste-mode").click();
      await form.locator("#paste-json").fill(text);
      await form.locator("#paste-open").press("Enter");
    }
    await expect(form.locator("#replace-cancel")).toBeFocused();
  };
  const action = form.locator("#advance-history");
  const info = form.locator("#advance-info");
  const cancel = async () => {
    await form.locator("#replace-cancel").click();
    if (!captureChoice) await form.locator("#copy-close").click();
    await intact(form, original);
  };
  const conflict = structuredClone(original.scenario);
  conflict.commands.push(issue("RN-003"), {op:"cancel",document:"RN-003",expected_revision:1,lines:[]});
  const altered = structuredClone(next);
  altered.commands[1].lines[0].milli = 2000;
  for (const [scenario, message] of [[conflict,"Ревизия RN-003 изменилась с 0 до 2"],[altered,"начальные остатки"],[original.scenario,"Новых шагов нет"]]) {
    await open(scenario);
    await expect(action).toBeHidden();
    await expect(info).toContainText(message);
    await cancel();
  }
  await open(next);
  await expect(action).toBeVisible();
  await expect(info).toContainText("с 10 до 12");
  await expect(info).toContainText("Исправление останется открытым");
  assert.ok(await form.locator("#replace-dialog").evaluate(n => n.scrollWidth <= n.clientWidth));
  if (captureChoice) await captureChoice();
  await cancel();
  await open(next);
  await action.press("Enter");
  await expect(form.locator("#replace-dialog")).toBeHidden();
  await expect(form.locator("#copy-dialog")).toBeHidden();
  await expect(form.locator("#notice")).toContainText("История обновлена. Всего шагов — 12. Черновиков в форме — 2.");
  await expect(form.locator("#history button")).toHaveCount(12);
  await expect(form.locator("#history button[data-step='6']")).toHaveAttribute("aria-current","step");
  await expect(form.locator("#revision")).toHaveText("3");
  await expect(form.locator("#correction-apply")).toBeEnabled();
  assert.deepEqual(await rows(form), original.correction.rows);
  await form.locator("#workspace-open").click();
  await expect(form.locator("#workspace-step")).toHaveText("6 из 12");
  await form.locator("#workspace-show").click();
  await expect(form.locator("#workspace-json")).toHaveValue(advanced);
  await form.locator("#workspace-close").click();
  await form.locator("#history button[data-step='12']").click();
  await expect(form.locator("#status")).toHaveAttribute("data-status","STALE_REVISION");
  await expect(form.locator("#balances [data-sku='SOCKET'] [data-milli='33000']")).toHaveCount(1);
  await exportScenario(form, next);
  // Restore the original file through an explicit replacement. Draft copies
  // are never offered as a source for an automatic history update.
  await open(original);
  await expect(action).toBeHidden();
  await form.locator("#replace-confirm").click();
  await intact(form, original);
  return {steps:12, inspected:6, socket_milli:33000, revision:3, refusals:3, retained:true};
}

export async function saveEditedWorkspace(page, {raw, sample, fits, capture, advanced, captureChoice}) {
  const expected = JSON.parse(raw);
  assert.deepEqual(expected.scenario, sample);
  await page.click("#workspace-open");
  await expect(page.locator("#workspace-step")).toHaveText("На начало");
  await expect(page.locator("#workspace-step-document")).toBeHidden();
  await page.click("#workspace-close");
  await page.setInputFiles("#file", {name:"history.json", mimeType:"application/json",
    buffer:Buffer.from(JSON.stringify(sample))});
  await expect(page.locator("#document")).toHaveValue("RN-002");
  const fields = page.locator("#lines input");
  // An invalid draft stays on screen. Export must never silently omit it.
  await fields.first().fill("12 мл");
  await page.click("#workspace-open");
  await expect(page.locator("#workspace-save")).toBeDisabled();
  await expect(page.locator("#workspace-error")).toContainText("RN-002, строка 1");
  await expect(page.locator("#workspace-step")).toHaveText("10 из 10");
  await expect(page.locator("#workspace-step-document")).toBeHidden();
  await page.click("#workspace-close");
  await expect(fields.first()).toHaveValue("12 мл");
  for (const [i, line] of expected.drafts[0].rows.entries()) await fields.nth(i).fill(line.value);
  await documentCode(page, "RN-003");
  await fields.first().fill("0,0001");
  await documentCode(page, "RN-001");
  await page.click("#correction-open");
  await fields.first().fill("8");
  await page.click("#history button[data-step='6']");
  await intact(page, expected);
  await exportScenario(page, sample);
  await preview(page, raw);
  await fits();
  const modal = page.locator("#workspace-dialog");
  await modal.evaluate(node => { node.scrollTop = 0; });
  assert.ok(await modal.evaluate(node => node.scrollWidth <= node.clientWidth));
  await capture();
  const [file] = await Promise.all([page.waitForEvent("download"), page.click("#workspace-save")]);
  assert.equal(file.suggestedFilename(), "rentgen-SKLAD-01-workspace.json");
  assert.equal(await file.failure(), null);
  const bytes = readFileSync(await file.path());
  assert.deepEqual(bytes, Buffer.from(raw));
  await page.click("#workspace-close");
  await intact(page, expected);
  await exportScenario(page, sample);
  const advance = await advanceWorkspace(page, raw, advanced, captureChoice);
  return {bytes, advance};
}

export async function pasteWorkspace(form, raw, advanced, sandbox = false) {
  const expected = JSON.parse(raw);
  await form.locator("#copy-open").click();
  await form.locator("#paste-mode").click();
  const target = form.locator("#paste-json");
  const submit = form.locator("#paste-open");
  await target.fill(raw);
  await submit.press("Enter");
  await expect(form.locator("#replace-cancel")).toBeFocused();
  await form.locator("#replace-cancel").click();
  await expect(target).toHaveValue(raw);
  await expect(submit).toBeFocused();
  await submit.click();
  await form.locator("#replace-confirm").click();
  await expect(form.locator("#copy-dialog")).toBeHidden();
  await intact(form, expected);
  await preview(form, raw, sandbox);
  await form.locator("#workspace-close").click();
  await exportScenario(form, expected.scenario);
  const advance = await advanceWorkspace(form, raw, advanced);
  await form.locator("#correction-discard").click();
  await expect(form.locator("#lines input").first()).toHaveValue("6");
  await expect(form.locator("#history button")).toHaveCount(10);
  await expect(form.locator("#documents option[value='RN-003']")).toHaveCount(1);
  await form.locator("#workspace-open").click();
  await form.getByRole("button", {name:"Вернуться к черновику RN-003"}).click();
  assert.deepEqual(await rows(form), expected.drafts[1].rows);
  await form.locator("#post").click();
  assert.equal(await form.locator("#lines input").first().evaluate(input => input.validity.customError), true);
  await expect(form.locator("#history button")).toHaveCount(10);
  await documentCode(form, "RN-002");
  assert.deepEqual(await rows(form), expected.drafts[0].rows);
  await form.locator("#workspace-open").click();
  await expect(form.locator("#workspace-step-document")).toBeHidden();
  await expect(form.locator("#workspace-step-document")).toBeEmpty();
  await form.locator("#workspace-close").click();
  await exportScenario(form, expected.scenario);
  return {advance, workspace_matched:true, drafts_preserved:true, unsubmitted:true};
}

async function splitWorkspace(page, original) {
  const full = {...original, active:"RN-003", correction:null, drafts:[...original.drafts]};
  for (let i = 1; i <= 30; i++) full.drafts.push({
    document:"D" + String(i).padStart(31,"0"), rows:[{sku:"SOCKET", value:String(i) + ","}],
  });
  const loadCopy = async buffer => {
    await page.setInputFiles("#file", {name:"work.json", mimeType:"application/json", buffer});
    await page.click("#replace-confirm");
    await expect(page.locator("#history button")).toHaveCount(10);
    await expect(page.locator("#history button[data-step='6']")).toHaveAttribute("aria-current", "step");
  };
  await loadCopy(Buffer.from(JSON.stringify(full)));
  await documentCode(page, "RN-004");
  await page.locator("#lines input").first().fill(" 1,");
  const active = {document:"RN-004", rows:[{sku:"CABLE", value:" 1,"}]};
  await page.click("#workspace-open");
  const part = page.locator("#workspace-part");
  const preview = page.locator("#workspace-json");
  await expect(part).toBeFocused();
  await expect(page.locator("#workspace-save")).toBeDisabled();
  await expect(page.locator("#workspace-show")).toBeDisabled();
  const copies = [];
  for (const i of [1, 2]) {
    await part.selectOption(String(i));
    await expect(page.locator("#workspace-active")).toHaveText(active.document);
    await expect(page.locator("#workspace-step-document")).toHaveText("RN-002");
    await expect(preview).toBeHidden();
    await expect(preview).toHaveValue("");
    await page.click("#workspace-show");
    const chosen = i === 1 ? full.drafts.slice(0,31) : full.drafts.slice(31);
    const expected = {...full, active:active.document, drafts:[active, ...chosen]};
    await expect(preview).toHaveValue(JSON.stringify(expected));
    const [file] = await Promise.all([page.waitForEvent("download"), page.click("#workspace-save")]);
    assert.equal(file.suggestedFilename(), "rentgen-SKLAD-01-workspace-" + i + "-of-2.json");
    assert.equal(await file.failure(), null);
    const buffer = readFileSync(await file.path());
    assert.deepEqual(buffer, Buffer.from(JSON.stringify(expected)));
    copies.push(buffer);
  }
  await page.click("#workspace-close");
  await exportScenario(page, original.scenario);
  const restored = new Map();
  for (const buffer of copies) {
    await loadCopy(buffer);
    await expect(page.locator("#document")).toHaveValue(active.document);
    assert.deepEqual(await rows(page), active.rows);
    await page.click("#workspace-open");
    await expect(part).toBeHidden();
    await page.click("#workspace-show");
    await expect(preview).toHaveValue(buffer.toString("utf8"));
    for (const draft of JSON.parse(await preview.inputValue()).drafts) restored.set(draft.document, draft.rows);
    await page.click("#workspace-close");
  }
  assert.deepEqual([...restored], [active, ...full.drafts].map(d => [d.document, d.rows]));
  await exportScenario(page, original.scenario);
  return {files:copies.length, drafts:restored.size, active:active.document, inspected:6};
}

export async function reopenWorkspace(page, bytes) {
  const raw = bytes.toString("utf8");
  const expected = JSON.parse(raw);
  await page.setInputFiles("#file", {name:"rentgen-SKLAD-01-workspace.json",
    mimeType:"application/json", buffer:bytes});
  await expect(page.locator("#notice")).toContainText("Рабочая копия открыта");
  await intact(page, expected);
  await exportScenario(page, expected.scenario);
  const stale = structuredClone(expected);
  stale.correction.expected_revision = 2;
  const duplicate = raw.replace('"value":"12,"', '"value":"1","value":"12,"');
  assert.notEqual(raw, duplicate);
  const refused = [JSON.stringify(stale), duplicate, JSON.stringify({...expected, trace:{steps:[]}})];
  await page.click("#copy-open");
  await page.click("#paste-mode");
  for (const bad of refused) {
    await page.fill("#paste-json", bad);
    await page.click("#paste-open");
    await expect(page.locator("#replace-dialog")).toBeHidden();
    await expect(page.locator("#paste-result")).toContainText("INVALID_WORKSPACE");
  }
  await page.click("#copy-close");
  await intact(page, expected);
  await page.setInputFiles("#file", {name:"oversize.json", mimeType:"application/json",
    buffer:Buffer.concat([bytes, Buffer.alloc(262145 - bytes.length, 32)])});
  await expect(page.locator("#notice")).toContainText("256 КиБ");
  await intact(page, expected);
  // The edited quantity only becomes effective after explicit confirmation.
  await page.click("#correction-apply");
  await expect(page.locator("#history button")).toHaveCount(12);
  await expect(page.locator("#revision")).toHaveText("5");
  await expect(page.locator("#balances [data-sku='SOCKET'] [data-milli='32000']")).toHaveCount(1);
  const updated = structuredClone(expected.scenario);
  updated.commands.push({op:"cancel", document:"RN-001", expected_revision:3, lines:[]},
    {op:"post", document:"RN-001", expected_revision:4,
      lines:[{sku:"SOCKET", milli:8000}, {sku:"CABLE", milli:2500}]});
  await exportScenario(page, updated);
  await documentCode(page, "RN-002");
  assert.deepEqual(await rows(page), expected.drafts[0].rows);
  await documentCode(page, "RN-003");
  assert.deepEqual(await rows(page), expected.drafts[1].rows);
  return {steps_before:10, steps_after:12, revision:5, socket_milli:32000,
    refused:refused.length + 1, drafts_preserved:true, split:await splitWorkspace(page, expected)};
}
