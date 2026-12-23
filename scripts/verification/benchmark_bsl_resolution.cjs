'use strict';
// Drive the real Rust/WASM adapter with block_preview conflict-fixture.
// Run each process on the same synthetic input, alternating the two builds.
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs/promises');
const path = require('node:path');
const sha = bytes=>createHash('sha256').update(bytes).digest('hex');

async function measure() {
  const [root,fixture,mode] = process.argv.slice(2);
  assert.ok(['conflict','resolve'].includes(mode));
  const dir = path.resolve(root);
  const {loadIndex} = require(path.join(dir,'lib/rust-index.cjs'));
  const wasm = sha(await fs.readFile(path.join(dir,'workbench.wasm')));
  const runtime = await loadIndex(dir,wasm);
  const read = key=>fs.readFile(path.join(fixture,key),'utf8');
  const {sizes,...binding} = JSON.parse(await read('header.json'));
  const decisions = JSON.parse(await read('decisions.json'));
  const texts = await Promise.all(['base','current','upstream'].map(read));
  const expected = await read('expected');
  assert.deepEqual(texts.map(t=>Buffer.byteLength(t)),sizes);
  const conflict = ()=>runtime.previewBslUpdate(binding,...texts);
  const first = conflict();
  assert.equal(first.plan.plan_id,decisions.conflict_plan_id);
  assert.equal(first.plan.status,'conflict');
  assert.equal(first.plan.conflicts.length,1);
  assert.equal(first.plan.conflicts[0].name,'Остаток17');
  assert.equal(first.candidate,undefined);
  const run = mode==='conflict' ? conflict : ()=>runtime.resolveBslUpdate(binding,...texts,decisions);
  const ref = run();
  assert.equal(ref.plan.blocks,1024);
  assert.equal(ref.plan.write_allowed,false);
  assert.equal(ref.plan.live_verified,false);
  assert.equal(ref.plan.ancestry_verified,false);
  if (mode==='resolve') {
    assert.deepEqual(ref.plan.resolution,decisions);
    assert.deepEqual(ref.plan.expected_diff,{current:[1],upstream:[0]});
    assert.equal(ref.plan.changes[1].name,'Остаток981');
    assert.equal(ref.candidate,expected);
    assert.equal(ref.plan.candidate_sha256,sha(expected));
  }
  for (let i=0; i<8; i++) assert.deepEqual(run(),ref);
  const iterations=24;
  const start=process.hrtime.bigint();
  for (let i=0; i<iterations; i++) {
    const result=run();
    assert.equal(result.plan.plan_id,ref.plan.plan_id);
    assert.equal(result.candidate,ref.candidate);
  }
  const ms=Number(process.hrtime.bigint()-start)/1e6/iterations;
  assert.deepEqual(run(),ref);
  console.log(JSON.stringify({mode,node:process.version,wasm,iterations,ms,
    plan_id:ref.plan.plan_id,conflict_plan_id:first.plan.plan_id,sha256:ref.plan.candidate_sha256,
    max_rss_kib:process.resourceUsage().maxRSS}));
}

measure().catch(error=>{console.error(error);process.exitCode=1;});
