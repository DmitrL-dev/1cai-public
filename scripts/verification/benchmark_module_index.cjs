'use strict';
// Run from the checkout with Node. Timings exclude Core IO, digest verification,
// and rendering. Both paths navigate the same already verified module texts.
const {createHash} = require('node:crypto');
const assert = require('node:assert/strict');
const {performance} = require('node:perf_hooks');
const {ModuleIndex} = require('../../integrations/vscode-rentgen/lib/module-index.cjs');

function moduleAt(i, edit) {
  const key = i === 0 && edit ? 'Changed' : 'Probe';
  const text = '// verified source\r\n'.repeat(1000 + (i === 0 && edit ? 1 : 0)) +
    'Procedure ' + key + '() Export\r\nEndProcedure\r\n';
  const ref = {snapshot:{project_id:'fixture'},layer_id:i%2 ? 'addon':'base',
    relative_path:'Documents/Order' + Math.floor(i/2) + '/Forms/Main/Ext/Form/Module.bsl',
    raw_sha256:createHash('sha256').update(text).digest('hex')};
  return {ref, text, key};
}
const modules = Array.from({length:48}, (_,i) => moduleAt(i,false));
const changed = [moduleAt(0,true), ...modules.slice(1)];
const incremental = new ModuleIndex();
const times = {full:[], incremental:[]};
function run(index, inputs) {return inputs.map(m => index.locate(m.ref, m.text, m.key));}
run(incremental,modules);
for (let iteration = 0; iteration < 33; iteration++) {
  const inputs = iteration % 2 ? modules : changed;
  const order = iteration % 2 ? ['full','incremental'] : ['incremental','full'];
  const results = {};
  for (const mode of order) {
    const start = performance.now();
    results[mode] = run(mode === 'full' ? new ModuleIndex() : incremental, inputs);
    const elapsed = performance.now() - start;
    if (iteration) times[mode].push(elapsed);
  }
  assert.deepEqual(results.full, results.incremental);
  assert.equal(results.full[0], iteration % 2 ? 1000 : 1001);
}
function median(values) {
  const sorted = values.slice().sort((a,b) => a-b);
  return (sorted[15] + sorted[16]) / 2;
}
console.log(JSON.stringify({node:process.version, modules:modules.length, changed:1, samples_ms:times,
  median_ms:{full:median(times.full),incremental:median(times.incremental)}}, null, 2));
