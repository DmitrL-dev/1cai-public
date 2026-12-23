'use strict';
// Node drives the actual Companion adapter. Use a separate process for each
// half-pair. The directory holds lib/, workbench.wasm and the v1 observations.
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs/promises');
const path = require('node:path');
const fixture = require('../../rust/workbench-runtime/tests/fixtures/revision-bound-draft.json');
const sha = bytes => createHash('sha256').update(bytes).digest('hex');

async function measure() {
  const dir = path.resolve(process.argv[2]);
  const variant = process.argv[3];
  assert.ok(['before','after'].includes(variant));
  const {loadIndex} = require(path.join(dir,'lib/rust-index.cjs'));
  const bytes = await fs.readFile(path.join(dir,'workbench.wasm'));
  const data = await fs.readFile(path.join(dir,'workbench-observations.json'));
  assert.deepEqual(JSON.parse(data),require('../../rust/workbench-runtime/tests/fixtures/revision-observations.json'));
  const runtime = await loadIndex(dir,sha(bytes),sha(data));
  const {draft,proposal_content_id,snapshot_input_id,...base} = fixture.selection;
  if (variant === 'after') base.snapshot_input_id = snapshot_input_id;
  const saved = {...base,draft};
  if (variant === 'after') saved.proposal_content_id = proposal_content_id;
  const cases = [base,saved,{...saved,draft:{...draft,revision:3,operation_id:'66666666-6666-4666-8666-666666666666'}}];
  const run = () => cases.map(selection => runtime.compareRevision(selection));
  const results = run();
  const legacy = variant === 'before';
  assert.deepEqual(results.map(r => r.receipts_match),[true,legacy,legacy]);
  assert.ok(results.every(r => r.live_verified === false && r.saved_sha256 === draft.sha256));
  if (!legacy) {
    assert.equal(results[0].module_input_id,snapshot_input_id);
    assert.equal(results[1].module_input_id,fixture.observations.artifact.module_input_id);
    assert.equal(new Set(results.map(r => r.module_input_id)).size,3);
    for (const r of results.slice(1)) assert.ok(r.reasons.includes('draft_binding_missing'));
  }
  for (let i = 0; i < 500; i++) run();
  const iterations = 4000, start = process.hrtime.bigint();
  for (let i = 0; i < iterations; i++) {
    assert.ok(run().every(r => r.live_verified === false));
  }
  const micros = Number(process.hrtime.bigint()-start)/1000/iterations/cases.length;
  assert.deepEqual(run(),results);
  console.log(JSON.stringify({variant,node:process.version,wasm:sha(bytes),observations:sha(data),
    comparisons:iterations*cases.length,micros,max_rss_kib:process.resourceUsage().maxRSS}));
}

measure().catch(error => {console.error(error); process.exitCode = 1;});
