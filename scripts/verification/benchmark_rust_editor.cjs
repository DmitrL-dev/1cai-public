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
const {sourceText} = require('../../integrations/vscode-rentgen/lib/core.cjs');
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
    const verified = batch.map(([ref,text,handler,binding]) => {
      const bytes=Buffer.from(text);
      const value = {ref, data:bytes.toString('base64'), raw_sha256:ref.raw_sha256,
        encoding:'base64', size_bytes:bytes.length};
      return [ref,value,handler,binding];
    });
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
    const envelope = verified[0][1];
    let expired;
    sourceText(envelope,ref,t=>{expired=t;});
    assert.throws(()=>runtime.locate(ref,expired,handler,binding),/INVALID_SOURCE_TRANSFER/);
    assert.throws(()=>runtime.locate(ref,{bytes:Buffer.from(text)},handler,binding),/INVALID_SOURCE_TRANSFER/);
    const mutable = {...ref,snapshot:{...ref.snapshot}};
    sourceText(envelope,mutable,t=>{
      mutable.snapshot.project_id = 'changed';
      assert.throws(()=>runtime.locate(mutable,t,handler,binding),/SOURCE_REF_MISMATCH/);
    });
    sourceText(envelope,ref,t=>{
      assert.throws(()=>runtime.locate(batch[1][0],t,handler,batch[1][3]),/SOURCE_REF_MISMATCH/);
      assert.throws(()=>runtime.locate(ref,t,handler,binding),/INVALID_SOURCE_TRANSFER/);
    });
    assert.throws(()=>sourceText({...envelope,data:Buffer.alloc(envelope.size_bytes).toString('base64')},
      ref,()=>assert.fail('unverified bytes exposed')),/CONTENT_HASH_MISMATCH/);
    // legacy = old string ABI, verified = installed byte transport. Compare both
    // projections after decoding AND with the same real source-read envelope.
    const timings = {js_full:[],js_cached:[],rust_full:[],rust_cached:[],
      verified_full:[],verified_cached:[],js_decode:[],rust_decode:[],verified_decode:[]};
    const js = new ModuleIndex();
    for (let i=0;i<33;i++) {
      for (const name of i%2?['js','rust','verified']:['verified','rust','js']) {
        const engine = name === 'js' ? js : runtime;
        engine.clear();
        for (const mode of ['full','cached']) {
          // Drain real one-use transfers synchronously. Count just the lookup
          // between the same two clocks per module, independent of transport.
          let elapsed = 0;
          const lines = [];
          const total = performance.now();
          for (const [ref,value,handler,binding] of verified) {
            function locate(input) {
              const begin = performance.now();
              const line = engine.locate(ref,input,handler,binding);
              elapsed += performance.now()-begin;
              lines.push(line);
            }
            // createClient.source normalizes the request into a distinct
            // reference. Include the comparison with the original UI handle.
            const text = sourceText(value,{...ref},name === 'verified' ? locate : undefined);
            if (name !== 'verified') locate(text);
          }
          if (i && mode === 'full') timings[name+'_decode'].push(performance.now()-total);
          if (i) timings[name+'_'+mode].push(elapsed);
          assert.deepEqual(lines,Array(48).fill(1000));
        }
      }
    }
    assert.deepEqual(runtime.stats(),{scans:1+48*66,hits:2+48*66});
    // Exercise every possible vector boundary with quotes, a line comment
    // and a false declaration in a multiline string. Include a lone CR.
    for (const eol of ['\r\n','\r','\n']) {
      for (let padding=0;padding<16;padding++) {
        const source = [' '.repeat(padding)+'// "',
          'X = "literal ""', 'Procedure Probe()', '|"',
          'Асинх Процедура Probe(Знач Дата = \'20270101\')', 'КонецПроцедуры'].join(eol);
        const bytes = Buffer.from(source);
        const module = Object.freeze({...ref,raw_sha256:sha(bytes)});
        const value = {...envelope, ref:module, data:bytes.toString('base64'),
          size_bytes:bytes.length, raw_sha256:module.raw_sha256};
        runtime.clear();
        sourceText(value,module,t=>assert.equal(runtime.locate(module,t,handler,binding),4));
      }
    }
    if (runtime.edtHandlers) {
      const xml = '<form:Form xmlns:form="http://g5.1c.ru/v8/dt/form"><items><name>Product</name>' +
        '<handlers><event>OnChange</event><name>Probe</name></handlers></items></form:Form>';
      const owner = Object.freeze({...ref,relative_path:'Catalogs/Items/Items.mdo'});
      const dir = 'Catalogs/Items/Forms/Item/';
      const form = Object.freeze({...ref,relative_path:dir+'Form.form',raw_sha256:sha(xml)});
      const module = Object.freeze({...ref,relative_path:dir+'Module.bsl'});
      const value = {...envelope,ref:form,data:Buffer.from(xml).toString('base64'),
        raw_sha256:form.raw_sha256,size_bytes:Buffer.byteLength(xml)};
      sourceText(value,form,t=>{
        const {events,truncated} = runtime.edtHandlers(owner,form,module,t);
        assert.deepEqual(events,['Probe']);
        assert.equal(truncated,false);
        assert.throws(()=>runtime.edtHandlers(owner,form,module,t),/INVALID_SOURCE_TRANSFER/);
        assert.equal(runtime.locate(module,text,'Probe',{owner,form,events}),1000);
      });
    }
    const medians = {};
    for (const [key,values] of Object.entries(timings)) {
      const sorted = [...values].sort((a,b)=>a-b);
      medians[key] = (sorted[15]+sorted[16])/2;
    }
    console.log(JSON.stringify({node:process.version, modules:48,median_ms:medians,samples_ms:timings},null,2));
  } finally { await fs.rm(dir,{recursive:true}); }
}
main().catch(error=>{console.error(error);process.exitCode=1;});
