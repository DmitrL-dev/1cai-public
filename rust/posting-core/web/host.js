(() => {
  "use strict";

  const wasm = Uint8Array.from(atob("/*WASM*/"), c => c.charCodeAt(0));
  const module = new WebAssembly.Module(wasm);
  const api = new WebAssembly.Instance(module, {}).exports;
  const encode = new TextEncoder();
  const decode = new TextDecoder("utf-8", {fatal: true});

  function call(raw, observed) {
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
    const len = api.expense_execute(Number(compare), scenario.length);
    // Rust can grow linear memory while replaying. Always acquire a new view.
    const output = new Uint8Array(api.memory.buffer, api.expense_output(), len);
    return JSON.parse(decode.decode(output));
  }

  window.expenseRunText = raw => call(raw, null);
  window.expenseRun = scenario => call(JSON.stringify(scenario), null);
  window.expenseCompare = (scenario, observed) => typeof observed === "string"
    ? call(JSON.stringify(scenario), observed)
    : {ok: false, error: "INVALID_REPORT"};
})();
