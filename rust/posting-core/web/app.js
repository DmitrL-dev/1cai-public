(() => {
  "use strict";

  if (typeof window.expenseRun !== "function") return;

  const byId = id => document.getElementById(id);
  const lines = byId("lines");
  const number = byId("document");
  const sample = {
    schema: "rentgen.expense/1",
    warehouse: "SKLAD-01",
    opening: [
      { sku: "CABLE", milli: 120000 },
      { sku: "SOCKET", milli: 40000 },
      { sku: "SWITCH", milli: 24000 },
      { sku: "DUCT", milli: 75000 },
    ],
    commands: [],
  };
  const products = new Map([
    ["CABLE", { name: "Кабель 3 × 2,5 мм²", unit: "м" }],
    ["SOCKET", { name: "Розетка накладная", unit: "шт." }],
    ["SWITCH", { name: "Выключатель", unit: "шт." }],
    ["DUCT", { name: "Кабель-канал 20 × 10", unit: "м" }],
  ]);
  const reasons = {
    STALE_REVISION: "Ревизия документа устарела",
    ALREADY_POSTED: "Накладная уже проведена",
    NOT_POSTED: "Накладная ещё не проведена",
    UNKNOWN_SKU: "В накладной есть неизвестный товар",
    INSUFFICIENT_STOCK: "Недостаточно товара на складе",
    WAREHOUSE_MISMATCH: "Исправление относится к другому складу",
    INVALID_CORRECTION: "Проверьте строки исправленной накладной",
    HISTORY_FULL: "В истории нет места для двух шагов исправления",
    BSL_MISMATCH: "Результат встроенного исполнителя BSL расходится с расчётом склада",
    BSL_LIMIT: "Превышен лимит встроенного исполнителя BSL",
  };
  const drafts = new Map();
  const correctionError = byId("correction-error");
  let correction = null;
  let report;
  let active;
  let changed = false;
  let inspected = -1;

  function element(tag, text, className) {
    const node = document.createElement(tag);
    node.textContent = text;
    if (className) node.className = className;
    return node;
  }

  function notice(text = "", error = false) {
    byId("notice").textContent = text;
    byId("notice").dataset.tone = error ? "error" : "info";
  }

  function product(sku) {
    return products.get(sku) || { name: sku, unit: "ед." };
  }

  function quantity(milli) {
    return String(milli / 1000).replace(".", ",");
  }

  // Convert whole and fractional digits separately so input is never rounded.
  function readQuantity(input, allowZero = false) {
    const parts = /^([0-9]{1,9})(?:[.,]([0-9]{1,3}))?$/.exec(input.value.trim());
    const milli = parts && Number(parts[1]) * 1000 + Number((parts[2] || "").padEnd(3, "0"));
    if (milli === null || (!allowZero && !milli)) {
      input.setCustomValidity("Введите от " + (allowZero ? "0" : "0,001") +
        " до 999999999,999. После запятой допустимо до трёх цифр.");
      input.reportValidity();
      return null;
    }
    return milli;
  }

  function validCode(input) {
    if (/^[A-Z0-9_-]{1,32}$/.test(input.value)) return true;
    input.setCustomValidity("Введите от 1 до 32 символов. Допустимы A–Z, 0–9, дефис и подчёркивание.");
    input.reportValidity();
    return false;
  }

  document.addEventListener("input", event => event.target.setCustomValidity(""));

  function lastStep(code) {
    return report.trace.steps.findLast(step => step.document === code);
  }

  function currentRows() {
    return Array.from(lines.rows, row => ({
      sku: row.querySelector("select").value,
      value: row.querySelector("input").value,
    }));
  }

  function recordedLines(code) {
    // A rejected repost may contain different lines from the posted invoice.
    return report.scenario.commands.findLast((cmd, index) => {
      const step = report.trace.steps[index];
      return cmd.document === code && cmd.op === "post" && (!step.posted || step.status === "OK");
    })?.lines;
  }

  function rowsFor(code) {
    if (drafts.has(code)) return drafts.get(code);
    const items = recordedLines(code);
    if (items) return items.map(item => ({ sku: item.sku, value: quantity(item.milli) }));
    return [{ sku: report.scenario.opening[0].sku, value: "1" }];
  }

  function clearCorrectionError() {
    correctionError.textContent = "";
    delete correctionError.dataset.error;
  }

  function invoiceEdited() {
    if (correction) clearCorrectionError();
    else changed = true;
  }

  function appendRow({ sku, value }) {
    const row = byId("line").content.querySelector("tr").cloneNode(true);
    const select = row.querySelector("select");
    for (const item of report.scenario.opening) {
      select.add(new Option(product(item.sku).name, item.sku));
    }
    select.value = sku;
    if (!select.value) select.add(new Option(sku + " (нет в списке)", sku, false, true));
    function showProduct() {
      row.querySelector(".sku").textContent = select.value;
      row.querySelector(".unit").textContent = product(select.value).unit;
    }
    showProduct();
    select.addEventListener("change", showProduct);
    row.querySelector("input").value = value;
    row.querySelector("button").addEventListener("click", () => {
      const index = row.sectionRowIndex;
      row.remove();
      invoiceEdited();
      updateControls();
      (lines.rows[index] || lines.lastElementChild).querySelector("select").focus();
    });
    lines.append(row);
    return select;
  }

  function updateControls() {
    const step = lastStep(active);
    const posted = step?.posted ?? false;
    const used = report.trace.steps.length;
    const full = used >= 64;
    const editing = correction !== null;
    const locked = full || (posted && !editing);
    number.disabled = editing;
    byId("revision").textContent = step?.revision ?? 0;
    byId("state").textContent = posted ? "Проведена" : (step ? "Не проведена" : "Черновик");
    byId("state").dataset.tone = posted ? "success" : "neutral";
    byId("limit").hidden = !full;
    byId("correction-limit").hidden = !posted || used !== 63;
    byId("correction-note").hidden = !editing;
    byId("correction-open").hidden = !posted || editing;
    byId("correction-open").disabled = !posted || editing || used >= 63;
    byId("correction-apply").hidden = !editing;
    byId("correction-apply").disabled = !editing;
    byId("correction-discard").hidden = !editing;
    byId("post").hidden = posted;
    byId("post").disabled = full || posted;
    byId("cancel").hidden = editing;
    byId("cancel").disabled = full || !posted || editing;
    byId("add-line").disabled = locked || lines.rows.length >= 32;
    byId("line-count").textContent = lines.rows.length + " / 32";
    Array.from(lines.rows).forEach((row, index) => {
      row.querySelector(".index").textContent = index + 1;
      if (editing && !index) row.querySelector("input").setAttribute("aria-describedby", "correction-note");
      const labels = ["Товар", "Количество", "Удалить"];
      row.querySelectorAll("select, input, button").forEach((control, i) => {
        control.setAttribute("aria-label", labels[i] + ", строка " + (index + 1));
        control.disabled = locked || (i === 2 && lines.rows.length === 1);
      });
    });
  }

  function showRows(rows) {
    lines.replaceChildren();
    rows.forEach(appendRow);
    updateControls();
  }

  function showDocumentCode() {
    const full = byId("document-full");
    full.hidden = number.value.length < 10 || number.value.length > 32;
    full.textContent = full.hidden ? "" : number.value;
  }

  function showHistoryNote() {
    const step = report.trace.steps[inspected];
    const note = byId("history-note");
    note.hidden = !step || (inspected === report.trace.steps.length - 1 && step.document === active);
    note.textContent = note.hidden ? "" : "Просмотр шага " + (inspected + 1) + " по документу " + step.document +
      ". В форме остаётся текущая накладная " + active + " (ревизия " + (lastStep(active)?.revision ?? 0) +
      "). Действия в форме относятся к ней.";
  }

  function switchDocument() {
    if (correction || number.value === active || !validCode(number)) return;
    notice();
    const previous = currentRows();
    if (!lastStep(active)?.posted) drafts.set(active, previous);
    const renaming = !lastStep(active) && !lastStep(number.value) && !drafts.has(number.value);
    active = number.value;
    showRows(renaming ? previous : rowsFor(active));
    showDocumentList();
    showHistoryNote();
  }

  number.addEventListener("input", showDocumentCode);
  number.addEventListener("change", switchDocument);
  byId("invoice").addEventListener("input", invoiceEdited);
  byId("add-line").addEventListener("click", () => {
    const opening = report.scenario.opening;
    const select = appendRow({ sku: opening[lines.rows.length % opening.length].sku, value: "1" });
    invoiceEdited();
    updateControls();
    select.focus();
  });

  function stockRow(sku, milli, opening) {
    const movement = opening === undefined;
    const row = document.createElement("tr");
    row.dataset.sku = sku;
    const label = element("th", product(sku).name);
    label.scope = "row";
    if (products.has(sku)) label.append(element("span", sku, "sku"));
    row.append(label);
    if (!movement) row.append(element("td", quantity(opening)));
    const sign = movement && milli > 0 ? "+" : "";
    const amount = element("td", sign + quantity(milli) + " " + product(sku).unit);
    amount.dataset.milli = milli;
    row.append(amount);
    return row;
  }

  function inspect(index) {
    if (printDialog.open) {
      clearPrint();
      printDialog.close();
    }
    if (inspected !== index) resetDebug();
    inspected = index;
    showHistoryNote();
    const step = report.trace.steps[index];
    const opening = report.scenario.opening;
    byId("history").querySelectorAll("button").forEach(button => {
      button.setAttribute("aria-current", Number(button.dataset.step) === index + 1 ? "step" : "false");
    });
    byId("latest").hidden = index === report.trace.steps.length - 1;
    byId("step").textContent = step ? "Шаг " + (index + 1) : "";
    byId("balance-step").textContent = step ? "После шага " + (index + 1) : "На начало";
    const status = byId("status");
    status.dataset.status = step?.status || "";
    status.dataset.tone = !step ? "neutral" : step.status === "OK" ? "success" : "error";
    if (!step) {
      status.textContent = "Проведите накладную, чтобы увидеть списание.";
    } else if (step.status === "OK") {
      status.textContent = step.document + (step.op === "post" ? " проведена" : " · Проведение отменено");
    } else {
      status.replaceChildren(element("strong", "Отказ · " + step.document),
        element("span", reasons[step.status] + ". Остатки не изменились."), element("code", step.status));
    }
    const movements = step?.movements || [];
    byId("movements").replaceChildren(...movements.map(item => stockRow(item.sku, item.delta_milli)));
    byId("movements").closest("table").hidden = !movements.length;
    byId("step-tools").hidden = !step;
    byId("inspect-open").hidden = !step;
    printOpen.hidden = !step;
    byId("command").hidden = !step;
    if (step) {
      const command = report.scenario.commands[index];
      const action = command.op === "post" ? "Проведение" : "Отмена проведения";
      byId("command-info").textContent = action + " · Ожидаемая ревизия " + command.expected_revision +
        " · Ревизия после шага " + step.revision;
      byId("command-lines").replaceChildren(...command.lines.map(({ sku, milli }) =>
        element("li", sku + " — " + quantity(milli) + " " + product(sku).unit)));
    } else {
      byId("command-info").textContent = "";
      byId("command-lines").replaceChildren();
    }
    const balances = step?.balances || opening;
    byId("balances").replaceChildren(...balances.map((item, i) => stockRow(item.sku, item.milli, opening[i].milli)));
  }

  function showHistory() {
    clearComparison();
    clearRegister();
    clearReceipt();
    resetImpact();
    const steps = report.trace.steps;
    byId("step-count").textContent = steps.length + " / 64";
    byId("empty").hidden = steps.length > 0;
    byId("replay").disabled = !steps.length;
    const history = byId("history");
    history.replaceChildren();
    for (let i = steps.length - 1; i >= 0; i--) {
      const step = steps[i];
      const button = document.createElement("button");
      button.dataset.step = i + 1;
      button.append(element("span", i + 1, "index"), element("code", step.document),
        element("span", step.op === "post" ? "Проведение" : "Отмена"),
        element("span", "Рев. " + step.revision),
        element("strong", step.status === "OK" ? "Выполнено" : "Отказ", step.status === "OK" ? "ok" : "error"));
      button.addEventListener("click", () => {
        inspect(i);
        byId("stock-title").scrollIntoView({ block: "nearest" });
      });
      const item = document.createElement("li");
      item.append(button);
      history.append(item);
    }
    history.scrollTop = 0;
    showDocumentList();
    inspect(steps.length - 1);
  }

  function showDocumentList() {
    const codes = new Set(report.trace.steps.map(step => step.document));
    for (const key of drafts.keys()) codes.add(key);
    byId("documents").replaceChildren(...Array.from(codes, code => new Option(code, code)));
  }

  byId("latest").addEventListener("click", () => inspect(report.trace.steps.length - 1));

  // A sandboxed client cannot request focus while the markup is parsed.
  // Move it only when the user actually opens this dialog.
  function openDialog(dialog, initial) {
    dialog.showModal();
    byId(initial).focus({ preventScroll: true });
    dialog.scrollTop = 0;
  }

  const printOpen = byId("print-open");
  const printDialog = byId("print-dialog");
  const printSheet = byId("print-sheet");
  const printPage = byId("print-page");
  const printSubmit = byId("print-submit");
  const printError = byId("print-error");
  const printFields = {
    document: "print-document", warehouse: "print-warehouse", revision: "print-revision",
    issued_at: "print-issued-at", verified_through: "print-verified-through", scenario_sha256: "print-sha256",
  };

  function setPrintable(ready) {
    printSheet.hidden = byId("print-note").hidden = !ready;
    printSubmit.disabled = printSubmit.hidden = !ready;
    printDialog.setAttribute("aria-describedby", ready ? "print-note" : "print-error");
  }

  function clearPrint() {
    setPrintable(false);
    printPage.replaceChildren();
    document.documentElement.style.removeProperty("--print-page-label");
    byId("print-lines").replaceChildren();
    byId("print-totals").replaceChildren();
    for (const id of Object.values(printFields)) byId(id).textContent = "";
    printError.hidden = true;
    printError.textContent = "";
    delete printError.dataset.error;
  }

  function printFailure(code) {
    clearPrint();
    const rejected = report.trace.steps[inspected]?.status !== "OK";
    const errors = new Map([
      ["INVALID_STEP", "Такого шага нет в истории. Выберите проведение накладной."],
      ["NOT_POSTED", rejected ? "На этом шаге получен отказ. Выберите действующее проведение в истории." :
        "На этом шаге записана отмена. Для печати выберите действующее проведение в истории."],
      ["POSTING_REVERSED", "Это проведение уже отменено. Для печати выберите действующее проведение в истории."],
      ["PRINT_UNAVAILABLE", "Браузер не смог открыть окно печати. Откройте учебный HTML-файл в отдельной вкладке."],
    ]);
    printError.dataset.error = errors.has(code) ? code : "CALCULATION_FAILED";
    printError.textContent = errors.get(code) || "Не удалось сверить накладную с историей. Печать недоступна.";
    printError.hidden = false;
  }

  // Match the engine's original rows and grouped quantities to the recorded
  // command and its stock movements. The editable invoice may be unrelated.
  function validPrintForm(form) {
    const step = report.trace.steps[inspected];
    const command = report.scenario.commands[inspected];
    const current = step && lastStep(step.document);
    return form?.schema === "rentgen.expense.print-form/1" && step?.op === "post" && step.status === "OK" &&
      current.posted && current.revision === step.revision && form.revision === step.revision &&
      form.warehouse === report.scenario.warehouse && form.document === step.document &&
      form.issued_at === inspected + 1 && form.verified_through === report.scenario.commands.length &&
      typeof form.scenario_sha256 === "string" && /^[0-9a-f]{64}$/.test(form.scenario_sha256) &&
      Array.isArray(form.lines) && form.lines.length === command.lines.length &&
      form.lines.every((item, i) => item?.sku === command.lines[i].sku && item.milli === command.lines[i].milli) &&
      Array.isArray(form.totals) && form.totals.length === step.movements.length &&
      form.totals.every(({ sku, milli }, i) => (!i || form.totals[i - 1].sku < sku) &&
        step.movements.some(move => move.sku === sku && milli === -move.delta_milli));
  }

  function printRow({ sku, milli }, index) {
    const row = document.createElement("tr");
    row.dataset.sku = sku;
    if (index !== undefined) row.append(element("td", index + 1));
    const { name, unit } = product(sku);
    const label = element("th", name);
    label.scope = "row";
    if (name !== sku) label.append(" ", element("code", sku));
    const amount = element("td", quantity(milli));
    amount.dataset.milli = milli;
    row.append(label, amount, element("td", unit, "unit"));
    return row;
  }

  function showPrintForm(form) {
    for (const [field, id] of Object.entries(printFields)) byId(id).textContent = form[field];
    byId("print-lines").replaceChildren(...form.lines.map(printRow));
    byId("print-totals").replaceChildren(...form.totals.map(item => printRow(item)));
    // A modal has its own scroll box. Print the verified sheet in normal
    // document flow so the browser can paginate every row, even below the fold.
    const copy = printSheet.cloneNode(true);
    copy.querySelectorAll("[id]").forEach(node => node.removeAttribute("id"));
    printPage.replaceChildren(...copy.children);
    // The page margin inherits from the root. Keep only the verified document
    // code here, as a quoted CSS string, for the lifetime of the preview.
    document.documentElement.style.setProperty("--print-page-label",
      JSON.stringify("Накладная " + form.document + " · Лист "));
    setPrintable(true);
  }

  printOpen.addEventListener("click", () => {
    clearPrint();
    try {
      const result = window.expensePrintForm(report.scenario, inspected + 1);
      if (result?.ok === true && validPrintForm(result.print_form)) showPrintForm(result.print_form);
      else printFailure(result?.error);
    } catch {
      printFailure();
    }
    openDialog(printDialog, "print-title");
  });
  printSubmit.addEventListener("click", () => {
    if (!printDialog.open || printSubmit.disabled || printSheet.hidden) return;
    try {
      window.print();
    } catch {
      printFailure("PRINT_UNAVAILABLE");
      byId("print-close").focus();
    }
  });
  printDialog.addEventListener("close", () => {
    if (printDialog.open) return;
    clearPrint();
    if (!printOpen.hidden && !document.querySelector("dialog[open]")) printOpen.focus({ preventScroll: true });
  });

  const receiptDialog = byId("receipt-dialog");
  const receiptJSON = byId("receipt-json");
  const receiptInput = byId("receipt-input");
  const receiptResult = byId("receipt-result");
  const receiptErrors = new Map([
    ["INVALID_RECEIPT", "Проверьте формат квитанции. Нужен полный JSON без лишних и повторяющихся полей."],
    ["UNSUPPORTED_RECEIPT", "Эта версия квитанции или модели не поддерживается. Проверьте версию расчёта."],
    ["RECEIPT_MISMATCH", "Квитанция не совпадает с повторным расчётом. Проверьте сценарий, порядок шагов и версию модели."],
    ["BSL_MISMATCH", "Результат встроенного исполнителя BSL расходится с расчётом склада. Сверка невозможна."],
    ["BSL_LIMIT", "Превышен лимит встроенного исполнителя BSL. Сократите сценарий и повторите расчёт."],
  ]);

  function clearReceiptResult() {
    receiptResult.textContent = "";
    delete receiptResult.dataset.matched;
    delete receiptResult.dataset.error;
    delete receiptResult.dataset.tone;
  }

  function clearReceipt() {
    clearReceiptResult();
    byId("receipt-content").hidden = true;
    byId("receipt-history").open = byId("receipt-details").open = false;
    byId("receipt-steps").replaceChildren();
    byId("receipt-hashes").replaceChildren();
    receiptJSON.value = "";
  }

  function receiptError(code, message) {
    receiptResult.dataset.matched = "false";
    receiptResult.dataset.tone = "error";
    receiptResult.dataset.error = receiptErrors.has(code) ? code : "CALCULATION_FAILED";
    receiptResult.textContent = message || receiptErrors.get(code) || "Не удалось повторить расчёт. Сверка недоступна.";
  }

  function receiptStep(command, index, line) {
    const { status } = report.trace.steps[index];
    const row = document.createElement("li");
    row.dataset.step = index + 1;
    row.dataset.status = status;
    row.dataset.line = line;
    const action = command.op === "post" ? "Проведение" : "Отмена";
    const details = element("div", action + " · ожидаемая ревизия " + command.expected_revision);
    if (command.lines.length) details.append(element("span", receiptItems(command.lines), "sku"));
    row.append(element("span", "Шаг " + (index + 1)), element("code", command.document), details,
      element("span", status === "OK" ? "Выполнено" : reasons[status] || "Отказ", status === "OK" ? "ok" : "error"),
      element("span", "BSL · стр. " + line));
    return row;
  }

  function receiptItems(items) {
    return items.map(({ sku, milli }) => sku + " × " + quantity(milli)).join(" · ");
  }

  function displayReceipt(receipt) {
    const { application, decisions } = receipt;
    const { model } = application;
    const { limits, types } = model;
    const { warehouse, opening, commands } = report.scenario;
    if (receipt.schema !== "rentgen.expense.replay-receipt/1" || model.scenario_schema !== report.scenario.schema ||
        model.trace_schema !== report.trace.schema || decisions.length !== commands.length ||
        !decisions.every(line => Number.isInteger(line) && line > 0)) return receiptError();
    byId("receipt-document").textContent = model.document;
    byId("receipt-register").textContent = model.register.name;
    byId("receipt-model").textContent = model.schema;
    byId("receipt-warehouse").textContent = warehouse;
    const rejected = report.trace.steps.filter(step => step.status !== "OK").length;
    byId("receipt-counts").textContent = "Позиций на начало " + opening.length + " / " + limits.max_opening +
      " · Шагов " + commands.length + " / " + limits.max_commands + " · Отказов " + rejected;
    byId("receipt-opening").textContent = receiptItems(opening);
    byId("receipt-empty").hidden = commands.length > 0;
    byId("receipt-steps").replaceChildren(...commands.map((cmd, index) => receiptStep(cmd, index, decisions[index])));
    const post = model.operations.find(operation => operation.op === "post");
    byId("receipt-limits").textContent = "Сценарий до " + limits.max_scenario_bytes / 1024 + " КиБ. " +
      "Коды от " + types.code.min_length + " до " + types.code.max_length + " символов (A–Z, 0–9, дефис и подчёркивание). " +
      "Для проведения нужно от " + post.min_lines + " до " + post.max_lines + " строк. Для отмены строки не нужны. " +
      "Количество в строке от " + quantity(types.quantity.min_line_milli) + " до " + quantity(types.quantity.max_milli) + ".";
    const hashes = [
      ["Модель", application.model_sha256], ["Модуль BSL", application.source_sha256],
      ["Сценарий", receipt.scenario_sha256], ["Отчёт", receipt.report_sha256], ["Весь регистр", receipt.register_sha256],
    ];
    byId("receipt-hashes").replaceChildren(...hashes.flatMap(([label, digest]) =>
      [element("dt", label), element("dd", digest)]));
    receiptJSON.value = JSON.stringify(receipt, null, 2);
    byId("receipt-content").hidden = false;
  }

  byId("receipt-open").addEventListener("click", () => {
    clearReceipt();
    try {
      const result = window.expenseAttest(report.scenario);
      if (result?.ok === true) displayReceipt(result.receipt);
      else receiptError(result?.error);
    } catch {
      receiptError();
    }
    openDialog(receiptDialog, "receipt-title");
  });
  receiptDialog.addEventListener("close", () => {
    if (!receiptDialog.open) clearReceipt();
  });
  byId("receipt-select").addEventListener("click", () => {
    receiptJSON.focus();
    receiptJSON.select();
  });
  receiptInput.addEventListener("input", clearReceiptResult);
  byId("receipt-verify").addEventListener("click", () => {
    clearReceiptResult();
    const raw = receiptInput.value;
    if (!raw.length) receiptError("INVALID_RECEIPT", "Вставьте квитанцию в формате JSON.");
    else if (raw.length > 65536 || new TextEncoder().encode(raw).length > 65536) {
      receiptError("INVALID_RECEIPT", "Размер квитанции превышает 64 КиБ.");
    } else {
      // Preserve duplicate keys. Only the local engine parses the supplied receipt.
      let result;
      try {
        result = window.expenseVerifyReceipt(report.scenario, raw);
      } catch {
        result = null;
      }
      if (result?.ok === true && result.matched === true) {
        receiptResult.dataset.matched = "true";
        receiptResult.dataset.tone = "success";
        receiptResult.textContent = "Квитанция совпадает с повторным расчётом всей истории.";
      } else receiptError(result?.error);
    }
    receiptResult.scrollIntoView({ block: "nearest" });
  });

  // Read-only view. The scenario has no request IDs, access policy or backup
  // bytes. Even a matching comparison only confirms the steps and turnover.
  const impactDialog = byId("impact-dialog");
  const impactAfter = byId("impact-after");
  const impactFile = byId("impact-file");
  const impactResult = byId("impact-result");
  let impactRead;

  function resetImpact() {
    impactRead = null;
    impactFile.value = "";
    for (const name of ["steps", "balances", "movements", "base-pin", "current-pin", "detail", "count"])
      byId("impact-" + name).replaceChildren();
    byId("impact-content").hidden = byId("impact-pins").hidden = byId("impact-empty").hidden = true;
    byId("impact-trace").open = byId("impact-pins").open = false;
    impactResult.textContent = "";
    delete impactResult.dataset.state;
  }

  function impactMessage(state, message) {
    impactResult.dataset.state = state;
    impactResult.textContent = message;
  }

  function impactBalance(item) {
    const row = document.createElement("tr");
    const current = item.closing_milli;
    const restored = item.opening_milli;
    const delta = restored - current;
    const { name, unit } = product(item.sku);
    row.dataset.sku = item.sku;
    row.dataset.current = current;
    row.dataset.return = restored;
    const label = element("th", name);
    label.scope = "row";
    label.append(element("span", name === item.sku ? unit : item.sku + " · " + unit, "sku"));
    row.append(label);
    row.insertCell().textContent = quantity(current);
    row.insertCell().textContent = quantity(restored);
    const difference = row.insertCell();
    difference.dataset.sign = Math.sign(delta);
    difference.textContent = (delta > 0 ? "+" : "") + quantity(delta);
    return row;
  }

  function impactMovement(move) {
    const row = document.createElement("tr");
    row.dataset.step = move.step;
    row.dataset.sku = move.sku;
    row.dataset.milli = move.delta_milli;
    row.dataset.origin = move.reverses_step ?? "";
    const fields = [move.step, move.document, move.sku,
      (move.delta_milli > 0 ? "+" : "") + quantity(move.delta_milli) + " " + product(move.sku).unit,
      move.reverses_step ?? "—"];
    for (const value of fields) row.insertCell().textContent = value;
    return row;
  }

  function impactStep(step) {
    const row = document.createElement("li");
    row.value = step.step;
    row.dataset.step = step.step;
    row.dataset.document = step.document;
    row.dataset.status = step.status;
    const action = step.op === "post" ? "Проведение" : "Отмена";
    row.append(element("code", step.document), element("span", action + " · рев. " + step.revision));
    if (step.status !== "OK") row.append(element("strong", "Отказ · " + (reasons[step.status] || step.status), "error"));
    return row;
  }

  function renderImpact(view, fromFile) {
    resetImpact();
    impactAfter.value = String(view.base_entries);
    if (fromFile) {
      byId("impact-base-pin").textContent = view.base_sha256;
      byId("impact-current-pin").textContent = view.current_sha256;
      byId("impact-pins").hidden = false;
      impactMessage("verified", "Шаги и обороты совпали с отчётом. Сами копии и актуальность журнала не проверялись.");
    } else {
      impactMessage("preview", "Расчёт по открытому сценарию. Для этого шага может не быть резервной копии.");
    }
    if (view.status === "identical") {
      byId("impact-empty").hidden = false;
      return;
    }
    const data = view.register;
    byId("impact-count").textContent = view.missing.length === 1 ? "шаг " + view.current_entries :
      "шаги " + (view.base_entries + 1) + "–" + view.current_entries;
    byId("impact-steps").replaceChildren(...view.missing.map(impactStep));
    byId("impact-balances").replaceChildren(...data.balances.map(impactBalance));
    byId("impact-movements").replaceChildren(...data.movements.map(impactMovement));
    const trace = byId("impact-trace");
    byId("impact-detail").textContent = "Движения по накладным · " + data.movements.length;
    trace.hidden = !data.movements.length;
    byId("impact-content").hidden = false;
    for (const table of impactDialog.querySelectorAll("table")) {
      const headings = table.tHead.rows[0].cells;
      for (const cell of table.tBodies[0].querySelectorAll("td"))
        cell.dataset.label = headings[cell.cellIndex].textContent;
    }
    for (const box of impactDialog.querySelectorAll(".impact-table, #impact-steps")) box.scrollTop = 0;
  }

  function showImpact() {
    const result = window.expenseImpact(report.scenario, Number(impactAfter.value));
    if (result.ok) renderImpact(result.preview, false);
    else {
      resetImpact();
      impactMessage("error", "Не удалось рассчитать остатки. Выберите другой шаг.");
    }
  }

  byId("impact-open").addEventListener("click", () => {
    const count = report.scenario.commands.length;
    byId("impact-warehouse").textContent = report.scenario.warehouse;
    byId("impact-current").textContent = count ? "Сейчас на шаге " + count : "Начало истории";
    impactAfter.replaceChildren(...Array.from({length: count + 1}, (_, i) =>
      new Option(i ? "После шага " + i : "До первого шага", i)));
    impactAfter.value = String(Math.max(0, count - 1));
    byId("impact-import").disabled = typeof File === "undefined" || !File.prototype.arrayBuffer;
    showImpact();
    openDialog(impactDialog, "impact-title");
  });
  impactAfter.addEventListener("change", showImpact);
  impactDialog.addEventListener("close", () => {
    if (impactDialog.open) return;
    resetImpact();
    if (document.activeElement === document.body) byId("impact-open").focus();
  });
  byId("impact-import").addEventListener("click", () => impactFile.click());
  impactFile.addEventListener("change", async () => {
    const file = impactFile.files?.[0];
    if (!file || !impactDialog.open) return;
    // Keep the file selection until WebKit has read the blob. Do not let
    // a delayed result survive a range change, a newer import or a close.
    const request = { report };
    impactRead = request;
    const current = () => impactRead === request && request.report === report && impactDialog.open;
    const fail = message => {
      if (!current()) return;
      resetImpact();
      impactMessage("error", message);
    };
    if (file.size > 1048576) return fail("Размер отчёта превышает 1 МиБ.");
    byId("impact-content").hidden = byId("impact-pins").hidden = byId("impact-empty").hidden = true;
    impactMessage("pending", "Сверяем шаги и обороты…");
    let text;
    try {
      const bytes = await file.arrayBuffer();
      if (!current()) return;
      if (bytes.byteLength !== file.size) return fail("Размер отчёта изменился. Откройте его заново.");
      text = new TextDecoder("utf-8", {fatal: true, ignoreBOM: true}).decode(bytes);
    } catch {
      return fail("Не удалось прочитать файл. Нужен отчёт в кодировке UTF-8.");
    }
    // Hand the original text to Rust. JSON.parse would lose duplicate keys.
    let result;
    try {
      result = window.expenseVerifyComparison(report.scenario, text);
    } catch {
      return fail("Не удалось сверить отчёт. Откройте сценарий и отчёт заново.");
    }
    if (!result.ok) return fail(result.error === "COMPARISON_MISMATCH" ?
      "Отчёт не совпадает с открытой историей. Проверьте склад, шаги и остатки." :
      "Выберите отчёт сравнения копий в формате JSON. Открывать сами копии здесь нельзя.");
    renderImpact(result.comparison, true);
  });

  const registerDialog = byId("register-dialog");
  const afterStep = byId("register-after");
  const throughStep = byId("register-through");
  const registerBalances = byId("register-balances");
  const registerMovements = byId("register-movements");
  const amountFields = ["opening_milli", "issued_milli", "returned_milli", "closing_milli"];
  let register = null;

  // Keep the range and the selected item when following a movement into history.
  // A freshly calculated scenario starts with the full interval.
  function clearRegister() {
    register = null;
    resetQuery();
    registerBalances.replaceChildren();
    registerMovements.replaceChildren();
    byId("register-result").hidden = true;
    byId("register-error").hidden = true;
  }

  function historyLink(step, origin) {
    const link = element("button", (origin ? "Проведение · шаг " : "Шаг ") + step, "link");
    link.type = "button";
    link.dataset[origin ? "origin" : "step"] = step;
    link.addEventListener("click", () => {
      const entry = byId("history").querySelector('button[data-step="' + step + '"]');
      if (!entry) return;
      if (queryDialog.open) queryDialog.close();
      registerDialog.close();
      inspect(step - 1);
      entry.focus();
      entry.scrollIntoView({ block: "nearest" });
    });
    return link;
  }

  function showProductMovements(sku) {
    if (queryContext && (queryContext.sku !== sku || queryContext.after !== register.after ||
        queryContext.through !== register.through)) resetQuery();
    byId("register-product").textContent = sku;
    for (const row of registerBalances.rows) row.dataset.selected = row.dataset.sku === sku;
    const movements = register.movements.filter(move => move.sku === sku);
    byId("register-empty").hidden = movements.length > 0;
    registerMovements.closest(".register-table").hidden = !movements.length;
    registerMovements.replaceChildren(...movements.map(move => {
      const row = document.createElement("tr");
      row.dataset.step = move.step;
      row.dataset.op = move.op;
      const step = row.insertCell();
      step.append(historyLink(move.step, false));
      const doc = row.insertCell();
      doc.append(element("code", move.document), element("span", "Рев. " + move.revision, "sku"));
      row.insertCell().textContent = move.op === "post" ? "Выдача" : "Возврат";
      const delta = row.insertCell();
      delta.dataset.milli = move.delta_milli;
      const sign = move.delta_milli > 0 ? "+" : "";
      delta.textContent = sign + quantity(move.delta_milli) + " " + product(sku).unit;
      const origin = row.insertCell();
      if (move.reverses_step === null) origin.textContent = "—";
      else {
        origin.append(historyLink(move.reverses_step, true));
        if (move.reverses_step <= register.after) origin.append(element("span", "до интервала", "origin-note"));
      }
      return row;
    }));
    registerMovements.closest(".register-table").scrollTop = 0;
  }

  function registerRow(item, selected) {
    const row = document.createElement("tr");
    row.dataset.sku = item.sku;
    const heading = document.createElement("th");
    heading.scope = "row";
    const label = document.createElement("label");
    const radio = document.createElement("input");
    radio.type = "radio";
    radio.name = "register-sku";
    radio.value = item.sku;
    radio.checked = item.sku === selected;
    radio.addEventListener("change", () => showProductMovements(item.sku));
    const { name, unit } = product(item.sku);
    const description = element("span", name);
    description.append(element("span", name === item.sku ? unit : item.sku + " · " + unit, "sku"));
    label.append(radio, description);
    heading.append(label);
    row.append(heading);
    const headers = registerBalances.closest("table").tHead.rows[0].cells;
    amountFields.forEach((field, index) => {
      const cell = row.insertCell();
      cell.dataset.milli = item[field];
      cell.dataset.label = headers[index + 1].textContent;
      cell.textContent = quantity(item[field]);
    });
    return row;
  }

  function validRegister(data, after, through) {
    const nonnegative = value => Number.isSafeInteger(value) && value >= 0;
    if (data?.schema !== "rentgen.expense.register/1" || data.warehouse !== report.scenario.warehouse ||
        data.after !== after || data.through !== through || !Array.isArray(data.balances) ||
        !Array.isArray(data.movements) || data.opening_count !== report.scenario.opening.length ||
        data.balances.length !== data.opening_count || ![data.posted, data.cancelled, data.rejected].every(nonnegative)) {
      return false;
    }
    const items = new Set(report.scenario.opening.map(item => item.sku));
    return data.balances.every(item => items.has(item?.sku) && amountFields.every(key => nonnegative(item[key]))) &&
      data.movements.every(move => items.has(move?.sku) && Number.isInteger(move.step) &&
        move.step > after && move.step <= through && typeof move.document === "string" &&
        nonnegative(move.revision) && Number.isSafeInteger(move.delta_milli) &&
        (move.op === "post" ? move.reverses_step === null : move.op === "cancel" &&
          Number.isInteger(move.reverses_step) && move.reverses_step > 0 && move.reverses_step < move.step));
  }

  function updateRegister() {
    const after = Number(afterStep.value);
    const through = Number(throughStep.value);
    for (const option of afterStep.options) option.disabled = Number(option.value) > through;
    for (const option of throughStep.options) option.disabled = Number(option.value) < after;
    let result;
    try {
      result = window.expenseRegister(report.scenario, after, through);
    } catch {
      result = null;
    }
    if (result?.ok !== true || !validRegister(result.register, after, through)) {
      clearRegister();
      const error = byId("register-error");
      error.textContent = "Не удалось получить обороты склада." +
        (typeof result?.error === "string" ? " " + result.error : "");
      error.hidden = false;
      return;
    }
    register = result.register;
    const selected = registerBalances.querySelector("input:checked")?.value || register.balances[0].sku;
    byId("register-error").hidden = true;
    byId("register-result").hidden = false;
    byId("register-period").textContent = after === through ?
      (after ? "Без операций · после шага " + after : "На начало сценария") :
      (after + 1 === through ? "Шаг " + through : "Шаги " + (after + 1) + "–" + through);
    byId("register-posted").textContent = register.posted;
    byId("register-cancelled").textContent = register.cancelled;
    byId("register-rejected").textContent = register.rejected;
    registerBalances.replaceChildren(...register.balances.map(item => registerRow(item, selected)));
    showProductMovements(selected);
  }

  byId("register-open").addEventListener("click", () => {
    const length = report.scenario.commands.length;
    byId("register-warehouse").textContent = report.scenario.warehouse;
    if (!register) {
      for (const select of [afterStep, throughStep]) {
        select.replaceChildren(...Array.from({ length: length + 1 }, (_, i) => new Option(i || "0 · Начало", i)));
        select.disabled = !length;
      }
      byId("register-all").disabled = !length;
      afterStep.value = "0";
      throughStep.value = String(length);
    }
    updateRegister();
    openDialog(registerDialog, "register-title");
  });
  afterStep.addEventListener("change", updateRegister);
  throughStep.addEventListener("change", updateRegister);
  byId("register-all").addEventListener("click", () => {
    afterStep.value = "0";
    throughStep.value = String(report.scenario.commands.length);
    updateRegister();
  });

  const queryDialog = byId("query-dialog");
  const queryEditor = byId("query-editor");
  const queryParams = byId("query-params");
  const queryError = byId("query-error");
  const queryBody = byId("query-body");
  const queryErrors = new Map([
    ["INVALID_QUERY", "Проверьте JSON параметров. Нужен объект без повторяющихся ключей. Весь запрос должен занимать до 16 КиБ."],
    ["QUERY_TOO_LARGE", "Сократите текст запроса до 4 КиБ и 128 слов и знаков."],
    ["INVALID_QUERY_SYNTAX", "Проверьте порядок слов ВЫБРАТЬ, ИЗ, ГДЕ и УПОРЯДОЧИТЬ ПО. Перечислите поля через запятую."],
    ["UNKNOWN_QUERY_TABLE", "Выберите таблицу Обороты или Движения."],
    ["UNKNOWN_QUERY_FIELD", "В выбранной таблице нет такого поля. Сверьтесь со списком полей в справке."],
    ["DUPLICATE_QUERY_FIELD", "Укажите каждое поле только один раз в списке полей, условиях или сортировке."],
    ["INVALID_QUERY_PARAMETER", "Для каждого условия задайте одноимённый параметр с подходящим типом. Уберите лишние параметры."],
    ["INVALID_QUERY_OPERATOR", "Проверьте знак сравнения. Для текста доступны = и <>. По полю ОтменяетШаг отбор недоступен."],
    ["INVALID_RANGE", "Вернитесь к оборотам и выберите интервал в пределах истории."],
    ["INVALID_SCENARIO", "Не удалось прочитать сценарий. Проверьте данные склада и историю."],
    ["REGISTER_MISMATCH", "Движения склада расходятся с историей. Повторите расчёт сценария."],
    ["OUTPUT_TOO_LARGE", "Результат слишком большой. Сократите интервал или выберите меньше полей."],
    ["QUERY_RESULT_MISMATCH", "Ответ не соответствует выбранному регистру или формату таблицы. Результат скрыт."],
  ]);
  let queryContext = null;

  function clearQueryResult() {
    queryError.hidden = byId("query-empty").hidden = byId("query-result").hidden = true;
    queryError.textContent = byId("query-count").textContent = "";
    delete queryError.dataset.error;
    byId("query-columns").replaceChildren();
    queryBody.replaceChildren();
  }

  function resetQuery() {
    clearQueryResult();
    queryContext = null;
    queryEditor.value = queryParams.value = "";
    byId("query-product").textContent = byId("query-period").textContent = "";
    byId("query-help").open = false;
  }

  function queryFailure(code) {
    clearQueryResult();
    queryError.dataset.error = queryErrors.has(code) ? code : "QUERY_FAILED";
    queryError.textContent = queryErrors.get(code) || "Не удалось выполнить запрос. Повторите расчёт сценария.";
    queryError.hidden = false;
    queryError.scrollIntoView({ block: "nearest" });
  }

  // Match a column to its wire type and the corresponding verified register field.
  const queryFields = {
    Обороты: {
      Товар: ["sku", "sku"], НачальныйОстаток: ["milli", "opening_milli", "Начальный остаток"],
      Расход: ["milli", "issued_milli"], Возврат: ["milli", "returned_milli"],
      КонечныйОстаток: ["milli", "closing_milli", "Конечный остаток"],
    },
    Движения: {
      Шаг: ["step", "step"], Документ: ["document", "document"], Ревизия: ["revision", "revision"],
      Действие: ["action", "op"], Товар: ["sku", "sku"], Количество: ["milli", "delta_milli"],
      ОтменяетШаг: ["origin", "reverses_step", "Отменяет шаг"],
    },
  };

  function checkedColumns(data) {
    if (data?.schema !== "rentgen.expense.rows/1" || data.warehouse !== register.warehouse ||
        data.after !== register.after || data.through !== register.through ||
        typeof data.table !== "string" || !Object.hasOwn(queryFields, data.table) ||
        !Array.isArray(data.columns) || !data.columns.length || data.columns.length > 7 ||
        !Array.isArray(data.rows)) return null;
    const fields = queryFields[data.table];
    const records = data.table === "Обороты" ? register.balances : register.movements;
    if (data.rows.length > records.length) return null;
    const columns = [];
    for (const column of data.columns) {
      const name = column?.name;
      if (typeof name !== "string" || !Object.hasOwn(fields, name)) return null;
      const [kind, key, label = name] = fields[name];
      if (column.kind !== kind || columns.some(item => item.key === key)) return null;
      columns.push({ kind, key, label });
    }
    // Projections may repeat. Each displayed row, including its history links,
    // must be backed by a distinct record. Rust owns filtering and ordering.
    const available = new Map();
    for (const record of records) {
      const key = JSON.stringify(columns.map(column => record[column.key]));
      available.set(key, (available.get(key) || 0) + 1);
    }
    for (const row of data.rows) {
      if (!Array.isArray(row) || row.length !== columns.length ||
          !row.every(value => value === null || typeof value === "string" || Number.isSafeInteger(value))) return null;
      const key = JSON.stringify(row);
      const remaining = available.get(key);
      if (!remaining) return null;
      available.set(key, remaining - 1);
    }
    return columns;
  }

  function queryCell(cell, { kind, key, label }, value, sku) {
    cell.dataset.label = label;
    cell.dataset.kind = kind;
    if (value === null) cell.textContent = "—";
    else if (kind === "step" || kind === "origin") {
      const link = historyLink(value, kind === "origin");
      if (kind === "origin" && value <= register.after) {
        const group = document.createElement("span");
        group.append(link, element("span", "до интервала", "sku"));
        cell.append(group);
      } else cell.append(link);
    } else if (kind === "milli") {
      const credit = key === "delta_milli" && value > 0;
      cell.dataset.milli = value;
      cell.dataset.credit = credit;
      cell.textContent = (credit ? "+" : "") + quantity(value) + (sku ? " " + product(sku).unit : "");
    } else if (kind === "action") cell.textContent = value === "post" ? "Проведение" : "Отмена";
    else if (kind === "revision") cell.textContent = value;
    else cell.append(element("code", value));
  }

  const rowRules = new Intl.PluralRules("ru");
  function rowCount(count) {
    const noun = { one: "строка", few: "строки", many: "строк" }[rowRules.select(count)];
    return count + " " + noun;
  }

  function showQuery(data, columns) {
    if (!data.rows.length) {
      byId("query-empty").hidden = false;
      return byId("query-empty").scrollIntoView({ block: "nearest" });
    }
    const skuIndex = columns.findIndex(column => column.kind === "sku");
    byId("query-columns").replaceChildren(...columns.map(({ label, kind }) => {
      const header = element("th", label);
      header.scope = "col";
      header.dataset.kind = kind;
      return header;
    }));
    queryBody.replaceChildren(...data.rows.map(values => {
      const row = document.createElement("tr");
      columns.forEach((column, i) => queryCell(row.insertCell(), column, values[i], values[skuIndex]));
      return row;
    }));
    byId("query-count").textContent = data.table + " · " + rowCount(data.rows.length);
    byId("query-result").hidden = false;
    queryBody.closest(".query-table").scrollTo(0, 0);
    byId("query-result").scrollIntoView({ block: "nearest" });
  }

  function executeQuery() {
    if (!register || !queryContext) return;
    clearQueryResult();
    try {
      const { after, through } = queryContext;
      const request = JSON.stringify({ schema: "rentgen.expense.query/1", after, through, text: queryEditor.value });
      // Preserve duplicate keys, numeric tokens and invalid JSON for the Rust decoder.
      const raw = request.slice(0, -1) + ',"parameters":' + queryParams.value + '}';
      const response = window.expenseQuery(report.scenario, raw);
      if (response?.ok !== true) return queryFailure(response?.error);
      const columns = checkedColumns(response.result);
      if (!columns) return queryFailure("QUERY_RESULT_MISMATCH");
      showQuery(response.result, columns);
    } catch {
      queryFailure();
    }
  }

  function queryExample(documents) {
    queryEditor.value = documents ?
      "ВЫБРАТЬ Шаг, Документ, Ревизия, Действие,\n        Товар, Количество, ОтменяетШаг\nИЗ Движения\nГДЕ Товар = &Товар\nУПОРЯДОЧИТЬ ПО Шаг" :
      "ВЫБРАТЬ Товар, НачальныйОстаток, Расход, Возврат, КонечныйОстаток\nИЗ Обороты\nГДЕ Товар = &Товар";
    queryParams.value = JSON.stringify({ Товар: queryContext.sku }, null, 2);
    executeQuery();
  }

  byId("query-open").addEventListener("click", () => {
    const sku = registerBalances.querySelector("input:checked")?.value;
    if (!registerDialog.open || !register || !sku) return;
    if (!queryContext) {
      queryContext = { after: register.after, through: register.through, sku };
      byId("query-period").textContent = register.warehouse + " · " + byId("register-period").textContent;
      byId("query-product").textContent = sku;
      queryExample(false);
    }
    openDialog(queryDialog, "query-title");
  });
  byId("query-balances").addEventListener("click", () => queryExample(false));
  byId("query-documents").addEventListener("click", () => queryExample(true));
  byId("query-execute").addEventListener("click", executeQuery);
  for (const field of [queryEditor, queryParams]) {
    field.addEventListener("input", clearQueryResult);
    field.addEventListener("keydown", event => {
      if (event.key !== "Enter" || !(event.ctrlKey || event.metaKey) ||
          event.altKey || event.shiftKey || event.isComposing || event.defaultPrevented) return;
      event.preventDefault();
      if (!event.repeat) executeQuery();
    });
  }

  const trialOpen = byId("trial-open");
  const trialDialog = byId("trial-dialog");
  const trialLine = byId("trial-line");
  const trialInput = byId("trial-quantity");
  const trialFit = byId("trial-fit");
  const trialResult = byId("trial-result");
  const trialError = byId("trial-error");

  const trialExport = byId("trial-export");
  const trialSave = byId("trial-save");
  const trialShow = byId("trial-show");
  const trialJson = byId("trial-json");
  const trialCopyStatus = byId("trial-copy-status");
  let reviewedTrial = null;

  function hideTrialJson() {
    trialJson.value = "";
    trialJson.hidden = true;
    trialShow.setAttribute("aria-expanded", "false");
    trialShow.textContent = "Показать JSON";
  }

  function checkedTrialCopy() {
    if (!trialDialog.open || !reviewedTrial || trialResult.hidden || trialExport.hidden) return null;
    try {
      const review = JSON.parse(reviewedTrial);
      if (review.step === inspected + 1 && review.line === trialLine.selectedIndex + 1 &&
          review.new_milli === readQuantity(trialInput)) {
        // Rust verifies the complete preview, including the original scenario,
        // both calculations and later reversals. Never save the active report.
        const copy = window.expenseTrialCopy(report.scenario, reviewedTrial);
        if (copy.ok === true && typeof copy.scenario_json === "string") {
          const result = window.expenseRunText(copy.scenario_json);
          const candidate = result.report?.scenario;
          // The WASM envelope may reorder object keys. Check the typed digest
          // and keep the original Rust serialization for a byte-exact export.
          if (result.ok === true && candidate.warehouse === review.warehouse &&
              candidate.commands[inspected].lines[review.line - 1].milli === review.new_milli &&
              result.report.trace.steps[inspected].status === "OK") {
            const proof = window.expenseAttest(candidate);
            if (proof.ok === true && proof.receipt.scenario_sha256 === review.trial_sha256) {
              return copy.scenario_json;
            }
          }
        }
      }
    } catch {
      // A broken or stale result must not leave a previous copy available.
    }
    clearTrial();
    trialError.textContent = "Не удалось сверить копию. Пересчитайте вариант. История не изменилась.";
    trialError.hidden = false;
    byId("trial-run").focus();
    return null;
  }

  const stockRule = byId("stock-rule");
  const ruleResult = byId("stock-rule-result");

  // The rejected posting moved nothing. Its balances are the common starting
  // point of the two BSL executions, even when other commands preceded this one.
  function ruleGoods(first, scenario) {
    const command = scenario.commands[first.step - 1];
    const {original, edited} = first;
    if (command.op !== "post" || command.document !== original.document || command.document !== edited.document ||
        !original.posted || edited.posted) throw new Error("Different documents");
    const groups = new Map();
    for (const {sku, milli} of command.lines) {
      if (!groups.has(sku)) groups.set(sku, []);
      groups.get(sku).push(milli);
    }
    const before = new Map(edited.balances.map(row => [row.sku, row.milli]));
    const after = new Map(original.balances.map(row => [row.sku, row.milli]));
    const issued = new Map(original.movements.map(row => [row.sku, -row.delta_milli]));
    if (before.size !== edited.balances.length || after.size !== original.balances.length ||
        before.size !== after.size || issued.size !== original.movements.length || issued.size !== groups.size ||
        before.get(first.sku) !== first.available_milli || issued.get(first.sku) !== first.requested_milli)
      throw new Error("Inconsistent stock");
    for (const [sku, amount] of before) {
      if (amount - (issued.get(sku) ?? 0) !== after.get(sku)) throw new Error("Unbalanced movement");
    }

    const goods = element("div", "", "rule-goods");
    for (const [sku, amount] of issued) {
      const parts = groups.get(sku);
      if (!after.has(sku) || !parts || parts.reduce((sum, value) => sum + value, 0) !== amount)
        throw new Error("Different line totals");
      const unit = " " + product(sku).unit;
      const formula = parts.length > 1 ? parts.map(quantity).join(" + ") + " = " : "";
      const table = document.createElement("table");
      table.dataset.sku = sku;
      table.createCaption().textContent = sku + " · " + formula + quantity(amount) + unit;
      const header = table.createTHead().insertRow();
      for (const label of ["Версия", "Выдано", "Осталось"]) {
        const cell = element("th", label);
        cell.scope = "col";
        header.append(cell);
      }
      const body = table.createTBody();
      for (const [label, movement, balance] of [["Исходный код", amount, after.get(sku)], ["Копия", 0, before.get(sku)]]) {
        const row = body.insertRow();
        const title = element("th", label);
        title.scope = "row";
        row.append(title, element("td", quantity(movement) + unit), element("td", quantity(balance) + unit));
      }
      goods.append(table);
    }
    return goods;
  }

  function returnSide(scenario, change, key, title, book) {
    const side = element("div", "", "rule-side");
    side.dataset.version = key;
    side.append(element("span", title));
    const origin = change[key];
    const returned = book.movements.filter(row => row.step === change.step);
    if (origin === null) {
      if (returned.length) throw new Error("Refused cancellation moved stock");
      side.append(element("p", "Отмена отклонена. Товар не вернулся."));
      return side;
    }
    const issue = scenario.commands[origin - 1];
    const issued = book.movements.filter(row => row.step === origin);
    if (!Number.isInteger(origin) || origin >= change.step || issue?.op !== "post" ||
        issue.document !== change.document || !returned.length || issued.length !== returned.length ||
        returned.some((row, i) => row.op !== "cancel" || row.document !== change.document ||
          row.reverses_step !== origin || issued[i].op !== "post" || issued[i].document !== change.document ||
          issued[i].sku !== row.sku || issued[i].delta_milli !== -row.delta_milli || row.delta_milli <= 0))
      throw new Error("Different reversal");
    const totals = returned.map(row => row.sku + " +" + quantity(row.delta_milli) + " " + product(row.sku).unit);
    const details = document.createElement("details");
    const lines = document.createElement("ol");
    for (const {sku, milli} of issue.lines) {
      lines.append(element("li", sku + " · " + quantity(milli) + " " + product(sku).unit));
    }
    details.append(element("summary", "Выдача на шаге " + origin), lines);
    side.append(element("p", totals.join(" · ")), details);
    return side;
  }

  function stepSide(comparison, pair, key, label, command) {
    const run = pair[key];
    const result = run.result;
    const issued = comparison[key].movements.filter(move => move.step === pair.step);
    const digest = key === "original" ? comparison.rule.source_sha256 : comparison.rule.edited_sha256;
    const returned = fragment.source.text.split("\n")[run.decision - fragment.source.first_line];
    if (run.source_sha256 !== digest || result.op !== command.op || result.document !== command.document ||
        returned?.trim() !== 'Возврат "' + result.status + '";' ||
        result.movements.length !== issued.length || (issued[0]?.reverses_step ?? null) !== run.reverses_step ||
        issued.some((row, i) => row.sku !== result.movements[i].sku || row.delta_milli !== result.movements[i].delta_milli ||
          row.revision !== result.revision || row.reverses_step !== run.reverses_step))
      throw new Error("Stock step does not match its register");

    const card = element("div", "", "step-side");
    card.dataset.version = key;
    const sign = key === "original" ? ">" : ">=";
    card.append(element("strong", label + " · " + sign),
      element("div", "До команды · ревизия " + run.revision_before + (run.posted_before ? " · проведена" : " · не проведена")));
    if (run.checks.length) {
      const checks = element("ol", "");
      for (const {sku, requested_milli, available_milli} of run.checks) {
        const unit = " " + product(sku).unit;
        checks.append(element("li", sku + " · нужно " + quantity(requested_milli) + unit +
          ", есть " + quantity(available_milli) + unit));
      }
      card.append(element("small", "Строка " + pair.line + " · порядок проверок"), checks);
    } else {
      card.append(element("small", "Строка " + pair.line + " не выполнялась"));
    }
    const outcome = trialOutcome({...result, decision:run.decision, reverses_step:run.reverses_step}, label);
    card.append(outcome);
    return card;
  }

  function stepPath(path, rule) {
    const {comparison:pair, original_lines:left, edited_lines:right, common, split} = path;
    const text = fragment.source.text.split("\n");
    const statement = (key, line) => key === "edited" && line === rule.line
      ? rule.edited : text[line - fragment.source.first_line].trim();
    for (const [lines, run] of [[left, pair.original], [right, pair.edited]]) {
      if (!Array.isArray(lines) || !lines.length || lines.length > 768 ||
          lines.at(-1) !== run.decision || lines.filter(line => line === rule.line).length !== run.checks.length ||
          lines.some(line => !Number.isInteger(line) || !text[line - fragment.source.first_line]?.trim()))
        throw new Error("Unexpected stock path");
    }
    let shared = 0;
    while (shared < left.length && left[shared] === right[shared]) shared++;
    if (!shared || common !== shared || (split === null
        ? shared !== left.length || shared !== right.length
        : shared >= Math.min(left.length, right.length) || split.line !== left[shared - 1] ||
          split.visit !== left.slice(0, shared).filter(line => line === split.line).length ||
          split.original_next !== left[shared] || split.edited_next !== right[shared]))
      throw new Error("Unexpected transition");

    const box = element("details", "", "step-path");
    const summary = element("summary", split ? "Где разошлись пути · строка " + split.line : "Путь по строкам совпал");
    box.append(summary);
    if (split) {
      const condition = split.condition;
      const title = {revision:"Ревизия документа", stock:"Остаток товара", movement:"Движение товара", other:"Условие BSL"}[condition.kind];
      if (!title || (split.line === rule.line) !== (condition.kind === "stock")) throw new Error("Unknown condition");
      box.append(element("div", title + " · проход " + split.visit, "path-intro"));
      const cards = element("div", "", "path-columns");
      for (const [key, label, next] of [["original", "Исходный код", split.original_next], ["edited", "Копия", split.edited_next]]) {
        const run = pair[key];
        const card = element("div", "", "path-side");
        card.append(element("strong", label + " · " + split.line + " → " + next));
        const note = value => card.append(element("div", value, "path-value"));
        if (condition.kind === "revision") {
          note("Ожидали " + pair.expected_revision + ", в документе " + run.revision_before +
            (run.revision_before === pair.expected_revision ? ". Ревизия совпала." : ". Ревизия изменилась."));
        } else if (condition.kind === "stock") {
          const row = run.checks[split.visit - 1];
          const unit = " " + product(row.sku).unit;
          note(row.sku + " · нужно " + quantity(row.requested_milli) + unit +
            ", есть " + quantity(row.available_milli) + unit);
        } else if (condition.kind === "movement") {
          const sku = condition.sku;
          const row = run.result.movements.find(move => move.sku === sku);
          const amount = condition[key + "_milli"];
          if (amount !== (row ? Math.abs(row.delta_milli) : null)) throw new Error("Movement mismatch");
          note(sku + " · " + (amount === null ? "нет движения" :
            (row.delta_milli > 0 ? "возврат " : "выдача ") + quantity(amount) + " " + product(sku).unit));
        }
        for (const line of [split.line, next]) {
          const source = element("div", "", "path-source");
          source.append(element("span", String(line)), element("code", statement(key, line)));
          card.append(source);
        }
        cards.append(card);
      }
      box.append(cards);
    } else {
      const first = pair.original.reverses_step, second = pair.edited.reverses_step;
      box.append(element("div", first && second && first !== second
        ? "Обе версии выполнили одни и те же строки. Исходный код отменил выдачу с шага " + first +
          ", копия — с шага " + second + "."
        : "Обе версии выполнили одни и те же строки в одном порядке. Значения на них могут отличаться.", "path-intro"));
    }
    const all = element("details", "", "path-all");
    all.append(element("summary", "Все выполненные строки BSL"));
    for (const [label, lines] of split ? [["Исходный код", left], ["Копия", right]] : [["Обе версии", left]]) {
      all.append(element("small", label + " · выполнено строк с повторами " + lines.length),
        element("div", lines.join(" → "), "path-lines"));
    }
    box.append(all);
    return box;
  }

  // The selection is always evaluated on the verified trial copy. In the
  // active history the same command number may describe a rejected issue.
  function stepPicker(comparison, scenario, change) {
    const box = element("div", "", "step-picker");
    const actions = element("div", "", "step-actions");
    const panel = element("section", "", "step-comparison");
    panel.hidden = true;
    panel.id = "stock-step-" + (change ? change.step : "all");
    panel.setAttribute("aria-labelledby", panel.id + "-title");
    box.append(actions, panel);
    let current;

    function closePanel() {
      panel.hidden = true;
      panel.replaceChildren();
      if (current) current.setAttribute("aria-expanded", "false");
      current = null;
    }

    function show(button, step) {
      const previous = current;
      closePanel();
      if (change && previous === button) return;
      const raw = checkedTrialCopy();
      if (raw === null || !box.isConnected || !stockRule.open) return;
      const command = scenario.commands[step - 1];
      const heading = element("h4", "Шаг " + step + " · " + command.document +
        (command.op === "post" ? " · Проведение" : " · Отмена"));
      heading.id = panel.id + "-title";
      heading.tabIndex = -1;
      panel.append(heading);
      try {
        const response = window.expenseStockPath(raw, step);
        const pair = response.path?.comparison;
        if (!response.ok || response.path.schema !== "rentgen.expense.stock-path/1" ||
            pair.schema !== "rentgen.expense.stock-step/1" || pair.step !== step ||
            pair.line !== comparison.rule.line || pair.scenario_sha256 !== comparison.rule.scenario_sha256 ||
            pair.expected_revision !== command.expected_revision) throw new Error("Stock step mismatch");
        const runs = element("div", "", "rule-sides");
        runs.append(stepSide(comparison, pair, "original", "Исходный код", command),
          stepSide(comparison, pair, "edited", "Копия", command));
        panel.append(element("div", "Ожидаемая ревизия · " + pair.expected_revision), runs,
          stepPath(response.path, comparison.rule));
      } catch {
        const error = element("div", "Не удалось сверить шаг. Пересчитайте вариант. История не изменилась.");
        error.setAttribute("role", "alert");
        panel.append(error);
      }
      const back = element("button", "Свернуть разбор", "link");
      back.type = "button";
      back.addEventListener("click", () => {
        closePanel();
        button.focus();
      });
      panel.append(back);
      current = button;
      button.setAttribute("aria-expanded", "true");
      panel.hidden = false;
      heading.focus({preventScroll:true});
      box.scrollIntoView({block:"start"});
    }

    function addButton(text, select) {
      const button = element("button", text);
      button.type = "button";
      button.setAttribute("aria-controls", panel.id);
      button.setAttribute("aria-expanded", "false");
      button.addEventListener("click", () => show(button, select()));
      actions.append(button);
    }
    if (change) {
      actions.setAttribute("role", "group");
      actions.setAttribute("aria-label", "Сравнить команды для отмены на шаге " + change.step);
      actions.append(element("small", "Разобрать"));
      const origins = [change.original, change.edited].filter(n => n !== null).sort((a,b) => a-b);
      for (const step of [...origins, change.step]) addButton("Шаг " + step, () => step);
    } else {
      const select = document.createElement("select");
      select.setAttribute("aria-label", "Команда пробного расчёта");
      scenario.commands.forEach(({document:code, op}, index) => {
        select.add(new Option("Шаг " + (index + 1) + " · " + code + (op === "post" ? " · Проведение" : " · Отмена"), index + 1));
      });
      select.value = String(comparison.rule.first?.step ?? inspected + 1);
      select.addEventListener("change", closePanel);
      actions.append(select);
      addButton("Разобрать шаг", () => Number(select.value));
    }
    return box;
  }

  function ruleReturns(comparison, scenario) {
    const result = document.createDocumentFragment();
    for (const change of comparison.reversal_changes) {
      const command = scenario.commands[change.step - 1];
      if (command?.op !== "cancel" || command.document !== change.document || change.original === change.edited)
        throw new Error("Invalid cancellation");
      const section = element("section", "", "rule-return");
      section.dataset.step = change.step;
      const title = element("h3", "Шаг " + change.step + " · Отмена " + change.document);
      const columns = element("div", "", "rule-sides");
      columns.append(returnSide(scenario, change, "original", "Исходный код", comparison.original),
        returnSide(scenario, change, "edited", "Копия", comparison.edited));
      section.append(title);
      if (!comparison.rule.movement_changes.includes(change.step)) {
        section.append(element("p", "Товары и количество совпадают. Сравните, какую выдачу отменили в каждой версии."));
      }
      section.append(columns, stepPicker(comparison, scenario, change));
      result.append(section);
    }
    return result;
  }

  function showStockRule(comparison, scenario) {
    const {rule, original, edited} = comparison;
    if (comparison.schema !== "rentgen.expense.stock-register/1" ||
        ![original, edited].every(book => book.schema === "rentgen.expense.register/1" &&
          book.warehouse === scenario.warehouse && book.after === 0 && book.through === rule.steps))
      throw new Error("Different register");
    const preview = JSON.parse(reviewedTrial);
    if (rule.schema !== "rentgen.expense.stock-rule/1" ||
        rule.scenario_sha256 !== preview.trial_sha256 || rule.source_sha256 !== preview.source_sha256 ||
        !/^[0-9a-f]{64}$/.test(rule.edited_sha256) || rule.source_sha256 === rule.edited_sha256 ||
        rule.steps !== report.scenario.commands.length ||
        fragment.source.text.split("\n")[rule.line - fragment.source.first_line]?.trim() !== rule.original ||
        rule.edited !== rule.original.replace(" > ", " >= ")) throw new Error("Source mismatch");
    const first = rule.first;
    if (first && (first.original.status !== "OK" || first.edited.status !== "INSUFFICIENT_STOCK" ||
        first.requested_milli !== first.available_milli || first.available_milli <= 0 ||
        first.edited.movements.length || first.step !== rule.status_changes[0]))
      throw new Error("Different starting stock");
    const heading = first ? "Шаг " + first.step + " · " + first.original.document + " · " +
      first.sku + " · Весь остаток " + quantity(first.available_milli) + " " + product(first.sku).unit :
      "На этой копии результаты совпали";
    const compare = document.createElement("div");
    compare.className = "rule-variants";
    for (const [key, title, operator] of [["original", "Исходный код", ">"], ["edited", "Копия", ">="]]) {
      const variant = document.createElement("div");
      const code = document.createElement("code");
      const [left, right] = rule[key].split(" " + operator + " ");
      code.append(left + " ", element("mark", operator), " " + right);
      variant.append(element("span", title + " · Строка " + rule.line), code);
      if (first) {
        const success = first[key].status === "OK";
        const outcome = element("strong", (success ? "Проведено" : "Отказ") + " · Строка " +
          first[key + "_decision"]);
        outcome.dataset.ok = success;
        variant.append(outcome);
      }
      compare.append(variant);
    }
    ruleResult.append(element("strong", heading), compare);
    if (first) {
      const same = !rule.balance_changes.includes(rule.steps);
      ruleResult.append(element("p", "При равенстве условие >= запрещает выдать весь остаток. " +
        (same ? "В конце истории остатки снова совпадают." : "Конечные остатки различаются.")));
      const facts = document.createElement("dl");
      for (const [label, values] of [["Решения", rule.status_changes], ["Движения", rule.movement_changes],
          ["Остатки", rule.balance_changes]]) {
        facts.append(element("dt", label), element("dd", (values.length === 1 ? "Шаг " : "Шаги ") + values.join(", ")));
      }
      ruleResult.append(ruleGoods(first, scenario), ruleReturns(comparison, scenario), facts);
    } else {
      ruleResult.append(element("p", "Попробуйте выдать ровно весь остаток товара. Проверьте количество во всех строках с тем же кодом."));
    }
    ruleResult.append(stepPicker(comparison, scenario, null));
    ruleResult.append(element("small", "В копии сохранится история с новым количеством. Условие в модуле останется прежним."));
  }

  stockRule.addEventListener("toggle", event => {
    if (event.target !== stockRule) return;
    ruleResult.replaceChildren();
    if (!stockRule.open) return;
    const raw = checkedTrialCopy();
    if (raw === null) return;
    try {
      const result = window.expenseStockRegister(raw);
      if (!result.ok) throw new Error("Stock comparison failed");
      showStockRule(result.comparison, JSON.parse(raw));
    } catch {
      ruleResult.textContent = "Не удалось сверить условия BSL. История и черновик не изменились.";
    }
    stockRule.scrollIntoView({block: "start"});
  });

  trialShow.addEventListener("click", () => {
    trialCopyStatus.textContent = "";
    if (!trialJson.hidden) return hideTrialJson();
    const raw = checkedTrialCopy();
    if (raw === null) return;
    trialJson.value = raw;
    trialJson.hidden = false;
    trialShow.setAttribute("aria-expanded", "true");
    trialShow.textContent = "Скрыть JSON";
    trialJson.focus();
    trialJson.select();
  });

  trialSave.addEventListener("click", () => {
    if (trialSave.hidden) return;
    const raw = checkedTrialCopy();
    if (raw === null) return;
    try {
      downloadJson(raw, "rentgen-" + report.scenario.warehouse + "-trial-" + (inspected + 1) + ".json");
      trialCopyStatus.textContent = "Если загрузка не началась, нажмите «Показать JSON» и скопируйте текст.";
    } catch {
      trialCopyStatus.textContent = "Не удалось начать загрузку. Откройте JSON и скопируйте текст.";
    }
  });

  function clearTrial() {
    reviewedTrial = null;
    trialExport.hidden = trialResult.hidden = trialError.hidden = true;
    trialCopyStatus.textContent = "";
    hideTrialJson();
    trialInput.setCustomValidity("");
    byId("trial-stock").open = false;
    stockRule.open = false;
    ruleResult.replaceChildren();
    byId("trial-steps").replaceChildren();
    byId("trial-balances").replaceChildren();
  }

  // The selected step was rejected. Its balances are the available stock
  // before posting. Count every occurrence of the same SKU in this command.
  function trialLines() {
    const rows = report.scenario.commands[inspected].lines;
    const stock = new Map(report.trace.steps[inspected].balances.map(row => [row.sku, row.milli]));
    const totals = new Map();
    for (const {sku, milli} of rows) totals.set(sku, (totals.get(sku) || 0) + milli);
    return rows.map(({sku, milli}) => {
      const available = stock.get(sku);
      const total = totals.get(sku);
      return {sku, milli, available, total, limit:available - (total - milli), unit:product(sku).unit};
    });
  }

  function selectTrialLine() {
    clearTrial();
    const {sku, milli, available, total, limit, unit} = trialLines()[trialLine.selectedIndex];
    trialInput.value = quantity(milli);
    byId("trial-label").textContent = "Новое количество, " + unit;
    const other = total - milli;
    byId("trial-hint").textContent = sku + " · Доступно " + quantity(available) + " " + unit +
      (other ? " · В других строках " + quantity(other) + " " + unit : "") +
      (limit <= 0 ? ". Одной этой правки не хватит." : "");
    trialFit.hidden = limit <= 0 || limit >= milli;
    trialFit.textContent = trialFit.hidden ? "" : "Подставить " + quantity(limit) + " " + unit;
  }

  function openTrial() {
    if (!inspection.open || trialOpen.hidden || !fragment) return;
    const rows = trialLines();
    byId("trial-context").textContent = report.scenario.commands[inspected].document +
      " · Шаг " + (inspected + 1) + " · " + report.scenario.warehouse;
    trialLine.replaceChildren(...rows.map(({sku, milli, unit}, i) => {
      const option = element("option", (i + 1) + ". " + sku + " · " + quantity(milli) + " " + unit);
      option.value = i + 1;
      return option;
    }));
    // Prefer the last line whose reduction can cover its item's shortfall.
    const canFit = rows.findLastIndex(row => row.limit > 0 && row.available < row.total);
    trialLine.selectedIndex = canFit >= 0 ? canFit : rows.findLastIndex(row => row.available < row.total);
    selectTrialLine();
    openDialog(trialDialog, "trial-title");
  }
  trialOpen.addEventListener("click", openTrial);
  trialLine.addEventListener("change", selectTrialLine);
  trialInput.addEventListener("input", clearTrial);
  function fitTrial() {
    clearTrial();
    trialInput.value = quantity(trialLines()[trialLine.selectedIndex].limit);
  }
  trialFit.addEventListener("click", () => {
    fitTrial();
    trialInput.focus();
    trialInput.select();
  });
  trialDialog.addEventListener("close", () => {
    if (trialDialog.open) return;
    clearTrial();
    trialLine.replaceChildren();
    trialInput.value = "";
    if (inspection.open && !trialOpen.hidden) trialOpen.focus({ preventScroll:true });
  });

  function trialOutcome(outcome, label) {
    const group = document.createElement("div");
    group.setAttribute("role", "group");
    group.setAttribute("aria-label", label);
    group.dataset.label = label;
    group.dataset.ok = outcome.status === "OK";
    const status = outcome.status !== "OK" ? (reasons[outcome.status] || outcome.status) :
      outcome.reverses_step ? "Отменяет шаг " + outcome.reverses_step : "Проведено";
    group.append(element("strong", status),
      element("small", "BSL · стр. " + outcome.decision + " · Рев. " + outcome.revision +
        (outcome.status !== "OK" && outcome.posted ? " · Проведена ранее" : "")));
    if (outcome.movements.length) {
      const moves = outcome.movements.map(({sku, delta_milli}) =>
        sku + " " + (delta_milli > 0 ? "+" : "") + quantity(delta_milli) + " " + product(sku).unit);
      group.append(element("div", moves.join(" · "), "trial-changes"));
    }
    return group;
  }

  function trialStep(change) {
    const row = document.createElement("li");
    row.dataset.step = change.step;
    row.dataset.before = change.before.status;
    row.dataset.after = change.after.status;
    const head = document.createElement("div");
    head.append(element("strong", "Шаг " + change.step), element("code", change.document),
      element("small", change.op === "post" ? "Проведение" : "Отмена"));
    row.append(head, trialOutcome(change.before, "В истории"), trialOutcome(change.after, "В пробном расчёте"));
    return row;
  }

  function renderTrial(data) {
    const accepted = data.steps[0].after.status === "OK";
    const unit = product(data.sku).unit;
    const later = data.steps.length - 1;
    byId("trial-verdict").dataset.tone = accepted ? "success" : "error";
    byId("trial-summary").textContent = (accepted ? "Проведение пройдёт." : "Отказ сохранится.") +
      (later ? " Последующих шагов с изменениями — " + later + "." : " Дальнейших изменений нет.");
    byId("trial-total").textContent = data.sku + " во всех строках · " +
      quantity(data.requested_milli) + " → " + quantity(data.trial_requested_milli) + " " + unit +
      " · Доступно " + quantity(data.available_milli) + " " + unit;
    byId("trial-steps").replaceChildren(...data.steps.map(trialStep));
    const same = data.balances.every(item => item.before_milli === item.after_milli);
    byId("trial-stock-title").textContent = same ? "Конечные остатки совпадают" : "Как изменятся конечные остатки";
    byId("trial-balances").replaceChildren(...data.balances.map(({sku, before_milli, after_milli}) => {
      const row = document.createElement("li");
      row.dataset.sku = sku;
      row.append(element("code", sku), element("span", quantity(before_milli) + " → " +
        quantity(after_milli) + " " + product(sku).unit));
      return row;
    }));
    if (accepted) {
      reviewedTrial = JSON.stringify(data);
      trialSave.hidden = window.self !== window.top || !canDownloadJson();
      trialExport.hidden = false;
    }
    trialResult.hidden = false;
  }

  function runTrial() {
    clearTrial();
    const value = readQuantity(trialInput);
    if (value === null) return;
    const row = trialLines()[trialLine.selectedIndex];
    if (row.milli === value) {
      trialInput.setCustomValidity("Укажите количество, которое отличается от исходного.");
      trialInput.reportValidity();
      return;
    }
    const change = {step:inspected + 1, line:trialLine.selectedIndex + 1, new_milli:value};
    try {
      const {ok, trial} = window.expenseTrial(report.scenario, change);
      if (ok && trial.schema === "rentgen.expense.trial/1" && trial.warehouse === report.scenario.warehouse &&
          trial.source_sha256 === fragment.source.sha256 && trial.step === change.step && trial.line === change.line &&
          trial.sku === row.sku && trial.old_milli === row.milli && trial.new_milli === value &&
          trial.available_milli === row.available && trial.requested_milli === row.total &&
          trial.trial_requested_milli === row.total - row.milli + value &&
          trial.steps[0].step === change.step && trial.steps[0].before.status === "INSUFFICIENT_STOCK") {
        renderTrial(trial);
        return;
      }
    } catch {
      clearTrial();
    }
    trialError.textContent = "Не удалось сверить пробный расчёт с историей. Данные не изменились.";
    trialError.hidden = false;
  }

  byId("trial-run").addEventListener("click", runTrial);
  trialInput.addEventListener("keydown", event => {
    if (event.key !== "Enter" || event.isComposing || event.repeat) return;
    event.preventDefault();
    runTrial();
  });

  const inspection = byId("inspect-dialog");
  const sourceArea = byId("inspect-source");
  const sourceToggle = byId("source-toggle");
  let fragment;

  function displaySource(expanded, area = sourceArea, index = fragment.index) {
    const { parts, first, count } = fragment;
    const start = expanded ? 0 : Math.max(0, index - 3);
    const end = expanded ? count : Math.min(count, index + 4);
    area.replaceChildren();
    for (let i = start; i < end; i++) {
      const line = element(i === index ? "mark" : "span", parts[i * 2]);
      line.dataset.line = first + i;
      if (i === index) line.setAttribute("aria-current", "true");
      area.append(line, parts[i * 2 + 1] || "");
    }
    if (area === sourceArea) {
      sourceToggle.setAttribute("aria-expanded", String(expanded));
      sourceToggle.textContent = expanded ? "Только контекст" : "Весь фрагмент";
    }
    const selected = area.querySelector("mark");
    area.scrollTop = selected.offsetTop - (area.clientHeight - selected.offsetHeight) / 2;
  }

  sourceToggle.addEventListener("click", () => {
    if (fragment) displaySource(sourceToggle.getAttribute("aria-expanded") !== "true");
  });
  inspection.addEventListener("close", () => {
    if (inspection.open) return;
    fragment = null;
    resetDebug();
    sourceArea.replaceChildren();
  });

  function openInspection() {
    const selected = report.trace.steps[inspected];
    if (!selected) return;
    fragment = null;
    resetDebug();
    byId("inspect-title").textContent = "Разбор шага " + (inspected + 1);
    byId("inspect-context").textContent = selected.document +
      (selected.op === "post" ? " · Проведение" : " · Отмена проведения");
    trialOpen.hidden = true;
    byId("inspect-result").hidden = true;
    const error = byId("inspect-error");
    error.hidden = true;
    error.textContent = "";
    function fail(message) {
      error.hidden = false;
      error.textContent = message;
    }
    openDialog(inspection, "inspect-title");
    let result;
    try {
      result = window.expenseInspect(report.scenario);
    } catch {
      return fail("Встроенный исполнитель BSL недоступен.");
    }
    if (!result.ok) return fail("Не удалось выполнить разбор. " + result.error);
    const step = result.report.trace.steps[inspected];
    const decision = result.decisions[inspected];
    const first = result.source.first_line;
    // Preserve line endings for copying. Only the interpreter chooses the return line.
    const parts = result.source.text.split(/(\r\n?|\n)/);
    const count = Math.ceil(parts.length / 2) - Number(parts.at(-1) === "");
    const index = decision - first;
    if (!step || !Number.isInteger(decision) || !Number.isInteger(first) || first < 1 || index < 0 || index >= count) {
      return fail("В результате BSL нет строки возврата для выбранного шага.");
    }
    const status = byId("inspect-status");
    status.dataset.status = step.status;
    status.textContent = "Статус BSL · " + step.status;
    if (reasons[step.status]) status.append(" · " + reasons[step.status]);
    const match = byId("inspect-match");
    match.dataset.matched = result.matched;
    match.textContent = result.matched ? "Весь сценарий совпадает с эталонным расчётом." :
      "Первое расхождение с эталоном — " + result.path + ". Эталонный статус этого шага — " + selected.status + ".";
    const stockRefusal = result.matched && step.status === "INSUFFICIENT_STOCK" && selected.status === step.status;
    trialOpen.hidden = !stockRefusal;
    byId("inspect-line").textContent = decision;
    byId("inspect-sha256").textContent = result.source.sha256;
    byId("inspect-result").hidden = false;
    fragment = { parts, first, count, index, source: result.source, stockRefusal };
    displaySource(false);
    byId("debug-open").hidden = false;
  }
  byId("inspect-open").addEventListener("click", openInspection);

  const eventChoice = byId("debug-event");
  const debugTarget = byId("debug-target");
  const debugCondition = byId("debug-condition");
  const debugShortage = byId("debug-shortage");
  const shortageCondition = "Пара.Значение > Остатки[Пара.Ключ]";
  const debugFeedback = byId("debug-feedback");
  let recording = null;

  function resetDebug() {
    recording = null;
    inspection.classList.remove("debugging");
    byId("debug-panel").hidden = true;
    byId("debug-open").hidden = !fragment;
    byId("inspect-result").hidden = !fragment;
    byId("inspect-info").hidden = false;
    byId("debug-error").hidden = true;
    byId("debug-error").textContent = "";
    debugTarget.value = "";
    debugCondition.value = "";
    debugShortage.hidden = true;
    debugFeedback.textContent = "";
    for (const id of ["debug-event", "debug-line", "debug-source", "debug-stack", "debug-locals"]) {
      byId(id).replaceChildren();
    }
  }

  // Bind the recording to the selected command and the exact inspected module.
  function validRecording(data) {
    const command = report.scenario.commands[inspected];
    const inSource = line => Number.isInteger(line) && line >= fragment.first && line < fragment.first + fragment.count;
    if (data.step !== inspected + 1 || data.source?.text !== fragment.source.text ||
        data.source.first_line !== fragment.first || data.source.sha256 !== fragment.source.sha256 ||
        data.decision !== fragment.first + fragment.index || !Array.isArray(data.events) ||
        !data.events.length || data.events.length > 768 || data.events.at(-1)?.line !== data.decision) return false;
    return data.events.every(event => {
      const { line, stack, locals } = event || {};
      if (!inSource(line) || !Array.isArray(stack) || stack.length !== 2 ||
          stack[0]?.function !== "ПрименитьКоманду" || stack[0].line !== line ||
          stack[1]?.function !== "РассчитатьШаги" || !inSource(stack[1].line) ||
          locals?.["Действие.document"] !== command.document || locals["Действие.op"] !== command.op) return false;
      const values = Object.values(locals);
      return values.length <= 32 && values.every(value =>
        value === null || typeof value === "string" || typeof value === "boolean" || Number.isSafeInteger(value));
    });
  }

  function localValue(value) {
    if (value === null) return "Неопределено";
    if (typeof value === "boolean") return value ? "Истина" : "Ложь";
    return String(value);
  }

  function showEvent(index) {
    const event = recording?.events[index];
    if (!event) return;
    recording.index = index;
    const focused = document.activeElement;
    const atEnd = index === recording.events.length - 1;
    byId("debug-prev").disabled = index === 0;
    byId("debug-next").disabled = atEnd;
    byId("debug-return").disabled = atEnd;
    eventChoice.value = String(index + 1);
    if (focused?.disabled) eventChoice.focus();
    debugFeedback.textContent = "";
    byId("debug-line").textContent = event.line;
    displaySource(true, byId("debug-source"), event.line - fragment.first);
    byId("debug-stack").replaceChildren(...event.stack.map(frame => {
      const item = document.createElement("li");
      item.append(element("code", frame.function), element("span", "стр. " + frame.line));
      return item;
    }));
    // Keep the checked pair together even when the previous loop's variables remain in scope.
    const priority = ["Пара.Ключ", "Пара.Значение", "Остатки[Пара.Ключ]", "Позиция.sku", "Позиция.milli",
      "Сумма", "Остатки[Позиция.sku]", "Объем", "Дельта"];
    const names = new Set([...priority.filter(key => Object.hasOwn(event.locals, key)), ...Object.keys(event.locals)]);
    byId("debug-locals").replaceChildren(...Array.from(names, name => {
      const row = document.createElement("div");
      row.dataset.name = name;
      row.append(element("dt", name), element("dd", localValue(event.locals[name])));
      return row;
    }));
    byId("debug-locals").scrollTop = 0;
  }

  function openRecording() {
    if (!fragment) return;
    const error = byId("debug-error");
    let result;
    try {
      result = window.expenseDebug(report.scenario, inspected + 1);
    } catch {
      result = null;
    }
    if (result?.ok !== true || !validRecording(result)) {
      error.textContent = "Не удалось открыть запись исполнения для этого шага." +
        (typeof result?.error === "string" ? " " + result.error : "");
      error.hidden = false;
      return;
    }
    error.hidden = true;
    // A stock refusal returns immediately after the failed comparison.
    const check = result.events.at(-2);
    const shortage = fragment.stockRefusal && typeof check?.locals["Пара.Ключ"] === "string" &&
      Number.isSafeInteger(check.locals["Пара.Значение"]) && Number.isSafeInteger(check.locals["Остатки[Пара.Ключ]"]);
    recording = { events: result.events, index: 0, shortageLine: shortage ? check.line : null };
    debugShortage.hidden = !shortage;
    eventChoice.replaceChildren(...result.events.map((_, i) => new Option((i + 1) + " из " + result.events.length, i + 1)));
    byId("inspect-result").hidden = true;
    byId("inspect-info").hidden = true;
    byId("debug-open").hidden = true;
    byId("debug-panel").hidden = false;
    inspection.classList.add("debugging");
    showEvent(0);
    inspection.scrollTop = 0;
    eventChoice.focus({ preventScroll: true });
  }
  byId("debug-open").addEventListener("click", openRecording);
  byId("debug-back").addEventListener("click", () => {
    resetDebug();
    byId("debug-open").focus();
  });
  eventChoice.addEventListener("change", () => showEvent(eventChoice.selectedIndex));
  byId("debug-prev").addEventListener("click", () => showEvent(recording.index - 1));
  byId("debug-next").addEventListener("click", () => showEvent(recording.index + 1));
  byId("debug-return").addEventListener("click", () => showEvent(recording.events.length - 1));

  function matchingVisits(line, condition) {
    const { events } = recording;
    if (!condition) {
      return events.flatMap((event, index) => event.line === line ? [index + 1] : []);
    }
    let result;
    try {
      result = window.expenseDebugMatches(report.scenario, inspected + 1, line, condition);
    } catch {
      result = null;
    }
    if (result?.ok === false && result.error === "INVALID_CONDITION") {
      debugFeedback.textContent = "Проверьте имена и типы значений на всех проходах строки. " +
        "Пример условия — Сумма > 0. Предел — 256 байт UTF-8.";
      return null;
    }
    if (result?.ok === false && result.error === "LINE_NOT_REACHED") {
      debugFeedback.textContent = "Строка " + line + " на этом шаге не выполнялась.";
      return null;
    }
    const hits = result?.hits;
    if (result?.ok !== true || hits?.step !== inspected + 1 || hits.line !== line ||
        hits.source_sha256 !== fragment.source.sha256 || hits.events !== events.length ||
        !Array.isArray(hits.visits) || hits.visits.length > events.length ||
        !hits.visits.every((n, i, all) => Number.isInteger(n) && n > (i ? all[i - 1] : 0) && events[n - 1]?.line === line)) {
      debugFeedback.textContent = "Не удалось сверить результат поиска с записью исполнения.";
      return null;
    }
    return hits.visits;
  }

  function findVisit(backward, fromStart = false) {
    const raw = debugTarget.value.trim();
    const line = Number(raw);
    if (!/^\d+$/.test(raw) || line < fragment.first || line >= fragment.first + fragment.count) {
      debugFeedback.textContent = "Укажите строку от " + fragment.first + " до " + (fragment.first + fragment.count - 1) + ".";
      return;
    }
    const condition = debugCondition.value;
    const visits = matchingVisits(line, condition);
    if (visits === null) return;
    const current = fromStart ? 0 : recording.index + 1;
    const next = backward ? visits.findLast(n => n < current) : visits.find(n => n > current);
    if (!next) {
      const direction = backward ? "Раньше" : "Дальше";
      if (condition) debugFeedback.textContent = visits.length ? direction + " совпадений нет." :
        "На строке " + line + " нет совпадений.";
      else debugFeedback.textContent = direction + " строка " + line + " не выполняется.";
      return;
    }
    showEvent(next - 1);
    if (!condition) return;
    let message = "Совпадение " + (visits.indexOf(next) + 1) + " из " + visits.length + ".";
    if (line === recording.shortageLine && condition === shortageCondition) {
      const locals = recording.events[next - 1].locals;
      const sku = locals["Пара.Ключ"];
      const unit = " " + product(sku).unit;
      const endUnit = unit.endsWith(".") ? unit : unit + ".";
      const requested = locals["Пара.Значение"];
      const available = locals["Остатки[Пара.Ключ]"];
      message += " " + sku + " · нужно " + quantity(requested) + unit + ", есть " +
        quantity(available) + endUnit + " Не хватает " + quantity(requested - available) + endUnit;
    }
    debugFeedback.textContent = message;
  }
  function findShortage() {
    if (!recording?.shortageLine) return;
    debugTarget.value = String(recording.shortageLine);
    debugCondition.value = shortageCondition;
    findVisit(false, true);
  }
  debugShortage.addEventListener("click", findShortage);
  byId("debug-go").addEventListener("click", () => findVisit(false));
  byId("debug-earlier").addEventListener("click", () => findVisit(true));
  for (const input of [debugTarget, debugCondition]) {
    input.addEventListener("input", () => { debugFeedback.textContent = ""; });
    input.addEventListener("keydown", event => {
      if (event.key === "Enter" && !event.repeat && !event.isComposing) {
        event.preventDefault();
        findVisit(event.shiftKey);
      }
    });
  }

  function readLines() {
    const items = [];
    for (const row of lines.rows) {
      const milli = readQuantity(row.querySelector("input"));
      if (milli === null) return null;
      items.push({ sku: row.querySelector("select").value, milli });
    }
    return items;
  }

  function acceptReport(next) {
    report = next;
    changed = true;
    drafts.delete(active);
    showRows(rowsFor(active));
    showHistory();
    byId("status").scrollIntoView({ block: "nearest" });
  }

  function applyCommand(op) {
    if (correction || !validCode(number)) return;
    notice();
    switchDocument();
    if (byId(op).disabled) return;
    const items = op === "post" ? readLines() : [];
    if (!items) return;
    const command = { op, document: active, expected_revision: lastStep(active)?.revision ?? 0, lines: items };
    const scenario = report.scenario;
    const result = window.expenseRun({ ...scenario, commands: [...scenario.commands, command] });
    if (!result.ok) return notice("Не удалось выполнить команду. " + result.error, true);
    acceptReport(result.report);
  }

  byId("correction-open").addEventListener("click", () => {
    if (!validCode(number)) return;
    switchDocument();
    if (byId("correction-open").disabled) return;
    notice();
    correction = {
      warehouse: report.scenario.warehouse, document: active, expected_revision: lastStep(active).revision,
    };
    showRows(rowsFor(active));
    const first = lines.querySelector("input");
    first.focus();
    first.select();
  });

  byId("correction-discard").addEventListener("click", () => {
    if (!correction) return;
    correction = null;
    clearCorrectionError();
    showRows(rowsFor(active));
    byId("correction-open").focus();
  });

  function completeCorrection(next) {
    const start = report.trace.steps.length;
    const commands = next?.scenario?.commands;
    const steps = next?.trace?.steps;
    if (commands?.length !== start + 2 || steps?.length !== start + 2) return false;
    return ["cancel", "post"].every((op, i) => {
      const command = commands[start + i];
      const step = steps[start + i];
      return command?.op === op && command.document === active && step?.op === op &&
        step.document === active && step.status === "OK" && step.posted === (op === "post");
    });
  }

  function applyCorrection() {
    if (!correction) return;
    clearCorrectionError();
    const items = readLines();
    if (!items) return;
    const previous = recordedLines(active);
    if (items.length === previous.length &&
        items.every(({ sku, milli }, i) => sku === previous[i].sku && milli === previous[i].milli)) {
      correctionError.textContent = "Строки не изменились. Измените товар или количество, добавьте или удалите строку.";
      correctionError.scrollIntoView({ block: "nearest" });
      return;
    }
    // Only the engine sees the intermediate cancellation. Never submit it on its own.
    let result;
    try {
      result = window.expenseCorrect(JSON.stringify(report.scenario), JSON.stringify({ ...correction, lines: items }));
    } catch {
      result = null;
    }
    if (result?.ok !== true || !completeCorrection(result.report)) {
      const code = result?.error || "CALCULATION_FAILED";
      correctionError.dataset.error = code;
      correctionError.textContent = (reasons[code] || "Не удалось исправить накладную") +
        ". История и остатки не изменились.";
      correctionError.scrollIntoView({ block: "nearest" });
      return;
    }
    correction = null;
    acceptReport(result.report);
    notice("Накладная исправлена. В историю добавлены отмена и новое проведение. Ревизия " + lastStep(active).revision + ".");
    const open = byId("correction-open");
    (open.disabled ? number : open).focus({ preventScroll: true });
  }

  // A sandbox can block form submission before a submit event is dispatched.
  // These actions are entirely local. Keep Enter in the document picker for
  // choosing a number without posting the newly selected invoice.
  function localAction(container, button, action, allowEnter = () => true) {
    const target = byId(button);
    target.addEventListener("click", action);
    byId(container).addEventListener("keydown", event => {
      if (target.disabled || event.key !== "Enter" || event.isComposing || event.defaultPrevented ||
          event.ctrlKey || event.metaKey || event.altKey || event.shiftKey ||
          !event.target.matches("input:not([list])")) return;
      event.preventDefault();
      // Keep focus in the input. A held key must not activate a reset button.
      if (!event.repeat && allowEnter()) target.click();
    });
  }
  localAction("invoice", "post", () => applyCommand("post"));
  localAction("invoice", "correction-apply", applyCorrection);
  byId("cancel").addEventListener("click", () => applyCommand("cancel"));
  byId("replay").addEventListener("click", () => {
    const result = window.expenseRun(report.scenario);
    if (!result.ok) return notice("Не удалось повторить сценарий. " + result.error, true);
    report = result.report;
    showHistory();
    updateControls();
    notice("Сценарий повторён с начальных остатков. Шагов в истории — " + report.trace.steps.length + ".");
  });

  function load(result, example = false) {
    if (!result.ok) {
      notice("Не удалось открыть сценарий. Проверьте формат rentgen.expense/1. " + result.error, true);
      return;
    }
    report = result.report;
    drafts.clear();
    correction = null;
    clearCorrectionError();
    const restored = result.workspace;
    changed = Boolean(restored);
    active = restored?.active || report.trace.steps.at(-1)?.document || "RN-001";
    if (restored) {
      for (const draft of restored.drafts) drafts.set(draft.document, draft.rows);
      if (restored.correction) {
        const { warehouse, document, expected_revision } = restored.correction;
        correction = { warehouse, document, expected_revision };
      }
    }
    number.value = active;
    showDocumentCode();
    number.setCustomValidity("");
    byId("command").open = false;
    byId("warehouse").textContent = report.scenario.warehouse;
    byId("bsl").value = "";
    receiptInput.value = "";
    byId("scenario-json").value = "";
    byId("paste-json").value = "";
    byId("paste-result").textContent = "";
    showRows(example ? [{ sku: "CABLE", value: "12,5" }, { sku: "SOCKET", value: "4" }] :
      restored?.correction?.rows || rowsFor(active));
    showHistory();
    if (restored && inspected !== restored.inspected - 1) inspect(restored.inspected - 1);
    notice();
  }

  document.querySelectorAll("[data-close]").forEach(button => {
    button.addEventListener("click", () => button.closest("dialog").close());
  });
  const canReplaceDirectly = () => !changed && !correction;
  const newWarning = byId("new-dialog").querySelector("p");
  const defaultWarning = newWarning.textContent;
  byId("new").addEventListener("click", () => {
    newWarning.textContent = canReplaceDirectly() ? defaultWarning :
      "Чтобы сохранить историю, черновики и незавершённое исправление, выберите «Черновики». " +
      "Чтобы удалить текущую историю и правки, нажмите «Начать заново».";
    const warehouse = byId("new-warehouse");
    warehouse.value = sample.warehouse;
    warehouse.setCustomValidity("");
    byId("opening").replaceChildren(...sample.opening.map(({ sku, milli }) => {
      const label = element("label", product(sku).name + ", " + product(sku).unit);
      const input = document.createElement("input");
      input.inputMode = "decimal";
      input.autocomplete = "off";
      input.value = quantity(milli);
      input.dataset.sku = sku;
      label.append(input);
      return label;
    }));
    byId("new-dialog").showModal();
  });
  localAction("opening-form", "confirm-new", () => {
    const warehouse = byId("new-warehouse");
    if (!validCode(warehouse)) return;
    const opening = [];
    for (const input of byId("opening").querySelectorAll("input")) {
      const milli = readQuantity(input, true);
      if (milli === null) return;
      opening.push({ sku: input.dataset.sku, milli });
    }
    byId("new-dialog").close();
    const result = window.expenseRun({ ...sample, warehouse: warehouse.value, opening });
    load(result, true);
    if (result.ok) {
      changed = warehouse.value !== sample.warehouse || opening.some((item, i) => item.milli !== sample.opening[i].milli);
    }
  }, canReplaceDirectly);

  const exchange = byId("copy-dialog");
  const replaceDialog = byId("replace-dialog");
  const pasteResult = byId("paste-result");
  let replacement = null;

  function compareExampleReturns() {
    openTrial();
    if (!trialDialog.open || trialFit.hidden) return;
    fitTrial();
    runTrial();
    if (!reviewedTrial) return;
    // Focus the first changed cancellation after the normal comparison
    // has been calculated. No draft, command or saved rule is changed.
    stockRule.addEventListener("toggle", () => {
      if (!trialDialog.open || !stockRule.open) return;
      const heading = ruleResult.querySelector(".rule-return h3") || stockRule.querySelector("summary");
      if (heading.tagName === "H3") heading.tabIndex = -1;
      heading.focus({preventScroll: true});
      heading.scrollIntoView({block: "start"});
    }, {once: true});
    stockRule.open = true;
  }

  function openValidated(result, tutorial = null) {
    if (exchange.open) exchange.close();
    load(result);
    if (tutorial) {
      const {refusal, compareReturns} = tutorial;
      inspect(refusal);
      notice("Открыт учебный пример. Выбран шаг " + (refusal + 1) + " из " + report.trace.steps.length + ".");
      byId("inspect-open").focus({preventScroll: true});
      openInspection();
      if (!fragment) return;
      if (compareReturns) return compareExampleReturns();
      openRecording();
      findShortage();
      debugFeedback.scrollIntoView({block: "nearest"});
      return;
    }
    if (result.workspace) {
      notice("Рабочая копия открыта. Черновиков — " + drafts.size +
        (correction ? ". Исправление не применено." : ".") + " Новых движений нет.");
    } else notice("Сценарий открыт. Шагов в истории — " + report.trace.steps.length + ".");
  }

  function prepareAdvance(result, raw) {
    const blocked = message => ({ message });
    if (number.value !== active) return blocked("Проверьте номер накладной перед обновлением истории.");
    const original = pendingCopy();
    if (original.drafts.length > draftLimit)
      return blocked("Сохраните черновики по частям перед заменой истории.");
    try {
      const input = JSON.stringify(original);
      const checked = window.expenseAdvanceWorkspace(input, raw);
      if (checked?.error === "WORKSPACE_REVISION_CHANGED") {
        for (const code of [active, ...original.drafts.map(d => d.document)]) {
          const before = lastStep(code)?.revision ?? 0;
          const after = result.report.trace.steps.findLast(step => step.document === code)?.revision ?? 0;
          if (before !== after) return blocked("Ревизия " + code + " изменилась с " + before + " до " + after +
            ". Отмените открытие и сохраните свою рабочую копию через «Черновики».");
        }
      }
      if (checked?.ok !== true) {
        const reasons = {
          WORKSPACE_DIVERGED: "В файле другой склад, начальные остатки или история. Сохранить черновики при замене нельзя.",
          WORKSPACE_UNCHANGED: "Новых шагов нет. Чтобы оставить свои правки, нажмите «Отмена».",
          WORKSPACE_REVISION_CHANGED: "Ревизия открытой накладной или одного из черновиков изменилась. Сначала сохраните свою рабочую копию.",
          WORKSPACE_CORRECTION_LIMIT: "В новой истории не осталось двух свободных шагов для исправления.",
          INVALID_WORKSPACE: "Не удалось сохранить все поля. Проверьте строки в разделе «Черновики».",
        };
        return blocked(reasons[checked?.error] || "Не удалось проверить продолжение истории.");
      }
      const { scenario, trace } = result.report;
      const work = JSON.parse(checked.workspace_json);
      const expected = { ...original, scenario, inspected: original.inspected || trace.steps.length };
      if (!sameCopy(work, expected) || !sameCopy(checked.trace, trace))
        return blocked("Результаты проверки разошлись. История не обновлена.");
      return { input, work, message: "Можно обновить историю с " + original.scenario.commands.length +
        " до " + trace.steps.length + " шагов и сохранить ввод. Черновиков — " + work.drafts.length +
        (work.correction ? ". Исправление останется открытым." : ".") };
    } catch {
      return blocked("Не удалось проверить продолжение истории.");
    }
  }

  function importScenario(raw) {
    // Pass the original text to both strict readers. Parsing the outer object
    // in JS first would discard duplicate fields before Rust could reject them.
    let result = window.expenseRunText(raw);
    if (!result.ok) {
      const checked = window.expenseWorkspace(raw);
      if (checked.ok === true) {
        const copy = JSON.parse(checked.workspace_json);
        result = { ok: true, workspace: copy, report: { scenario: copy.scenario, trace: checked.trace } };
      } else {
        const error = "Проверьте формат сценария rentgen.expense/1 или рабочей копии и размер до 256 КиБ. " +
          result.error + " · " + checked.error;
        if (exchange.open) pasteResult.textContent = error;
        else notice(error, true);
        return;
      }
    }
    if (canReplaceDirectly()) return openValidated(result);
    offerReplacement(result, result.workspace ? null : prepareAdvance(result, raw));
  }

  function showExample(button, compareReturns) {
    if (report.trace.steps.length) return;
    let example;
    try {
      const bytes = Uint8Array.from(atob(button.dataset.scenario), c => c.charCodeAt(0));
      example = window.expenseRunText(new TextDecoder("utf-8", {fatal: true}).decode(bytes));
    } catch {
      example = null;
    }
    const refusal = example?.ok === true
      ? example.report.trace.steps.findIndex(step => step.status === "INSUFFICIENT_STOCK") : -1;
    if (refusal < 0) return notice("Не удалось проверить учебный пример. Ввод сохранён в форме.", true);
    const tutorial = {refusal, compareReturns};
    if (canReplaceDirectly()) return openValidated(example, tutorial);
    // A tutorial can only replace a workspace after confirmation. It must
    // never be offered as a continuation of the user's warehouse history.
    offerReplacement(example, null, tutorial);
  }
  byId("example-refusal").addEventListener("click", event => showExample(event.currentTarget, false));
  byId("example-returns").addEventListener("click", event => showExample(event.currentTarget, true));

  function offerReplacement(result, advance, tutorial = null) {
    replacement = { result, advance, tutorial };
    byId("replace-title").textContent = tutorial ? "Открыть пример вместо текущего ввода?" :
      result.workspace ? "Открыть рабочую копию?" : "Как открыть историю?";
    byId("advance-info").hidden = !advance;
    byId("advance-info").textContent = advance?.message || "";
    byId("advance-history").hidden = !advance?.work;
    byId("replace-confirm").disabled = false;
    byId("replace-info").textContent = result.workspace ?
      "«Заменить всё» откроет рабочую копию вместо текущей истории и черновиков. Новых движений не будет." :
      "«Заменить всё» удалит из формы текущую историю и незавершённые правки.";
    openDialog(replaceDialog, "replace-cancel");
  }

  replaceDialog.addEventListener("close", () => {
    if (!replaceDialog.open) replacement = null;
  });
  byId("advance-history").addEventListener("click", () => {
    if (!replaceDialog.open || !replacement?.advance?.work) return;
    const { result, advance } = replacement;
    if (number.value !== active || JSON.stringify(pendingCopy()) !== advance.input) {
      byId("advance-info").textContent = "Ввод изменился. Отмените открытие и выберите файл заново.";
      byId("advance-history").hidden = true;
      byId("replace-confirm").disabled = true;
      byId("replace-cancel").focus();
      replacement = null;
      return;
    }
    replaceDialog.close();
    openValidated({ ...result, workspace: advance.work });
    notice("История обновлена. Всего шагов — " + report.trace.steps.length +
      ". Черновиков в форме — " + drafts.size + "." + (correction ? " Исправление не применено." : ""));
  });
  byId("replace-confirm").addEventListener("click", () => {
    const selected = replacement;
    replaceDialog.close();
    if (selected) openValidated(selected.result, selected.tutorial);
  });

  // A delayed read cannot replace a newer edit, import or dialog.
  let pendingRead = null;
  function dismissRead() {
    if (!pendingRead) return;
    // WebKit may still need the file selection while reading the Blob.
    // Never reset a later selection in response to the preceding request.
    const input = byId("file");
    if (input.files?.[0] === pendingRead.file) input.value = "";
    pendingRead = null;
    byId("open").disabled = false;
  }
  document.addEventListener("input", dismissRead, true);
  document.addEventListener("click", event => {
    if (event.target.closest("button")) dismissRead();
  }, true);

  byId("open").addEventListener("click", () => {
    if (typeof File === "undefined" || !File.prototype.arrayBuffer) return showExchange(true);
    byId("file").click();
  });
  byId("file").addEventListener("change", async event => {
    const file = event.target.files?.[0];
    if (!file || document.querySelector("dialog[open]")) {
      event.target.value = "";
      return;
    }
    if (file.size > 256 * 1024) {
      event.target.value = "";
      return notice("Сценарий или рабочая копия должны быть не больше 256 КиБ.", true);
    }
    const request = { file };
    pendingRead = request;
    byId("open").disabled = true;
    let bytes;
    try {
      bytes = await file.arrayBuffer();
    } catch {
      if (pendingRead === request) {
        dismissRead();
        notice("Не удалось прочитать файл. Выберите его заново или вставьте текст через «JSON для BSL».", true);
      }
      return;
    }
    if (pendingRead !== request) return;
    dismissRead();
    if (bytes.byteLength !== file.size || bytes.byteLength > 256 * 1024) {
      return notice("Размер файла изменился. Откройте сценарий заново.", true);
    }
    let raw;
    try {
      raw = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
    } catch {
      return notice("Не удалось декодировать сценарий. Сохраните JSON в кодировке UTF-8.", true);
    }
    importScenario(raw);
  });
  function canDownloadJson() {
    return typeof Blob === "function" && typeof window.URL?.createObjectURL === "function" &&
      typeof window.URL.revokeObjectURL === "function";
  }

  function downloadJson(raw, filename) {
    const blob = new Blob([raw], { type: "application/json" });
    const link = document.createElement("a");
    link.href = URL.createObjectURL(blob);
    link.download = filename;
    try {
      link.click();
    } finally {
      setTimeout(() => URL.revokeObjectURL(link.href), 30000);
    }
  }

  byId("save").addEventListener("click", () => {
    if (!canDownloadJson()) return showExchange(false);
    downloadJson(JSON.stringify(report.scenario), "rentgen-" + report.scenario.warehouse + ".json");
    notice("В JSON включены начальные остатки и история операций. Для сохранения строк без проведения выберите «Черновики».");
  });

  // A workspace is an explicit file, separate from the scenario sent to BSL.
  // Keep pending input as text. No parse, normalization or post is implied.
  const workspace = byId("workspace-dialog");
  const workspaceShow = byId("workspace-show");
  const workspaceSave = byId("workspace-save");
  const workspaceText = byId("workspace-json");
  const workspaceStatus = byId("workspace-status");
  const workspaceError = byId("workspace-error");

  function pendingCopy() {
    const pending = new Map(drafts);
    if (!lastStep(active)?.posted) pending.set(active, currentRows());
    return {
      schema: "rentgen.expense.workspace/1", scenario: report.scenario,
      active, inspected: inspected + 1,
      drafts: Array.from(pending, ([document, rows]) => ({ document, rows })),
      correction: correction ? { ...correction, rows: currentRows() } : null,
    };
  }

  // The WASM response can reorder object keys. Retain array order and
  // compare every field rather than comparing the two encodings as strings.
  function sameCopy(a, b) {
    if (a === b) return true;
    if (a === null || b === null || typeof a !== "object" || typeof b !== "object" ||
        Array.isArray(a) !== Array.isArray(b)) return false;
    const keys = Object.keys(a);
    return keys.length === Object.keys(b).length &&
      keys.every(key => Object.hasOwn(b, key) && sameCopy(a[key], b[key]));
  }

  function validatedWorkspace(copy) {
    if (!copy || copy.drafts.length > draftLimit) return null;
    for (const draft of [...copy.drafts, copy.correction]) {
      if (!draft) continue;
      const at = draft.rows.findIndex(row => !/^[0-9., ]{0,32}$/.test(row.value));
      if (at === -1) continue;
      workspaceError.textContent = draft.document + ", строка " + (at + 1) +
        ". В поле количества можно сохранить до 32 цифр, пробелов, точек и запятых. Строки не изменены.";
      return null;
    }
    const raw = JSON.stringify(copy);
    try {
      const checked = window.expenseWorkspace(raw);
      if (checked?.ok === true && typeof checked.workspace_json === "string" &&
          sameCopy(JSON.parse(checked.workspace_json), copy) && sameCopy(checked.trace, report.trace)) return checked.workspace_json;
    } catch {
      // The original history and all edits stay in the active form.
    }
    workspaceError.textContent = "Не удалось проверить рабочую копию. История и черновики остались в форме.";
    return null;
  }

  function hideWorkspaceJson() {
    workspaceText.hidden = true;
    workspaceText.value = "";
    workspaceShow.setAttribute("aria-expanded", "false");
    workspaceShow.textContent = "Показать JSON";
  }

  function describeWorkspace(copy, total) {
    byId("workspace-warehouse").textContent = copy.scenario.warehouse;
    byId("workspace-active").textContent = copy.active;
    byId("workspace-step").textContent = copy.inspected ? copy.inspected + " из " + copy.scenario.commands.length : "На начало";
    const documentAtStep = copy.scenario.commands[copy.inspected - 1]?.document;
    const other = byId("workspace-step-document");
    other.hidden = !documentAtStep || documentAtStep === copy.active;
    other.textContent = other.hidden ? "" : documentAtStep;
    const count = copy.drafts.length;
    byId("workspace-drafts").textContent = (count === total ?
      "Черновиков — " + count : "В этой части — " + count + " из " + total + " черновиков") +
      (copy.correction ? " · Есть исправление" : "");
    const list = byId("workspace-list");
    list.replaceChildren();
    for (const draft of [copy.correction, ...copy.drafts]) {
      if (!draft) continue;
      const row = element("li", "");
      const code = element("code", draft.document);
      const label = (draft === copy.correction ? "Исправление" : "Черновик") + " · " + rowCount(draft.rows.length);
      if (!copy.correction && draft.document !== copy.active) {
        const open = element("button", "", "link");
        open.type = "button";
        open.append(code);
        open.setAttribute("aria-label", "Вернуться к черновику " + draft.document);
        open.addEventListener("click", () => {
          workspace.close();
          number.value = draft.document;
          number.setCustomValidity("");
          showDocumentCode();
          switchDocument();
          lines.querySelector("input").focus();
        });
        row.append(open);
      } else row.append(code);
      row.append(element("span", label));
      list.append(row);
    }
  }

  // Each file is independently readable. Keep the active document and
  // correction in every part so reopening never changes what is in the form.
  const workspacePart = byId("workspace-part");
  const draftLimit = 32;

  function workspaceParts(copy) {
    const fixed = copy.drafts.filter(draft => draft.document === copy.active);
    const others = copy.drafts.filter(draft => draft.document !== copy.active);
    return { fixed, others, size: draftLimit - fixed.length };
  }

  function selectedWorkspace(copy) {
    if (copy.drafts.length <= draftLimit) return copy;
    const { fixed, others, size } = workspaceParts(copy);
    const start = (Number(workspacePart.value) - 1) * size;
    if (start < 0 || start >= others.length) return null;
    return { ...copy, drafts: [...fixed, ...others.slice(start, start + size)] };
  }

  function refreshWorkspace() {
    hideWorkspaceJson();
    workspaceError.textContent = workspaceStatus.textContent = "";
    const all = pendingCopy();
    const copy = selectedWorkspace(all);
    describeWorkspace(copy || all, all.drafts.length);
    const unavailable = !copy || validatedWorkspace(copy) === null;
    workspaceShow.disabled = workspaceSave.disabled = unavailable;
  }

  workspacePart.addEventListener("change", refreshWorkspace);

  byId("workspace-open").addEventListener("click", () => {
    if (!validCode(number)) return;
    switchDocument();
    const copy = pendingCopy();
    const split = copy.drafts.length > draftLimit;
    byId("workspace-split").hidden = !split;
    workspacePart.replaceChildren();
    if (split) {
      const { others, size } = workspaceParts(copy);
      const count = Math.ceil(others.length / size);
      workspacePart.add(new Option("Выберите часть", ""));
      for (let i = 1; i <= count; i++) workspacePart.add(new Option("Часть " + i + " из " + count, String(i)));
    }
    workspaceSave.hidden = window.self !== window.top || !canDownloadJson();
    refreshWorkspace();
    const first = workspaceShow.disabled ? "workspace-close" : workspaceSave.hidden ? "workspace-show" : "workspace-save";
    openDialog(workspace, split ? "workspace-part" : first);
  });

  workspace.addEventListener("close", () => {
    if (workspace.open) return;
    hideWorkspaceJson();
    byId("workspace-list").replaceChildren();
  });

  workspaceShow.addEventListener("click", () => {
    if (!workspace.open) return;
    if (!workspaceText.hidden) return hideWorkspaceJson();
    const raw = validatedWorkspace(selectedWorkspace(pendingCopy()));
    if (raw === null) return;
    workspaceStatus.textContent = "";
    workspaceText.value = raw;
    workspaceText.hidden = false;
    workspaceShow.setAttribute("aria-expanded", "true");
    workspaceShow.textContent = "Скрыть JSON";
    workspaceText.focus();
    workspaceText.select();
  });

  workspaceSave.addEventListener("click", () => {
    if (!workspace.open || workspaceSave.hidden) return;
    const raw = validatedWorkspace(selectedWorkspace(pendingCopy()));
    if (raw === null) return;
    try {
      const suffix = workspacePart.value ? "-" + workspacePart.value + "-of-" + (workspacePart.length - 1) : "";
      downloadJson(raw, "rentgen-" + report.scenario.warehouse + "-workspace" + suffix + ".json");
      workspaceStatus.textContent = "Если загрузка не началась, выберите «Показать JSON» и скопируйте текст.";
    } catch {
      workspaceStatus.textContent = "Не удалось начать загрузку. Откройте JSON и скопируйте текст.";
    }
  });

  function exchangeMode(paste) {
    byId("export-mode").setAttribute("aria-pressed", String(!paste));
    byId("paste-mode").setAttribute("aria-pressed", String(paste));
    byId("export-panel").hidden = byId("copy").hidden = paste;
    byId("paste-panel").hidden = byId("paste-open").hidden = !paste;
    if (paste) byId("paste-json").focus();
    else byId("scenario-json").select();
  }

  function showExchange(paste) {
    byId("scenario-json").value = JSON.stringify(report.scenario);
    byId("copy-result").textContent = "";
    exchange.showModal();
    exchangeMode(paste);
  }

  byId("copy-open").addEventListener("click", () => showExchange(false));
  byId("export-mode").addEventListener("click", () => exchangeMode(false));
  byId("paste-mode").addEventListener("click", () => exchangeMode(true));
  byId("paste-json").addEventListener("input", () => { pasteResult.textContent = ""; });
  byId("paste-open").addEventListener("click", () => {
    pasteResult.textContent = "";
    importScenario(byId("paste-json").value);
  });
  byId("copy").addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(byId("scenario-json").value);
      byId("copy-result").textContent = "Сценарий скопирован.";
    } catch {
      byId("scenario-json").focus();
      byId("scenario-json").select();
      byId("copy-result").textContent = "Скопируйте выделенный текст вручную с помощью Ctrl+C или ⌘C.";
    }
  });

  const comparison = byId("comparison");
  function clearComparison() {
    comparison.textContent = "";
    delete comparison.dataset.matched;
  }
  byId("compare-open").addEventListener("click", () => {
    clearComparison();
    openDialog(byId("compare-dialog"), "bsl");
  });
  byId("bsl").addEventListener("input", clearComparison);
  byId("compare").addEventListener("click", () => {
    clearComparison();
    const raw = byId("bsl").value;
    if (raw.length > 1048576 || new TextEncoder().encode(raw).length > 1048576) {
      comparison.textContent = "Отчёт должен быть не больше 1 МиБ.";
      return;
    }
    const result = window.expenseCompare(report.scenario, raw);
    if (!result.ok) {
      comparison.textContent = "Проверьте формат отчёта JSON. " + result.error;
      return;
    }
    comparison.dataset.matched = result.matched;
    comparison.textContent = result.matched ? "Сценарий и результаты совпадают." :
      "Первое расхождение в " + result.path + ". Индексы начинаются с нуля.";
  });

  load(window.expenseRun(sample), true);
  if (report) document.body.classList.remove("starting");
})();
