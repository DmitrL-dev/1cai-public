'use strict';
// Measures the Companion adapter, on-disk run journal and actual pinned WASM.
// The control client returns a fixed saved revision and loses the check reply.
// No native backend, workspace, network, live source or infobase is used.
const assert=require('node:assert/strict');
const {createHash}=require('node:crypto');
const fs=require('node:fs/promises');
const path=require('node:path');
const os=require('node:os');
const {performance}=require('node:perf_hooks');
const {loadIndex}=require('../../integrations/vscode-rentgen/lib/rust-index.cjs');
const {createBslService}=require('../../integrations/vscode-rentgen/lib/bsl.cjs');
const project='00000000-0000-4000-8000-000000000001';
const receipt={project_id:project,draft_id:'00000000-0000-4000-8000-000000000002',
  revision:2,proposal_content_id:'a'.repeat(64),source_ref:{
    snapshot:{project_id:project,snapshot_id:'b'.repeat(64),manifest_hash:'b'.repeat(64)},
    layer_id:'base',relative_path:'CommonModules/Пример/Ext/Module.bsl',raw_sha256:'c'.repeat(64)}};

async function main(){
  const [, ,file,variant]=process.argv;
  assert.ok(file && ['legacy','journal'].includes(variant),'usage: benchmark_run_recovery.cjs WORKBENCH.wasm legacy|journal');
  const root=await fs.mkdtemp(path.join(os.tmpdir(),'rentgen-run-test-'));
  try{
    const wasm=await fs.readFile(file);
    await fs.writeFile(path.join(root,'workbench.wasm'),wasm);
    const pin=createHash('sha256').update(wasm).digest('hex');
    const rustIndex=await loadIndex(root,pin);
    assert.equal(!!rustIndex.operation,variant==='journal');
    const config={schema:1,project_id:project,core_version:'0.1.0.dev20',
      workbench_wasm_sha256:pin,python:'C:\\python.exe',registry:'C:\\test.sqlite3'};
    let attempts=0;
    const client={head:async()=>({}),proposal:async()=>({receipt,proposal:{content_id:receipt.proposal_content_id}}),
      async bslCheck(){attempts++;throw new Error('CLI_TIMEOUT');}};
    const open=()=>createBslService({root,config,client,rustIndex});
    const rows=[];
    for(let trial=0;trial<32;trial++){
      const start=performance.now(),first=open();
      const error=await first.start(receipt).then(()=>assert.fail('unexpected report'),e=>e);
      const end=performance.now();
      first.dispose();
      assert.match(error.message,/CLI_TIMEOUT/);
      const id=error.message.match(/[0-9a-f-]{36}/)[0];
      const before=performance.now(),second=open();
      const result=await second.inspect(id);
      const elapsed=performance.now()-before;
      second.dispose();
      assert.equal(attempts,trial+1);
      assert.equal(result.status,'incomplete');
      assert.equal(result.run_id,id);
      assert.deepEqual(result.receipt,receipt);
      assert.equal(result.report,undefined);
      if(variant==='journal'){
        assert.equal(result.recovery.state,'outcome_unknown');
        assert.equal(result.recovery.automatic_retry,false);
        assert.equal(result.recovery.dispatch_attempted,true);
        assert.equal(result.recovery.cancel_requested,false);
      } else assert.equal(result.recovery,undefined);
      rows.push({issue_ms:end-start,read_ms:elapsed});
    }
    console.log(JSON.stringify({node:process.version,variant,wasm_sha256:pin,attempts,rows}));
  } finally {await fs.rm(root,{recursive:true,force:true});}
}
main().catch(e=>{console.error(e);process.exitCode=1;});
