'use strict';
// Only transport. The Core adapter verifies the selected source on every open.
// No workspace-controlled path, host imports, filesystem or WASI in the engine.
const fs = require('node:fs/promises');
const path = require('node:path');
const {createHash} = require('node:crypto');

async function loadIndex(root, expected) {
  const file = await fs.open(path.join(root, 'workbench.wasm'), 'r');
  let bytes;
  try {
    const stat = await file.stat();
    if (!stat.isFile() || stat.size > 4 * 1024 * 1024) throw new Error('INVALID_WORKBENCH_RUNTIME');
    bytes = Buffer.alloc(stat.size + 1);
    const read = await file.read(bytes, 0, bytes.length, 0);
    if (read.bytesRead !== stat.size) throw new Error('INVALID_WORKBENCH_RUNTIME');
    bytes = bytes.subarray(0, stat.size);
  } finally { await file.close(); }
  if (createHash('sha256').update(bytes).digest('hex') !== expected) throw new Error('WORKBENCH_HASH_MISMATCH');
  const module = await WebAssembly.compile(bytes);
  if (WebAssembly.Module.imports(module).length) throw new Error('INVALID_WORKBENCH_RUNTIME');
  let wasm, replies, scans = 0, hits = 0;
  function clear() {
    replies = new WeakMap();
    wasm = new WebAssembly.Instance(module).exports;
    if (!(wasm.memory instanceof WebAssembly.Memory) ||
        !['reserve','run','result_ptr'].every(k => typeof wasm[k] === 'function')) throw new Error('INVALID_WORKBENCH_RUNTIME');
  }
  clear();
  function send(meta, text) {
    const size = meta.length + (text === undefined ? 0 : 1 + Buffer.byteLength(text));
    const ptr = wasm.reserve(size);
    if (!ptr) throw new Error('MODULE_INDEX_LIMIT');
    const dst = Buffer.from(wasm.memory.buffer, ptr, size);
    dst.set(meta);
    if (text !== undefined) {
      dst[meta.length] = 0;
      dst.write(text, meta.length + 1);
    }
    const len = wasm.run(meta.length);
    if (len > 256) throw new Error('INVALID_WORKBENCH_REPLY');
    return JSON.parse(Buffer.from(wasm.memory.buffer, wasm.result_ptr(), len).toString());
  }
  return Object.freeze({
    clear,
    resetHandles() { replies = new WeakMap(); },
    stats: () => ({scans, hits}),
    locate(ref, text, handler, binding) {
      // Only reuse an immutable Rust answer for the same live tree handle.
      // New handles always pass through the Rust snapshot and digest checks.
      const last = replies.get(ref);
      if (last && last.binding === binding && last.handler === handler) {
        hits++;
        return last.line;
      }
      const meta = Buffer.from(JSON.stringify({...binding, module:ref, handler}));
      let result = send(meta);
      if (result.error === 'NEED_SOURCE') result = send(meta, text);
      if (result.error) throw new Error(result.error);
      if (!Number.isSafeInteger(result.line) || result.line < 0 || typeof result.scanned !== 'boolean')
        throw new Error('INVALID_WORKBENCH_REPLY');
      if (result.scanned) scans++; else hits++;
      if (Object.isFrozen(ref) && Object.isFrozen(ref.snapshot) && Object.isFrozen(binding) &&
          Object.isFrozen(binding.events) && Object.isFrozen(binding.owner) && Object.isFrozen(binding.form) &&
          Object.isFrozen(binding.owner.snapshot) && Object.isFrozen(binding.form.snapshot)) {
        replies.set(ref, {binding, handler, line:result.line});
      }
      return result.line;
    },
  });
}
module.exports = {loadIndex};
