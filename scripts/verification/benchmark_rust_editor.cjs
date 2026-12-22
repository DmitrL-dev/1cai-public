'use strict';
// Run against an explicit local build. Compare the same verified handler queries,
// excluding compilation, Core IO, rendering and initial profile verification.
const {createHash} = require('node:crypto');
const {performance} = require('node:perf_hooks');
const {tmpdir} = require('node:os');
const fs = require('node:fs/promises');
const path = require('node:path');
const assert = require('node:assert/strict');
const {ModuleIndex} = require('../../integrations/vscode-rentgen/lib/module-index.cjs');
const {loadIndex} = require('../../integrations/vscode-rentgen/lib/rust-index.cjs');
const sha = text => createHash('sha256').update(text).digest('hex');
function sample(i) {
  const snapshot = Object.freeze({project_id:'fixture', snapshot_id:sha('snapshot'), manifest_hash:sha('snapshot')});
  const ref = (relative_path,text) => Object.freeze({snapshot,layer_id:i%2?'addon':'base',relative_path,raw_sha256:sha(text)});
  const owner = 'Documents/Order'+Math.floor(i/2);
  const form = owner+'/Forms/Main/Ext/Form';
  const text = '\ufeff'+'// verified source\r\n'.repeat(1000)+'Procedure Probe() Export\r\nEndProcedure\r\n';
  const binding = Object.freeze({owner:ref(owner+'.xml','descriptor'),form:ref(form+'.xml','event'),events:Object.freeze(['Probe'])});
  return [ref(form+'/Module.bsl',text),text,'Probe',binding];
}
async function main() {
  const dir = await fs.mkdtemp(path.join(tmpdir(),'workbench-test-'));
  try {
    const file = path.join(dir,'workbench.wasm');
    await fs.copyFile(process.argv[2], file);
    await assert.rejects(loadIndex(dir,'0'.repeat(64)), /WORKBENCH_HASH_MISMATCH/);
    const runtime = await loadIndex(dir,sha(await fs.readFile(file)));
    const batch = Array.from({length:48},(_,i)=>sample(i));
    const [ref,text,handler,binding] = batch[0];
    assert.throws(()=>runtime.locate(ref,text+'!',handler,binding),/CONTENT_HASH_MISMATCH/);
    assert.throws(()=>runtime.locate(ref,text,handler,{...binding,events:[]}),/INVALID_FORM_BINDING/);
    assert.equal(runtime.locate(ref,text,handler,binding),1000);
    assert.equal(runtime.locate(ref,text,handler,binding),1000);
    assert.deepEqual(runtime.stats(),{scans:1,hits:1});
    assert.throws(()=>runtime.locate(ref,text,'Other',binding),/INVALID_FORM_BINDING/);
    assert.throws(()=>runtime.locate(ref,text,handler,{...binding,events:[]}),/INVALID_FORM_BINDING/);
    assert.equal(runtime.locate(...sample(0)),1000);
    assert.deepEqual(runtime.stats(),{scans:1,hits:2});
    const timings = {js_full:[],js_cached:[],rust_full:[],rust_cached:[]};
    const engines = {js:new ModuleIndex(),rust:runtime};
    for (let i=0;i<33;i++) {
      for (const name of i%2?['js','rust']:['rust','js']) {
        const engine = engines[name];
        engine.clear();
        for (const mode of ['full','cached']) {
          const start = performance.now();
          const lines = batch.map(args=>engine.locate(...args));
          if (i) timings[name+'_'+mode].push(performance.now()-start);
          assert.deepEqual(lines, Array(48).fill(1000));
        }
      }
    }
    assert.deepEqual(runtime.stats(),{scans:1+48*33,hits:2+48*33});
    const medians = {};
    for (const [key,values] of Object.entries(timings)) {
      const sorted = [...values].sort((a,b)=>a-b);
      medians[key] = (sorted[15]+sorted[16])/2;
    }
    console.log(JSON.stringify({node:process.version, modules:48,median_ms:medians,samples_ms:timings},null,2));
  } finally { await fs.rm(dir,{recursive:true}); }
}
main().catch(error=>{console.error(error);process.exitCode=1;});
