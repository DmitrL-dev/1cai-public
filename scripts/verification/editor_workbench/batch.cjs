'use strict';
// Runs only in an installed Windows Extension Host. Time the installed client's
// transport and validation. Replay the same arguments outside this Host for
// Windows Job memory accounting. There is no process observer in the timer.
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs/promises');
const path = require('node:path');

const sha = value => createHash('sha256').update(value).digest('hex');
const caller = 'base/CommonModules/Caller/Ext/Module.bsl';
const callee = 'base/CommonModules/Callee/Ext/Module.bsl';

function inputs(snapshot) {
  const refs = [], texts = [];
  for (let i = 31; i >= 0; i--) {
    const number = String(i * 32).padStart(4, '0');
    const text = '<text>' + number + 'x'.repeat(8188) + '</text>';
    texts.push(text);
    refs.push({snapshot, layer_id:'base', relative_path:'Templates/T' + number + '.xml', raw_sha256:sha(text)});
  }
  return {refs, texts};
}

async function measure(client, calls, refs, texts, trial, kind) {
  const requests = [];
  const width = kind === 'split' ? 8 : 32;
  for (let i = 0; i < refs.length; i += width) {
    const selection = refs.slice(i, i + width);
    const before = calls.length;
    const start = process.hrtime.bigint();
    const result = await client.sourceBatch(selection);
    const ns = Number(process.hrtime.bigint() - start);
    assert.ok(Number.isSafeInteger(ns) && ns > 0);
    assert.equal(calls.length, before + 1);
    assert.deepEqual(result, texts.slice(i, i + width));
    assert.ok(Object.isFrozen(result));
    const argv = calls.at(-1);
    assert.equal(argv[4], 'source-batch');
    requests.push({ns, arguments_sha256:sha(JSON.stringify(argv))});
  }
  return {trial, kind, requests};
}

exports.observe = async (vscode, extension, home, config, checkpoint) => {
  assert.equal(process.platform, 'win32');
  assert.ok(vscode.workspace.isTrusted && extension.isActive);
  const folder = path.join(home, 'batch-inventory');
  const {head, profile, caller_sha256, callee_sha256} =
    JSON.parse(await fs.readFile(path.join(folder, 'inputs.json'), 'utf8'));
  const pin = head.snapshot;
  assert.notEqual(profile.project_id, config.project_id);
  assert.equal(profile.python, config.python);
  assert.equal(profile.semantic.module, config.semantic.module);
  assert.equal(profile.semantic.sha256, config.semantic.sha256);
  assert.equal(profile.registry, path.join(folder, 'registry.sqlite3'));
  assert.equal(profile.semantic.cache, path.join(folder, 'cache'));
  const {createClient} = require(path.join(extension.extensionPath, 'lib', 'core.cjs'));
  const {createRunner} = require(path.join(extension.extensionPath, 'lib', 'process.cjs'));
  const runner = createRunner();
  const calls = [];
  const client = createClient(profile, {
    trusted:() => vscode.workspace.isTrusted,
    execute(executable, args) {
      calls.push([executable, ...args]);
      return runner.execute(executable, args);
    }
  });
  const {refs, texts} = inputs(pin);
  const rejections = [];
  const listener = client.onDidRejectProject((op, code) => rejections.push([op, code]));
  async function warm() {
    const result = await client.semantic(pin, 'references', {name:'Target', path:callee});
    assert.deepEqual([result.scanned, result.reused, result.rows.length], [0, 2, 1]);
    const row = result.rows[0];
    assert.deepEqual([row.path, row.line, row.sha256, row.binding.sha256],
      [caller, 2, caller_sha256, callee_sha256]);
  }
  try {
    assert.ok(client.sourceBatchAvailable);
    assert.deepEqual(await client.head(), head);
    await warm();
    const samples = [];
    checkpoint('restart.batch-time');
    for (let trial = 1; trial <= 6; trial++) {
      for (const kind of (trial % 2 ? ['split','single'] : ['single','split'])) {
        samples.push(await measure(client, calls, refs, texts, trial, kind));
      }
    }
    checkpoint('restart.batch-check');
    assert.equal(calls.length, 32); // head, warm lookup and 30 batch processes
    assert.deepEqual(rejections, []);
    const bad = [...refs.slice(0, -1), {...refs.at(-1), raw_sha256:'0'.repeat(64)}];
    await assert.rejects(client.sourceBatch(bad), {message:'SOURCE_REF_MISMATCH'});
    assert.deepEqual(rejections, [['source-batch', 'SOURCE_REF_MISMATCH']]);
    assert.deepEqual(await client.sourceBatch(refs), texts);
    await warm();
    assert.deepEqual(await client.head(), head);
    assert.equal(calls.length, 36);
    const report = {schema:1, pid:process.pid, snapshot:pin.snapshot_id,
      payload_sha256:sha(texts.join('')), stale_last:true, recovered:true, warm_reads:2, samples};
    await fs.writeFile(path.join(folder, 'observed.json'), JSON.stringify(report), {flag:'wx'});
  } finally {
    listener.dispose();
    client.dispose();
    runner.dispose();
  }
};
