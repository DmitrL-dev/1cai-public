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

test('semantic profile is optional and cannot enable an unqualified Core or relative path', async()=>{
  const client = createClient(config, {execute:()=>assert.fail()});
  assert.equal(client.semanticAvailable,false);
  await assert.rejects(client.semantic(selected,'summary'), /SEMANTIC_MODULE_UNAVAILABLE/);
  for (const semantic of [null,{}, {...pin,cache:'cache'}, {...pin,module:'C:\\x\\a.pyd'}, {...pin,sha256:'abc'}]) {
    assert.throws(()=>profileConfig({...config,semantic}),/INVALID_EDITOR_PROFILE/);
  }
  assert.throws(()=>profileConfig({...config,core_version:'0.1.0.dev19',semantic:pin}), /INVALID_EDITOR_PROFILE/);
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
