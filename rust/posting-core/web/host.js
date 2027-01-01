(() => {
  "use strict";

  let api, encode, decode;
  try {
    const wasm = Uint8Array.from(atob("/*WASM*/"), c => c.charCodeAt(0));
    const module = new WebAssembly.Module(wasm);
    api = new WebAssembly.Instance(module, {}).exports;
    encode = new TextEncoder();
    decode = new TextDecoder("utf-8", {fatal: true});
    if (!Array.prototype.findLast || !HTMLDialogElement.prototype.showModal) return;
  } catch {
    // The static notice stays visible when the host cannot load this module.
    return;
  }

  function call(raw, observed, action) {
    if (typeof raw !== "string" || !raw.length || raw.length > 262144)
      return {ok: false, error: "INVALID_SCENARIO"};
    const scenario = encode.encode(raw);
    if (scenario.length > 262144) return {ok: false, error: "INVALID_SCENARIO"};
    if (action === 1 && (typeof observed !== "string" || observed.length > 1048576))
      return {ok: false, error: "INVALID_REPORT"};
    if (action === 10 && (typeof observed !== "string" || observed.length > 1048576))
      return {ok: false, error: "INVALID_COMPARISON"};
    if (action === 11 && (!Number.isInteger(observed) || observed < 0 || observed > 64))
      return {ok: false, error: "INVALID_RANGE"};
    if (action === 6 && (typeof observed !== "string" || observed.length > 65536))
      return {ok: false, error: "INVALID_RECEIPT"};
    if (action === 7 && (typeof observed !== "string" || observed.length > 16384))
      return {ok: false, error: "INVALID_CORRECTION"};
    if (action === 8 && (typeof observed !== "string" || observed.length > 16384))
      return {ok: false, error: "INVALID_QUERY"};
    if (action === 12 && (typeof observed !== "string" || observed.length > 16384))
      return {ok: false, error: "INVALID_TRIAL"};
    if (action === 13 && (typeof observed !== "string" || observed.length > 1048576))
      return {ok: false, error: "INVALID_TRIAL"};
    if ((action === 3 || action === 9 || action === 19 || action === 20) && (!Number.isInteger(observed) || observed < 1 || observed > 64))
      return {ok: false, error: "INVALID_STEP"};
    if (action === 4 && (!observed.every(n => Number.isInteger(n) && n >= 0 && n <= 64)
        || observed[0] > observed[1])) return {ok: false, error: "INVALID_RANGE"};
    if (action === 15 && (typeof observed !== "string" || observed.length > 262144))
      return {ok: false, error: "INVALID_SCENARIO"};
    let report = new Uint8Array();
    if ([1, 6, 7, 8, 10, 12, 13, 15, 16].includes(action))
      report = encode.encode(observed);
    if (action === 15 && report.length > 262144) return {ok: false, error: "INVALID_SCENARIO"};
    if (action === 7 && report.length > 16384) return {ok: false, error: "INVALID_CORRECTION"};
    if (action === 8 && report.length > 16384) return {ok: false, error: "INVALID_QUERY"};
    if (action === 12 && report.length > 16384) return {ok: false, error: "INVALID_TRIAL"};
    if (action === 13 && report.length > 1048576) return {ok: false, error: "INVALID_TRIAL"};
    if (action === 6 && report.length > 65536) return {ok: false, error: "INVALID_RECEIPT"};
    if (action === 10 && report.length > 1048576) return {ok: false, error: "INVALID_COMPARISON"};
    if (action === 3 || action === 9 || action === 11 || action === 19 || action === 20) report = Uint8Array.of(observed);
    if (action === 4) report = Uint8Array.from(observed);
    if (report.length > 1048576) return {ok: false, error: "INVALID_REPORT"};
    const size = scenario.length + report.length;
    const ptr = api.expense_input(size);
    if (!ptr) return {ok: false, error: "INVALID_SCENARIO"};
    const input = new Uint8Array(api.memory.buffer, ptr, size);
    input.set(scenario);
    input.set(report, scenario.length);
    const len = api.expense_execute(action, scenario.length);
    // Rust can grow linear memory while replaying. Always acquire a new view.
    const output = new Uint8Array(api.memory.buffer, api.expense_output(), len);
    return JSON.parse(decode.decode(output));
  }

  window.expenseRunText = raw => call(raw, null, 0);
  window.expenseWorkspace = raw => call(raw, null, 14);
  window.expenseAdvanceWorkspace = (raw, history) => call(raw, history, 15);
  window.expenseRun = scenario => call(JSON.stringify(scenario), null, 0);
  window.expenseInspect = scenario => call(JSON.stringify(scenario), null, 2);
  window.expenseDebug = (scenario, step) => call(JSON.stringify(scenario), step, 3);
  window.expenseDebugMatches = (scenario, step, line, condition) => {
    if (!Number.isInteger(step) || step < 1 || step > 64)
      return {ok: false, error: "INVALID_STEP"};
    if (!Number.isSafeInteger(line) || line < 1 || typeof condition !== "string" || condition.length > 256)
      return {ok: false, error: "INVALID_CONDITION"};
    return call(JSON.stringify(scenario), JSON.stringify({step, line, condition}), 16);
  };
  window.expenseRegister = (scenario, after, through) => call(JSON.stringify(scenario), [after, through], 4);
  window.expensePrintForm = (scenario, step) => call(JSON.stringify(scenario), step, 9);
  window.expenseQuery = (scenario, raw) => call(JSON.stringify(scenario), raw, 8);
  window.expenseImpact = (scenario, after) => call(JSON.stringify(scenario), after, 11);
  window.expenseTrial = (scenario, change) => call(JSON.stringify(scenario), JSON.stringify(change), 12);
  window.expenseTrialCopy = (scenario, raw) => call(JSON.stringify(scenario), raw, 13);
  window.expenseStockRule = raw => call(raw, null, 17);
  window.expenseStockRegister = raw => call(raw, null, 18);
  window.expenseStockStep = (raw, step) => call(raw, step, 19);
  window.expenseStockPath = (raw, step) => call(raw, step, 20);
  window.expenseVerifyComparison = (scenario, raw) => call(JSON.stringify(scenario), raw, 10);
  window.expenseAttest = scenario => call(JSON.stringify(scenario), null, 5);
  window.expenseVerifyReceipt = (scenario, raw) => call(JSON.stringify(scenario), raw, 6);
  window.expenseCorrect = (raw, change) => call(raw, change, 7);
  window.expenseCompare = (scenario, observed) => typeof observed === "string"
    ? call(JSON.stringify(scenario), observed, 1)
    : {ok: false, error: "INVALID_REPORT"};
})();
