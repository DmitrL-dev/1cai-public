'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {createClient,profileConfig} = require('../lib/core.cjs');
const {createGitBase} = require('../lib/git-base.cjs');

const project_id='ef8f4e50-1e3a-4f32-86d4-9d43bf556973';
const git={repository:'C:\\Мой каталог\\project',executable:'C:\\Program Files\\Git\\cmd\\git.exe',sha256:'7'.repeat(64)};
const profile={schema:1,core_version:'0.1.0.dev20',python:'C:\\kit\\python.exe',registry:'C:\\State\\registry.db',
  project_id,workbench_wasm_sha256:'6'.repeat(64),semantic:{module:'C:\\Trusted\\_rentgen_semantic.pyd',
    sha256:'5'.repeat(64),cache:'C:\\Profile\\cache',git_base:git}};
const config=git_base=>({...profile,semantic:{...profile.semantic,git_base}});
const snap=c=>({project_id,snapshot_id:c.repeat(64),manifest_hash:c.repeat(64)});
const base=snap('a'), current=snap('b'), pins={base_commit:'3'.repeat(40),tip_commit:'4'.repeat(40)};

test('Git is opt-in, with a separate profile pin and a WASM correlation export',()=>{
  const plain=structuredClone(profile);
  delete plain.semantic.git_base;
  assert.equal(createGitBase(null,null,{config:plain,rustIndex:{correlateGitBase(){}}}),null);
  assert.equal(createGitBase(null,null,{config:profile,rustIndex:{}}),null);
  assert.deepEqual(profileConfig(profileConfig(profile)).semantic.git_base,git);
  assert.ok(Object.isFrozen(profileConfig(profile).semantic.git_base));
  for (const invalid of [undefined,false,null,{},[],{...git,sha256:'F'.repeat(64)},{...git,other:true},
    {...git,repository:'C:\\Repo\\..\\checkout'},{...git,repository:'\\\\host\\repo'},{...git,repository:'relative'},
    {...git,executable:'git.exe'},{...git,executable:git.executable+':git.exe'},{...git,executable:'C:\\other.exe'}])
    assert.throws(()=>profileConfig(config(invalid)),/INVALID_EDITOR_PROFILE/);
  const unpinned=structuredClone(profile); delete unpinned.workbench_wasm_sha256;
  assert.throws(()=>profileConfig(unpinned),/INVALID_EDITOR_PROFILE/);
});

test('only two typed IDs cross the command boundary, pinned paths are separate argv',async()=>{
  const calls=[];
  const execute=async(exe,args)=>{
    assert.equal(exe,profile.python); calls.push(args);
    return {code:0,stdout:Buffer.from('{"result":{"git_base":{"schema":1}}}')};
  };
  const client=createClient(profile,{execute});
  for (const bad of [null,{},[],{...pins,base_commit:'--help'},{...pins,tip_commit:'HEAD'},
    {...pins,tip_commit:'A'.repeat(40)},{...pins,tip_commit:'f'.repeat(64)},{...pins,tip_commit:pins.base_commit},
    {...pins,repository:'C:\\other'},{...pins,executable:git.executable},{...pins,tip_commit:[pins.tip_commit]}])
    await assert.rejects(client.gitBase(base,current,bad),/GIT_BASE_INVALID/);
  await assert.rejects(client.gitBase(current,current,pins),/GIT_BASE_SAME/);
  await assert.rejects(client.gitBase({...base,project_id:'other'},current,pins),/PROJECT_MISMATCH/);
  const plain=structuredClone(profile);
  delete plain.semantic.git_base;
  await assert.rejects(createClient(plain,{execute}).gitBase(base,current,pins),/GIT_BASE_UNAVAILABLE/);
  assert.equal(calls.length,0);
  assert.ok(Object.isFrozen(await client.gitBase(base,current,pins)));
  assert.deepEqual(calls,[['-I','-m','rentgen_core','snapshot-git-base','--registry',profile.registry,'--project',project_id,
    '--base-snapshot',base.snapshot_id,'--snapshot',current.snapshot_id,'--base-commit',pins.base_commit,'--tip-commit',pins.tip_commit,
    '--repository',git.repository,'--git-executable',git.executable,'--git-sha256',git.sha256,
    '--semantic-module',profile.semantic.module,'--semantic-sha256',profile.semantic.sha256]]);
  client.dispose();
  await assert.rejects(client.gitBase(base,current,pins),/TRUST_REQUIRED/);
  assert.equal(calls.length,1);
});
