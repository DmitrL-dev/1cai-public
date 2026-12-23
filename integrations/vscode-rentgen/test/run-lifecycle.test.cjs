'use strict';
const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
const path=require('node:path');
const os=require('node:os');
const {createHash,randomUUID}=require('node:crypto');
const {loadIndex}=require('../lib/rust-index.cjs');
const {createBslService}=require('../lib/bsl.cjs');
const {createPlatformService}=require('../lib/platform.cjs');
const {createTestService}=require('../lib/testing.cjs');
const {interruptionMessage}=require('../lib/run-lifecycle.cjs');
const wasm=process.env.RENTGEN_TEST_WORKBENCH_WASM;
const sha=bytes=>createHash('sha256').update(bytes).digest('hex');
const project='00000000-0000-4000-8000-000000000001';
const receipt={project_id:project,draft_id:'00000000-0000-4000-8000-000000000002',
  revision:3,proposal_content_id:'b'.repeat(64),source_ref:{
    snapshot:{project_id:project,snapshot_id:'a'.repeat(64),manifest_hash:'a'.repeat(64)},
    layer_id:'base',relative_path:'Module.bsl',raw_sha256:'c'.repeat(64)}};
const profile={profile_id:'e'.repeat(64),name:'Isolated',enabled:true,
  modules:[{name:'Tests',sha256:'f'.repeat(64),tests:['One']}]};
const kinds={
  bsl:{factory:createBslService,dir:'bsl-runs',call:'bslCheck'},
  tests:{factory:createTestService,dir:'test-runs',call:'testCheck'},
  platform:{factory:createPlatformService,dir:'platform-runs',call:'platformCheck'}
};

async function setup(t,kind,selected=receipt){
  const root=await fs.mkdtemp(path.join(os.tmpdir(),'rentgen-operations-'));
  t.after(()=>fs.rm(root,{recursive:true,force:true}));
  const {factory,dir,call}=kinds[kind];
  const bytes=await fs.readFile(wasm);
  const pin=sha(bytes);
  await fs.writeFile(path.join(root,'workbench.wasm'),bytes);
  const config={schema:1,core_version:'0.1.0.dev20',project_id:project,python:'C:\\python.exe',
    registry:'C:\\local\\registry.sqlite3',workbench_wasm_sha256:pin};
  if(selected!==receipt) config.semantic={module:'C:\\kit\\_rentgen_semantic.pyd',sha256:'e'.repeat(64),
    cache:'C:\\state\\index',module_identity:true,compile_save:true};
  const exe=path.join(root,'1cv8.exe');
  await fs.writeFile(exe,'inert bytes for the path and digest check');
  const argument=kind==='tests'?profile.profile_id:exe;
  const stats={calls:0,stops:0,authorized:true,interrupt:false};
  const missing=async()=>{throw new Error('PLATFORM_RUN_NOT_FOUND');};
  const client={head:async()=>({}),testProfiles:async()=>[profile],
    proposal:async()=>({receipt:selected,proposal:{content_id:selected.proposal_content_id}}),
    testResult:missing,platformResult:missing,
    [call]:async()=>{stats.calls++;if(stats.interrupt) service.cancel();throw new Error('CLI_TIMEOUT');}};
  const fresh=async()=>factory({root,config,client,rustIndex:await loadIndex(root,pin),
    trusted:()=>stats.authorized,cancel:()=>{stats.stops++;}});
  const service=await fresh();
  async function start(mode){
    stats.interrupt=mode==='during';
    const open=fs.open;
    if(mode==='before'){
      // Raise the normal cancellation event while the intent is being written.
      fs.open=async (target,flags,...rest)=>{
        const file=await open(target,flags,...rest);
        if(flags==='wx' && path.basename(target).startsWith('request.json')) service.cancel();
        return file;
      };
    }
    try{await assert.rejects(service.start(selected,argument),mode==='before'?/_CANCELLED.*[a-f0-9-]{36}/:/CLI_TIMEOUT.*[a-f0-9-]{36}/);}
    finally{fs.open=open;}
    const intent=(await service.list())[0];
    const run=path.join(root,dir,intent.id);
    return {intent,run,id:intent.id};
  }
  return {stats,client,fresh,start};
}

for(const kind of Object.keys(kinds)) {
  for(const mode of ['before','during','lost']) {
    test(kind+': '+mode+' retains the interruption across a new WASM instance without retry',
      {skip:!wasm},async t=>{
        const {stats,client,fresh,start}=await setup(t,kind);
        const {run,id}=await start(mode);
        const text=await fs.readFile(path.join(run,'interruption.json'),'utf8');
        for(const hidden of ['CLI_TIMEOUT',receipt.draft_id,receipt.source_ref.relative_path,'1cv8.exe'])
          assert.ok(!text.includes(hidden));
        const reloaded=await fresh();
        const result=await reloaded.inspect(id);
        assert.equal(result.status,'incomplete');
        assert.deepEqual(result.recovery,{schema:1,state:mode==='before'?'canceled':'outcome_unknown',
          cancel_requested:mode!=='lost',dispatch_attempted:mode!=='before',automatic_retry:false,evidence:'local_unattested'});
        assert.match(interruptionMessage(result),mode==='before'?/до отправки/:mode==='during'?/Отмена запрошена/:/неизвестен/);
        assert.deepEqual(await reloaded.inspect(id),result);
        stats.authorized=false;
        await assert.rejects(reloaded.inspect(id),/TRUST_REQUIRED/);
        stats.authorized=true;
        client.proposal=async()=>{throw new Error('PROJECT_FORBIDDEN');};
        await assert.rejects(reloaded.inspect(id),/PROJECT_FORBIDDEN/);
        assert.equal(stats.calls,mode==='before'?0:1);
        assert.equal(stats.stops,mode==='lost'?0:1);
      });
  }
}
test('missing interruption never means canceled, malformed or rebound markers and request edits are refused',
  {skip:!wasm},async t=>{
    const {fresh,start,stats}=await setup(t,'bsl');
    const {run,id}=await start('during');
    const marker=path.join(run,'interruption.json'),file=path.join(run,'request.json');
    const raw=await fs.readFile(marker,'utf8'),request=await fs.readFile(file,'utf8');
    const service=await fresh();
    await fs.unlink(marker);
    const missing=await service.inspect(id);
    assert.equal(missing.recovery.state,'outcome_unknown');
    assert.equal(missing.recovery.cancel_requested,null);
    assert.equal(missing.recovery.dispatch_attempted,null);
    for(const corrupt of ['',raw.replace(id,randomUUID()),raw.replace('true','false'),'x'.repeat(1025)]){
      await fs.writeFile(marker,corrupt);
      await assert.rejects(service.inspect(id),/RUN_RECOVERY_/);
    }
    await fs.writeFile(marker,raw);
    const altered=JSON.parse(request);
    altered.created_at='2025-01-01T00:00:00.000Z';
    await fs.writeFile(file,JSON.stringify(altered));
    await assert.rejects(service.inspect(id),/RUN_RECOVERY_MISMATCH/);
    await fs.writeFile(file,request+'\n');
    await assert.rejects(service.inspect(id),/RUN_RECOVERY_INVALID/);
    assert.equal(stats.calls,1);
  });

test('the interruption binds the submitted bytes even if the pending request is replaced on disk',
  {skip:!wasm},async t=>{
    const {client,start,fresh}=await setup(t,'bsl');
    let original,file;
    client.bslCheck=async input=>{
      file=path.join(path.dirname(input.file),'request.json');
      original=await fs.readFile(file);
      const change=JSON.parse(original);
      change.created_at='2001-01-01T00:00:00.000Z';
      await fs.writeFile(file,JSON.stringify(change));
      throw new Error('CLI_TIMEOUT');
    };
    const {id}=await start('lost');
    const reader=await fresh();
    await assert.rejects(reader.inspect(id),/RUN_RECOVERY_MISMATCH/);
    await fs.writeFile(file,original);
    assert.equal((await reader.inspect(id)).recovery.state,'outcome_unknown');
    const read=client.proposal;
    client.proposal=async (...args)=>{
      const change=JSON.parse(original);
      change.created_at='2002-01-01T00:00:00.000Z';
      await fs.writeFile(file,JSON.stringify(change));
      return read(...args);
    };
    await assert.rejects(reader.inspect(id),/RUN_RECOVERY_INVALID/);
  });

test('WASM binds the original save before dispatch and after restart, even for repeated text',
  {skip:!wasm},async t=>{
    const saved={...receipt,operation_id:randomUUID(),action:'draft.saved',outcome:'committed',status:'active'};
    const {fresh,start,client}=await setup(t,'platform',saved);
    let ticket;
    client.platformCheck=async options=>{ticket=options.savedDraft;throw new Error('CLI_TIMEOUT');};
    const {id,intent,run}=await start('lost');
    assert.equal(intent.bind_save,true);
    assert.equal(ticket.operation_id,saved.operation_id);
    assert.match(ticket.binding_id,/^[a-f0-9]{64}$/);
    const input={source_ref:saved.source_ref,proposal_content_id:saved.proposal_content_id,
      platform_executable:intent.platform,platform_executable_sha256:intent.platformHash,
      profile:'native-compile-v2',saved_draft:ticket};
    const report={...input,run_id:id,report_sha256:'e'.repeat(64)};
    const result={run_id:id,status:'completed',report,request:{run_id:id,project_id:project,input}};
    client.platformResult=async()=>structuredClone(result);
    client.compileInputs=async opts=>{assert.deepEqual(opts.savedDraft,ticket);return {operation_id:ticket.operation_id};};
    const reader=await fresh();
    assert.equal((await reader.inspect(id)).recovery.state,'completed');
    assert.equal((await reader.verifyInputs(id)).operation_id,saved.operation_id);
    for (const change of [r=>delete r.report.saved_draft,
      r=>r.report.saved_draft={...ticket,operation_id:randomUUID()},
      r=>r.request.input.saved_draft={...ticket,operation_id:randomUUID()},
      r=>r.request.input.profile='native-compile-v1']){
      const altered=structuredClone(result);change(altered);
      client.platformResult=async()=>altered;
      await assert.rejects(reader.inspect(id),/MISMATCH/);
    }
    await fs.writeFile(path.join(run,'request.json'),JSON.stringify({...intent,bind_save:false}));
    await assert.rejects(reader.verifyInputs(id),/PLATFORM_REQUEST_INVALID|RUN_RECOVERY_INVALID/);
  });

test('late platform reports require the original executable, input, project and content',
  {skip:!wasm},async t=>{
    const {fresh,start,stats,client}=await setup(t,'platform');
    const {id,intent}=await start('during');
    const input={source_ref:receipt.source_ref,proposal_content_id:receipt.proposal_content_id,
      platform_executable:intent.platform,platform_executable_sha256:intent.platformHash,profile:'native-compile-v1'};
    const report={...input,run_id:id,report_sha256:'e'.repeat(64)};
    const result={run_id:id,status:'completed',report,request:{run_id:id,project_id:project,input}};
    client.platformResult=async()=>structuredClone(result);
    const reader=await fresh();
    const resolved=await reader.inspect(id);
    assert.equal(resolved.recovery.state,'completed');
    assert.equal(resolved.recovery.cancel_requested,true);
    for(const mutation of [
      r=>r.report.source_ref={},
      r=>r.report.platform_executable_sha256='1'.repeat(64),
      r=>r.request.input.profile='another',
      r=>r.request.input.platform_executable+='-other',
      r=>r.request.input.proposal_content_id='c'.repeat(64),
      r=>r.request.project_id=randomUUID(),
      r=>r.request=null,
    ]){
      const changed=structuredClone(result);mutation(changed);
      client.platformResult=async()=>changed;
      await assert.rejects(reader.inspect(id),/MISMATCH/);
    }
    assert.equal(stats.calls,1);
  });
