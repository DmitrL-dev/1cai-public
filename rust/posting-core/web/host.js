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

  function call(raw, observed, inspect = false) {
    if (typeof raw !== "string" || !raw.length || raw.length > 262144)
      return {ok: false, error: "INVALID_SCENARIO"};
    const scenario = encode.encode(raw);
    if (scenario.length > 262144) return {ok: false, error: "INVALID_SCENARIO"};
    const compare = observed !== null;
    if (compare && (typeof observed !== "string" || observed.length > 1048576))
      return {ok: false, error: "INVALID_REPORT"};
    const report = compare ? encode.encode(observed) : new Uint8Array();
    if (report.length > 1048576) return {ok: false, error: "INVALID_REPORT"};
    const size = scenario.length + report.length;
    const ptr = api.expense_input(size);
    if (!ptr) return {ok: false, error: "INVALID_SCENARIO"};
    const input = new Uint8Array(api.memory.buffer, ptr, size);
    input.set(scenario);
    input.set(report, scenario.length);
    const len = api.expense_execute(inspect ? 2 : Number(compare), scenario.length);
    // Rust can grow linear memory while replaying. Always acquire a new view.
    const output = new Uint8Array(api.memory.buffer, api.expense_output(), len);
    return JSON.parse(decode.decode(output));
  }

  window.expenseRunText = raw => call(raw, null);
  window.expenseRun = scenario => call(JSON.stringify(scenario), null);
  window.expenseInspect = scenario => call(JSON.stringify(scenario), null, true);
  window.expenseCompare = (scenario, observed) => typeof observed === "string"
    ? call(JSON.stringify(scenario), observed)
    : {ok: false, error: "INVALID_REPORT"};
})();
