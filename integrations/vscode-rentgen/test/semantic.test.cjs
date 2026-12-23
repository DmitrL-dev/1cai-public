'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const {createClient, profileConfig} = require('../lib/core.cjs');
const project_id = '00000000-0000-4000-8000-000000000001';
const selected = {project_id,snapshot_id:'a'.repeat(64),manifest_hash:'a'.repeat(64)};
const config = {schema:1,core_version:'0.1.0.dev20',project_id,python:'C:\\kit\\python.exe',registry:'C:\\state\\registry.sqlite3'};
const pin = {module:'C:\\runtime\\_rentgen_semantic.pyd',sha256:'f'.repeat(64),cache:'C:\\profile\\index'};
const valid = {
  scope:createHash('sha256').update('semantic-v1\0'+config.registry+'\0'+project_id).digest('hex'),
  profile:'bsl-lexical-forms-v1',snapshot:selected.snapshot_id,scanned:1,reused:0,next_offset:null,
  counts:{modules:1,definitions:1,sites:0,resolved:0,dynamic:0,forms:0,handlers:0,linked:0,unsupported:0,truncated_forms:0},
  rows:[{kind:'definition',path:'base/a.bsl',sha256:'d'.repeat(64),line:3,name:'work'}],
};

test('compile comparison pins run, draft and binary in one read and rejects rebound results',async()=>{
  const id='21000000-0000-4000-8000-000000000001',platformHash='b'.repeat(64);
  const receipt={project_id,draft_id:'21000000-0000-4000-8000-000000000002',revision:2,
    operation_id:'21000000-0000-4000-8000-000000000003',proposal_content_id:'1'.repeat(64),
    source_ref:{snapshot:selected,layer_id:'base',relative_path:'CommonModules/Probe/Ext/Module.bsl',raw_sha256:'c'.repeat(64)}};
  const params={id,receipt,platformHash}, answer={schema:1,scope:'retained-compile-inputs-v1',project_id,
    snapshot_id:selected.snapshot_id,run_id:id,draft_id:receipt.draft_id,revision:2,operation_id:receipt.operation_id,
    platform_executable_sha256:platformHash,proposal_content_id:receipt.proposal_content_id,
    files:8,baseline_bytes:395,candidate_bytes:452,baseline:'passed',candidate:'diagnostics_present',status:'diagnostics',
    draft_binding:'proposal_content_only',evidence:'local_unattested',runtime_dependencies:'not_fully_pinned',tests:'not_run',
    build:'unobserved',database:'unobserved',live_verified:false,write_allowed:false};
  for(const field of ['report_sha256','baseline_input_sha256','candidate_input_sha256','candidate_sha256',
    'module_input_id','source_set_id','build_inputs_id']) answer[field]='e'.repeat(64);
  const calls=[];
  let value=answer;
  const execute=async(exe,args)=>{
    assert.equal(exe,config.python);
    calls.push(args.slice(3));
    return {code:0,stdout:Buffer.from(JSON.stringify({result:{compile_inputs:value}}))};
  };
  const client=createClient({...config,semantic:{...pin,module_identity:true},workbench_wasm_sha256:'b'.repeat(64)},{execute});
  await assert.rejects(createClient(config,{execute}).compileInputs(params),/SEMANTIC_MODULE_UNAVAILABLE/);
  await assert.rejects(client.compileInputs({...params,platformHash:'no'}),/PLATFORM_REQUEST_INVALID/);
  assert.deepEqual(await client.compileInputs(params),answer);
  assert.deepEqual(calls,[['proposal-platform-result','--registry',config.registry,'--project',project_id,
    '--operation-id',id,'--verify-draft-id',receipt.draft_id,'--revision','2','--platform-sha256',platformHash,
    '--semantic-module',pin.module,'--semantic-sha256',pin.sha256]]);
  for(const invalid of [{run_id:project_id},{operation_id:id},{draft_id:id},{revision:4},{platform_executable_sha256:pin.sha256},
    {snapshot_id:pin.sha256},{proposal_content_id:pin.sha256},{report_sha256:null},{files:0},{build:'passed'},
    {status:'passed'},{draft_binding:'exact'},{live_verified:true},{write_allowed:true}]) {
    value={...answer,...invalid};
    await assert.rejects(client.compileInputs(params),/PLATFORM_RESULT_MISMATCH/);
  }
  const bound=createClient({...config,semantic:{...pin,module_identity:true,compile_save:true},
    workbench_wasm_sha256:'b'.repeat(64)},{execute});
  const savedDraft={schema:1,draft_id:receipt.draft_id,operation_id:receipt.operation_id,
    revision:receipt.revision,binding_id:'6'.repeat(64)};
  const strict={...params,bind_save:true,savedDraft};
  value=answer;
  assert.deepEqual(await bound.compileInputs(params),answer); // v1 history survives a profile update
  await assert.rejects(bound.compileInputs(strict),/PLATFORM_RESULT_MISMATCH/);
  await assert.rejects(bound.compileInputs({...strict,savedDraft:undefined}),/PLATFORM_REQUEST_INVALID/);
  await assert.rejects(bound.compileInputs({...strict,savedDraft:{...savedDraft,operation_id:id}}),/PLATFORM_REQUEST_INVALID/);
  value={...answer,draft_binding:'saved_operation',binding_id:savedDraft.binding_id};
  assert.deepEqual(await bound.compileInputs(strict),value);
  assert.deepEqual(calls.at(-1).slice(-2),['--save-operation-id',receipt.operation_id]);
  await assert.rejects(bound.compileInputs(params),/PLATFORM_RESULT_MISMATCH/);
  value={...value,binding_id:'7'.repeat(64)};
  await assert.rejects(bound.compileInputs(strict),/PLATFORM_RESULT_MISMATCH/);
  const run={id,ref:receipt.source_ref,contentId:receipt.proposal_content_id,platformHash,
    platform:'C:\\kit\\1cv8.exe',proposal:'C:\\state\\proposal.json'};
  const report={run_id:id,source_ref:receipt.source_ref,proposal_content_id:run.contentId,
    platform_executable_sha256:platformHash};
  let payload=report;
  const writer=createClient({...config,semantic:{...pin,module_identity:true,compile_save:true},
    workbench_wasm_sha256:'b'.repeat(64)},{execute:async(_,args)=>{
      calls.push(args.slice(3));return {code:0,stdout:Buffer.from(JSON.stringify({result:payload}))};
    }});
  await assert.rejects(writer.platformCheck(run),/PLATFORM_REQUEST_INVALID/);
  await assert.rejects(writer.platformCheck({...run,savedDraft}),/PLATFORM_RESULT_MISMATCH/);
  payload={...report,saved_draft:{...savedDraft,operation_id:id}};
  await assert.rejects(writer.platformCheck({...run,savedDraft}),/PLATFORM_RESULT_MISMATCH/);
  payload={...report,saved_draft:savedDraft};
  assert.deepEqual(await writer.platformCheck({...run,savedDraft}),payload);
  assert.deepEqual(calls.at(-1).slice(-10),['--bind-draft-id',receipt.draft_id,'--revision','2',
    '--save-operation-id',receipt.operation_id,'--semantic-module',pin.module,'--semantic-sha256',pin.sha256]);
});

test('startup discovery shares an in-flight read only and evaluates each group independently',async()=>{
  let calls=0;
  const client=createClient(config,{execute:async(_,args)=>{
    assert.deepEqual(args.slice(3),['capabilities']);
    calls++;
    if(calls===1)throw new Error('CLI_TIMEOUT');
    const result={contract_version:1,platform:'win32',scope:'os-adapter-support',capabilities:{
      'snapshot.retained.read':{supported:true,operations:calls===2?{}:['metadata-summary','metadata-search','metadata-object']},
      'native.evidence.read':{supported:calls===2,operations:['test-run-qualify']}}};
    return {code:0,stdout:Buffer.from(JSON.stringify({result}))};
  }});
  const both=()=>Promise.allSettled([client.navigationCapability(),client.testQualifyCapability()]);
  assert.deepEqual((await both()).map(item=>item.status),['rejected','rejected']);
  assert.equal(calls,1);
  const partial=await both();
  assert.equal(calls,2);
  assert.equal(partial[0].status,'rejected');
  assert.deepEqual(partial[1].value,{supported:true});
  assert.deepEqual((await both()).map(item=>item.value.supported),[true,false]);
  assert.equal(calls,3);
});

test('module identity requires pinned independent observations for the exact source and layer', async()=>{
  const semantic={...pin,module_identity:true}, workbench_wasm_sha256='b'.repeat(64);
  assert.throws(()=>profileConfig({...config,semantic}),/INVALID_EDITOR_PROFILE/);
  assert.throws(()=>profileConfig({...config,workbench_wasm_sha256,semantic:{...semantic,module_identity:1}}),/INVALID_EDITOR_PROFILE/);
  const cfg=profileConfig({...config,workbench_wasm_sha256,semantic});
  assert.equal(cfg.semantic.module_identity,true);
  for (const invalid of [{compile_save:true},{compile_save:'true',module_identity:true},
    {module_source:true},{module_source:true,module_identity:false},
    {module_source:'true',module_identity:true}]) {
    assert.throws(()=>profileConfig({...config,workbench_wasm_sha256,semantic:{...pin,...invalid}}),/INVALID_EDITOR_PROFILE/);
  }
  assert.equal(cfg.semantic.module_source,undefined);
  const ref={snapshot:selected,layer_id:'base',relative_path:'CommonModules/Пример/Ext/Module.bsl',raw_sha256:'d'.repeat(64)};
  const identity={path:'base/'+ref.relative_path,sha256:ref.raw_sha256,snapshot:selected.snapshot_id,project_id,
    source_format:'designer_xml',encoding:'xml',owner:null,
    object:{kind:'CommonModule',name:'Пример',uuid:project_id,path:'base/CommonModules/Пример.xml',sha256:'1'.repeat(64)}};
  const page={scope:valid.scope,snapshot:valid.snapshot,profile:'module-identity-v1',coverage:'partial',identities:1,
    materialization_allowed:false,identity,scanned:1,reused:0};
  let answer=page;
  const client=createClient(cfg,{execute:async(exe,args)=>{
    assert.equal(exe,config.python);
    assert.deepEqual(args,['-I','-m','rentgen_core','semantic-query','--registry',config.registry,'--project',project_id,
      '--snapshot',valid.snapshot,'--semantic-module',pin.module,'--semantic-sha256',pin.sha256,'--semantic-cache',pin.cache,
      '--query','identity','--path',identity.path]);
    return {code:0,stdout:Buffer.from(JSON.stringify({result:{semantic:answer}}))};
  }});
  const result=await client.moduleIdentity(ref);
  await assert.rejects(client.moduleSource(ref),/SEMANTIC_MODULE_UNAVAILABLE/);
  assert.deepEqual(result,identity);
  assert.ok(Object.isFrozen(result.object));
  let input;
  answer={...page,module_input_id:'a'.repeat(64)};
  assert.deepEqual(await client.moduleIdentity(ref,value=>{input=value;}),identity);
  assert.equal(input,answer.module_input_id);
  const set={schema:1,scope:'retained-sources-v1',layers:1,files:2,other_bytes:14,other_sha256:'e'.repeat(64),
    snapshot_input_id:input,source_set_id:'d'.repeat(64)};
  answer={...answer,source_set:set};
  let returned;
  await client.moduleIdentity(ref,(_,inventory)=>{returned=inventory;});
  assert.deepEqual(returned,set);
  assert.ok(Object.isFrozen(returned));
  for(const change of [{profile:'metadata-descriptors-v1'},{scope:'a'.repeat(64)},{snapshot:'b'.repeat(64)},
    {source_set:set},{source_set:null,module_input_id:input},
    {source_set:{...set,snapshot_input_id:'d'.repeat(64)},module_input_id:input},
    {module_input_id:null},{module_input_id:'not a checksum'},
    {materialization_allowed:true},{coverage:'complete'},{identity:null},{scanned:0},{reused:-1},{identities:0},
    ...[{snapshot:'b'.repeat(64)},{project_id:'wrong'},{path:'addon/'+ref.relative_path},{sha256:'e'.repeat(64)}]
      .map(binding=>({identity:{...identity,...binding}}))]){
    answer={...page,...change};
    await assert.rejects(client.moduleIdentity(ref),/SOURCE_REF_MISMATCH/);
  }
  await assert.rejects(createClient(config,{execute:async()=>assert.fail()}).moduleIdentity(ref),/SEMANTIC_MODULE_UNAVAILABLE/);
});

test('full input verification is explicit on both retained readers and refuses incomplete replies',async()=>{
  const raw=Buffer.from('\ufeff// форма\r\n');
  const ref={snapshot:selected,layer_id:'base',relative_path:'CommonModules/Пример/Ext/Module.bsl',
    raw_sha256:createHash('sha256').update(raw).digest('hex')};
  const identity={project_id,snapshot:selected.snapshot_id,path:'base/'+ref.relative_path,sha256:ref.raw_sha256};
  const module_input_id='3'.repeat(64),source_set_id='4'.repeat(64);
  const source_set={schema:1,scope:'retained-sources-v1',snapshot_input_id:module_input_id,source_set_id};
  const verification={schema:1,scope:'verified-retained-sources-v1',source_set_id,files:2,
    module_bytes:raw.length,bytes:raw.length+256,write_allowed:false,live_verified:false};
  const page={scope:valid.scope,snapshot:valid.snapshot,profile:'module-identity-v1',coverage:'partial',
    identities:1,materialization_allowed:false,identity,scanned:1,reused:0,module_input_id,source_set,verification};
  for (const joint of [true,false]) {
    let change;
    const semantic={...pin,module_identity:true,...(joint?{module_source:true}:{})};
    const client=createClient({...config,workbench_wasm_sha256:'b'.repeat(64),semantic},{execute:async(_,args)=>{
      assert.equal(args[3],joint?'module-source':'semantic-query');
      assert.deepEqual(args.slice(joint?-3:-4),joint?['--path',identity.path,'--verify-inputs']:
        ['--query','inputs','--path',identity.path]);
      const answer={...page,...change};
      if (joint) answer.source={ref,raw_sha256:ref.raw_sha256,encoding:'base64',size_bytes:raw.length,data:raw.toString('base64')};
      const result={[joint?'module_source':'semantic']:answer};
      return {code:0,stdout:Buffer.from(JSON.stringify({result}))};
    }});
    const read=async()=>{
      if (joint) return (await client.moduleSource(ref,undefined,{verifyInputs:true})).verification;
      let value;
      await client.moduleIdentity(ref,(_id,_set,v)=>{value=v;},{verifyInputs:true});
      return value;
    };
    assert.deepEqual(await read(),verification);
    for (change of [{verification:undefined},{source_set:undefined},{reused:1,identities:2},
        {verification:{...verification,source_set_id:'9'.repeat(64)}}]) {
      await assert.rejects(read(),/SOURCE_REF_MISMATCH|RETAINED_INPUTS_UNAVAILABLE/);
    }
  }
});

test('source batch binds every row, order, bytes, scope and selected snapshot before returning text', async()=>{
  const contents = [Buffer.from('\ufeffПроцедура Регистр()\r\n'),Buffer.from('x'.repeat(640*1024))];
  const refs = contents.map((data,i)=>({snapshot:selected,layer_id:i?'addon':'base',relative_path:'Модуль.bsl',
    raw_sha256:createHash('sha256').update(data).digest('hex')}));
  const sources = refs.map((ref,i)=>({ref,raw_sha256:ref.raw_sha256,encoding:'base64',
    size_bytes:contents[i].length,data:contents[i].toString('base64')}));
  const page = {scope:valid.scope,snapshot:valid.snapshot,total_bytes:contents[0].length+contents[1].length,sources};
  let answer = page, calls = 0;
  const client = createClient({...config,semantic:{...pin,source_batch:true}},{execute:async(exe,args)=>{
    calls++;
    assert.equal(exe,config.python);
    assert.deepEqual(args,['-I','-m','rentgen_core','source-batch','--registry',config.registry,'--project',project_id,
      '--snapshot',selected.snapshot_id,'--semantic-module',pin.module,'--semantic-sha256',pin.sha256,'--refs='+JSON.stringify(refs)]);
    return {code:0,stdout:Buffer.from(JSON.stringify({result:{source_batch:answer}}))};
  }});
  for (const invalid of [[],Array(33).fill(refs[0]),[refs[0],refs[0]],
    [refs[0],{...refs[1],snapshot:{...selected,snapshot_id:'b'.repeat(64),manifest_hash:'b'.repeat(64)}}]]) {
    await assert.rejects(client.sourceBatch(invalid),/INVALID_SOURCE_BATCH|SOURCE_REF_MISMATCH/);
  }
  assert.equal(calls,0);
  assert.deepEqual(await client.sourceBatch(refs),contents.map(c=>c.toString()));
  for (const change of [{scope:'0'.repeat(64)},{snapshot:'0'.repeat(64)},{sources:sources.slice(1)},
      {sources:[...sources].reverse()},{total_bytes:0},{sources:[sources[0],{...sources[1],data:'Zg==',size_bytes:1}]}]) {
    answer = {...page,...change};
    await assert.rejects(client.sourceBatch(refs),/SOURCE_REF_MISMATCH|INVALID_CORE_RESPONSE|CONTENT_HASH_MISMATCH/);
  }
});

test('semantic profile is optional and cannot enable an unqualified Core or relative path', async()=>{
  const client = createClient(config, {execute:()=>assert.fail()});
  assert.equal(client.semanticAvailable,false);
  const old = createClient({...config,semantic:pin}, {execute:()=>assert.fail()});
  assert.equal(old.sourceBatchAvailable,false);
  await assert.rejects(old.sourceBatch([]), /SOURCE_BATCH_UNAVAILABLE/);
  assert.throws(()=>profileConfig({...config,semantic:{...pin,source_batch:'yes'}}),/INVALID_EDITOR_PROFILE/);
  await assert.rejects(client.semantic(selected,'summary'), /SEMANTIC_MODULE_UNAVAILABLE/);
  for (const semantic of [null,{}, {...pin,cache:'cache'}, {...pin,module:'C:\\x\\a.pyd'}, {...pin,sha256:'abc'}]) {
    assert.throws(()=>profileConfig({...config,semantic}),/INVALID_EDITOR_PROFILE/);
  }
  assert.throws(()=>profileConfig({...config,core_version:'0.1.0.dev19',semantic:pin}), /INVALID_EDITOR_PROFILE/);
});
test('indexed metadata pins path and layer and rejects inconsistent or replayed responses',async()=>{
  const row={kind:'metadata',type:'Catalog',path:'edt/Catalogs/Parts/Parts.mdo',sha256:'1'.repeat(64),name:'Parts',
    synonym:'Запчасти',uuid_status:'unverified',observed_uuid:null,duplicate_uuid:false,match:'field',
    matched_field:{name:'Code',synonym:null}};
  const layer={layer_id:'edt',declared:'edt',candidates:3,invalid:0,objects:3,reason:null};
  const page={profile:'metadata-descriptors-v1',scope:valid.scope,snapshot:selected.snapshot_id,layers:[layer],
    scanned:1,reused:2,fields:4,duplicate_uuid_owners:0,total_matches:3,rows:[row],next_offset:2,
    completeness:'supported_layer_inventory'};
  let answer=page;
  const client=createClient({...config,semantic:{...pin,metadata_search:true}},{execute:async(exe,args)=>{
    assert.equal(exe,config.python);
    assert.deepEqual(args,['-I','-m','rentgen_core','semantic-query','--registry',config.registry,'--project',project_id,
      '--snapshot',selected.snapshot_id,'--semantic-module',pin.module,'--semantic-sha256',pin.sha256,'--semantic-cache',pin.cache,
      '--query','metadata','--offset','1','--name=code','--type=Catalog','--layer=edt']);
    return {code:0,stdout:Buffer.from(JSON.stringify({result:{semantic:answer}}))};
  }});
  const call=()=>client.metadataSearch(selected,{query:'code',type:'Catalog',layer:'edt',offset:1});
  const first=await call();
  assert.deepEqual(first.objects[0].source_ref,{snapshot:selected,layer_id:'edt',relative_path:'Catalogs/Parts/Parts.mdo',
    raw_sha256:row.sha256});
  assert.deepEqual(first.index,{scanned:1,reused:2,partial:[],duplicateOwners:0});
  assert.equal(first.next_offset,2);
  for (const change of [{scope:'0'.repeat(64)},{snapshot:'0'.repeat(64)},{next_offset:1},{next_offset:null},
      {layers:[layer,layer]},{layers:[{...layer,reason:'invalid_descriptor'}]}, {total_matches:8},
      ...[{sha256:'abc'},{path:'base/Parts.xml'},{path:'edt/x.bsl'},{uuid_status:'verified'},
        {type:'Document'},{match:'unknown'},{match:'path'},{matched_synonym:'stray'},
        {match:'field_synonym',matched_synonym:'bad\0label'}].map(p=>({rows:[{...row,...p}]}))]) {
    answer={...page,...change};
    await assert.rejects(call(),/INVALID_METADATA_RESPONSE/);
  }
});
test('literal search binds query, scope, result shape and count before exposing a page',async()=>{
  const name='Пр📎';
  const row={kind:'text',path:'base/a.os',sha256:'a'.repeat(64),line:1,column:2,length:3};
  const page={profile:'module-literal-v1',scope:valid.scope,snapshot:selected.snapshot_id,
    query_sha256:createHash('sha256').update(name).digest('hex'),modules:3,scanned:0,reused:3,
    read_modules:2,read_bytes:43,total_matches:2,rows:[row],next_offset:1};
  let answer=page, calls=0;
  const execute=async(exe,args)=>{
    calls++;
    assert.deepEqual(args.slice(-5),['--query','text','--offset','0','--name='+name]);
    return {code:0,stdout:Buffer.from(JSON.stringify({result:{semantic:answer}}))};
  };
  const old=createClient({...config,semantic:pin},{execute});
  assert.equal(old.textSearchAvailable,false);
  await assert.rejects(old.semantic(selected,'text',{name}),/INVALID_SEARCH/);
  const client=createClient({...config,semantic:{...pin,text_search:true}},{execute});
  const call=()=>client.semantic(selected,'text',{name});
  for(const options of [{},{name:''},{name:' '},{name:'Я'.repeat(129)},{name:'x\n'},{name,path:'base/a.os'}]){
    await assert.rejects(client.semantic(selected,'text',options),/INVALID_SEARCH/);
  }
  assert.equal(calls,0);
  assert.deepEqual(await call(),page);
  for(const damage of [{query_sha256:'1'.repeat(64)},{snapshot:'f'.repeat(64)},{profile:valid.profile},
      {scanned:1},{read_modules:4},{next_offset:null},{next_offset:2},{total_matches:1},
      ...[{kind:'site'},{length:4},{binding:{}},{line:0},{column:0},{path:'base/a.xml'}].map(c=>({rows:[{...row,...c}]}))]){
    answer={...page,...damage};
    await assert.rejects(call(),/INVALID_CORE_RESPONSE|SOURCE_REF_MISMATCH/);
  }
});
test('unlinked pages reject invented resolutions, foreign hints and inconsistent counts', async()=>{
  const root='base/Catalogs/A/Forms/Item/Ext/Form';
  const row={kind:'handler',path:root+'.xml',sha256:'1'.repeat(64),name:'Click',line:null,
    owner:'base/Catalogs/A.xml',owner_sha256:'2'.repeat(64),module:root+'/Module.bsl',
    module_sha256:'3'.repeat(64),unresolved:'FORM_HANDLER_NOT_FOUND',evidence:'COMMENTED_DECLARATION',
    event_ordinal:2,form_line:9,hint_line:13};
  const page={...valid,reused:1,counts:{...valid.counts,forms:1,handlers:2,linked:1},rows:[row]};
  let reply=page;
  const client=createClient({...config,semantic:pin},{execute:async(exe,args)=>{
    assert.deepEqual(args.slice(-4),['--query','unlinked','--offset','0']);
    return {code:0,stdout:Buffer.from(JSON.stringify({result:{semantic:reply}}))};
  }});
  const fetch=()=>client.semantic(selected,'unlinked');
  const actual=await fetch();
  assert.deepEqual(actual,page);
  assert.ok(Object.isFrozen(actual.rows[0]));
  for(const [code,extra] of [['NAME_ABSENT',{}],['AMBIGUOUS_FORM_HANDLER',{unresolved:'AMBIGUOUS_FORM_HANDLER'}],
      ['MODULE_NOT_FOUND',{module:null,module_sha256:null,unresolved:'MODULE_NOT_FOUND'}],
      ['OWNER_NOT_FOUND',{owner:null,owner_sha256:null,unresolved:'OWNER_NOT_FOUND'}]]){
    reply={...page,rows:[{...row,hint_line:null,evidence:code,...extra}]};
    assert.deepEqual(await fetch(),reply);
  }
  for(const damage of [{rows:[]},{next_offset:1},{counts:{...page.counts,linked:2}},
        ...[{line:13},{unresolved:null},{module:null},{evidence:'NAME_ABSENT'},
          {hint_line:null},{unresolved:'OWNER_NOT_FOUND'},{form_line:0},{hint_line:-1},{event_ordinal:0},
          {path:'base/Other.bsl'},{path:'base/../Ext/Form.xml'},{module:'ext/Catalogs/A/Forms/Item/Ext/Form/Module.bsl'},
          {module:'base/Catalogs/B/Forms/Item/Ext/Form/Module.bsl'},{module_sha256:null},{name:''},{kind:'definition'},
          {evidence:'UNKNOWN'}].map(d=>({rows:[{...row,...d}]}))]){
    reply={...page,...damage};
    await assert.rejects(fetch(),/INVALID_CORE_RESPONSE|SOURCE_REF_MISMATCH/);
  }
});
test('semantic CLI uses the pinned interpreter and library, and checks both project and snapshot',async()=>{
  let result=valid;
  const client=createClient({...config,semantic:pin},{execute:async(exe,args)=>{
    assert.equal(exe,config.python);
    assert.deepEqual(args,['-I','-m','rentgen_core','semantic-query','--registry',config.registry,
      '--project',project_id,'--snapshot',selected.snapshot_id,'--semantic-module',pin.module,
      '--semantic-sha256',pin.sha256,'--semantic-cache',pin.cache,'--query','definitions','--offset','0','--name=Work']);
    return {code:0,stdout:Buffer.from(JSON.stringify({result:{semantic:result}}))};
  }});
  const call=()=>client.semantic(selected,'definitions',{name:'Work',cache:'ignored'});
  assert.deepEqual(await call(),valid);
  for (const damage of [{scope:'f'.repeat(64)},{snapshot:'b'.repeat(64)},{profile:'unknown'},
                        {next_offset:0},{next_offset:2},{rows:[{...valid.rows[0],line:0}]},{scanned:-1}]) {
    result={...valid,...damage};
    await assert.rejects(call(),/SOURCE_REF_MISMATCH|INVALID_CORE_RESPONSE/);
  }
});
