'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const {createClient} = require('../lib/core.cjs');
const {createBslUpdate} = require('../lib/bsl-update.cjs');
const {loadIndex} = require('../lib/rust-index.cjs');
const sha = s=>createHash('sha256').update(s).digest('hex');
const wasm = process.env.RENTGEN_TEST_WORKBENCH_WASM;
const project_id='c857fc32-a6ab-4aa6-ac08-81647955397a';
const cfg={schema:1,core_version:'0.1.0.dev20',project_id,python:'C:\\kit\\python.exe',registry:'C:\\state\\registry.sqlite3',
  workbench_wasm_sha256:'9'.repeat(64),semantic:{module:'C:\\profile\\_rentgen_semantic.pyd',cache:'C:\\profile\\index',
    sha256:'d'.repeat(64),module_identity:true}};
const base='\ufeffПроцедура Начало()\r\n    X = 1;\r\nКонецПроцедуры\r\nFunction Result()\r\n    Return 2;\r\nEndFunction\r\n';
const current=base.replace('X = 1;','X = 100;\r\n    // комментарий');
const incoming=base.replace('Return 2','Return 22');
const snapshot=c=>({project_id,snapshot_id:c.repeat(64),manifest_hash:c.repeat(64)});
const ref=(c,text)=>({snapshot:snapshot(c),layer_id:'base',relative_path:'CommonModules/Продажи/Ext/Module.bsl',raw_sha256:sha(text)});
const before=ref('a',base);
const receipt={project_id,draft_id:'13ad7e4d-c7a5-4e6a-97bc-de896664dd38',revision:3,
  operation_id:'c73caaf9-8e30-4223-973a-da70072e1112',proposal_content_id:sha('proposal'),source_ref:before};
const saved={receipt,proposal:{source_ref:before,original:{raw_sha256:before.raw_sha256},content_id:receipt.proposal_content_id,
  replacement:{base64:Buffer.from(current).toString('base64'),size_bytes:Buffer.byteLength(current),raw_sha256:sha(current)}}};
const source=(ref,text)=>({ref,encoding:'base64',raw_sha256:ref.raw_sha256,data:Buffer.from(text).toString('base64'),size_bytes:Buffer.byteLength(text)});
const identity=ref=>({project_id,snapshot:ref.snapshot.snapshot_id,sha256:ref.raw_sha256,path:'base/'+ref.relative_path,
  encoding:'xml',source_format:'designer_xml',owner:null,object:{name:'Продажи',kind:'CommonModule',uuid:'f75c7c0b-32da-4529-84e7-139dc0fbdb37',
    path:'base/CommonModules/Продажи.xml',sha256:sha('module')}});
const display=text=>text.replace(/^\ufeff/,'').replaceAll('\r\n','\n');
async function runtime(t,file=wasm) {
  const dir=await fs.mkdtemp(path.join(os.tmpdir(),'rentgen-bsl-preview-'));
  t.after(()=>fs.rm(dir,{recursive:true,force:true}));
  const bytes=await fs.readFile(file);
  await fs.writeFile(path.join(dir,'workbench.wasm'),bytes);
  return loadIndex(dir,sha(bytes));
}
function ui(rustIndex, upstream=incoming, beforeReturn=()=>{}, joint=false) {
  const config=joint?{...cfg,semantic:{...cfg.semantic,module_source:true}}:cfg;
  const calls=[],diffs=[],errors=[],notes=[],warnings=[],context={subscriptions:[]};
  const document={uri:{scheme:'rentgen-view',authority:'draft'},version:1,getText:()=>display(current)};
  const host={doc:document,views:{revisionBinding:()=>({ref:before,receipt}),contextVersion:()=>17}};
  const vscode={Uri:{from:v=>v},window:{activeTextEditor:{document},
    showErrorMessage:msg=>errors.push(msg),showInformationMessage:msg=>notes.push(msg),showWarningMessage:msg=>warnings.push(msg)},
    commands:{registerCommand(name,fn){assert.equal(name,'rentgen.previewBslUpdate');host.compare=fn;return {dispose(){}};},
      executeCommand(name,...args){assert.equal(name,'vscode.diff');diffs.push(args);}},
    workspace:{isTrusted:true,registerTextDocumentContentProvider(scheme,p){assert.equal(scheme,'rentgen-bsl-update');host.provider=p;return {dispose(){}};},
      async openTextDocument(uri){
        const get=host.provider.provideTextDocumentContent;
        for(const bad of [{query:'other'},{fragment:'other'},{authority:'other'},{path:'/other'}])
          assert.throws(()=>get({...uri,...bad}),/UNKNOWN_VIEW_HANDLE/);
        const text=get(uri);
        assert.throws(()=>get(uri),/UNKNOWN_VIEW_HANDLE/);
        host.right=text;
        return {uri,getText:()=>display(text)};
      }}};
  const client=createClient(config,{trusted:()=>vscode.workspace.isTrusted,execute:async(exe,args)=>{
    assert.equal(exe,cfg.python);
    const cmd=args[3], selected=args[args.indexOf('--snapshot')+1];
    calls.push(cmd);
    const first=selected===before.snapshot.snapshot_id, item=first?before:ref('b',upstream);
    let result;
    if(cmd==='project-head') result={project_id,source_revision:1,revision:15,snapshot:snapshot('b')};
    else if(cmd==='source-read') {
      assert.deepEqual(args.slice(-5),['--snapshot',item.snapshot.snapshot_id,'--layer=base','--path='+before.relative_path,'--base64']);
      result=source(item,first?base:upstream);
    } else if(cmd==='semantic-query' || cmd==='module-source') {
      if(cmd==='semantic-query')assert.deepEqual(args.slice(-4),['--query','identity','--path','base/'+before.relative_path]);
      else assert.deepEqual(args.slice(8),['--snapshot',item.snapshot.snapshot_id,'--semantic-module',cfg.semantic.module,
        '--semantic-sha256',cfg.semantic.sha256,'--semantic-cache',cfg.semantic.cache,'--path','base/'+before.relative_path]);
      result={semantic:{snapshot:item.snapshot.snapshot_id,profile:'module-identity-v1',coverage:'partial',
        materialization_allowed:false,scanned:1,reused:0,identities:1,
        scope:sha('semantic-v1\0'+cfg.registry+'\0'+project_id),identity:identity(item)}};
      if(cmd==='module-source')result={module_source:{...result.semantic,source:source(item,first?base:upstream)}};
    } else {
      assert.equal(cmd,'draft-get');
      assert.deepEqual(args.slice(-4),['--draft-id',receipt.draft_id,'--revision','3']);
      result=structuredClone(saved);
    }
    beforeReturn({cmd,result,first,host,vscode,calls});
    return {code:0,stdout:Buffer.from(JSON.stringify({result}))};
  }});
  const ready=createBslUpdate(vscode,context,{config,client,views:host.views,rustIndex});
  return Object.assign(host,{vscode,calls,diffs,errors,notes,warnings,ready,context});
}

test('no update command without a compatible pinned runtime',()=>{
  assert.equal(ui({}).ready,false);
  assert.equal(createBslUpdate(null,null,{config:{},rustIndex:{previewBslUpdate(){}}}),false);
});

test('a snapshot read verifies returned bytes, layer and path under the new snapshot',async()=>{
  const after=ref('b',incoming);
  for (const change of [{layer_id:'addon'},{relative_path:'Other.bsl'},{snapshot:snapshot('c')},{raw_sha256:sha(base)}]) {
    const client=createClient(cfg,{execute:async()=>({code:0,stdout:Buffer.from(JSON.stringify({
      result:source({...after,...change},incoming)}))})});
    await assert.rejects(client.sourceAtSnapshot(before,after.snapshot),/SOURCE_REF_MISMATCH|CONTENT_HASH_MISMATCH/);
  }
});

test('real Rust preview, one-shot read-only document, bound heads and exact expected diff',{skip:!wasm},async t=>{
  const f=ui(await runtime(t));
  const preview=f.compare({injected:'ignored'});
  await assert.rejects(f.compare(),/BSL_UPDATE_BUSY/);
  const plan=await preview;
  assert.equal(plan.status,'preview');
  assert.equal(plan.inputs.base.snapshot,'a'.repeat(64));
  assert.equal(plan.inputs.upstream.snapshot,'b'.repeat(64));
  assert.equal(plan.inputs.draft.operation_id,receipt.operation_id);
  assert.equal(plan.inputs.draft.revision,3);
  assert.deepEqual(plan.expected_diff,{current:[1],upstream:[0]});
  assert.equal(plan.candidate_sha256,sha(f.right));
  assert.equal(f.right,current.replace('Return 2','Return 22'));
  assert.equal(f.diffs.length,1);
  assert.equal(f.diffs[0][0],f.doc.uri);
  assert.equal(f.diffs[0][1].scheme,'rentgen-bsl-update');
  assert.throws(()=>f.provider.provideTextDocumentContent(f.diffs[0][1]),/UNKNOWN_VIEW_HANDLE/);
  assert.equal(f.notes.length,1);
  assert.deepEqual(f.calls,['project-head','source-read','semantic-query','source-read','semantic-query','draft-get','project-head']);
  assert(!JSON.stringify(plan).includes('комментарий'));
  assert.equal(plan.write_allowed,false);
});

test('joint reads preserve the full plan, conflict and both head checks in five calls',{skip:!wasm},async t=>{
  const engine=await runtime(t);
  for (const target of [incoming,base.replace('X = 1','X = 3')]) {
    const split=ui(engine,target), joint=ui(engine,target,undefined,true);
    assert.deepEqual(await joint.compare(),await split.compare());
    assert.equal(joint.right,split.right);
    assert.deepEqual(joint.calls,['project-head','module-source','module-source','draft-get','project-head']);
  }
});

const oldWasm=process.env.RENTGEN_TEST_OLD_REVISION_WASM;
test('legacy preview works with legacy pages and refuses unchecked new input IDs',{skip:!oldWasm},async t=>{
  const engine=await runtime(t,oldWasm);
  for (const joint of [true,false]) {
    const old=ui(engine,incoming,undefined,joint);
    assert.equal((await old.compare()).status,'preview');
    const upgraded=ui(engine,incoming,({cmd,result})=>{
      if (cmd===(joint?'module-source':'semantic-query'))
        (joint?result.module_source:result.semantic).module_input_id=sha('new input');
    },joint);
    await assert.rejects(upgraded.compare(),/WORKBENCH_RUNTIME_OUTDATED/);
    assert.deepEqual(upgraded.diffs,[]);
  }
});

test('preview verifies both snapshot input IDs before displaying a diff',{skip:!wasm},async t=>{
  const engine=await runtime(t);
  for (const joint of [true,false]) for (const changed of ['base','upstream',null]) {
    const f=ui(engine,incoming,({cmd,first,result})=>{
      if (cmd!==(joint?'module-source':'semantic-query')) return;
      const page=joint?result.module_source:result.semantic;
      const input=engine.compareRevision({source_ref:first?before:ref('b',incoming),identity:page.identity});
      const side=first?'base':'upstream';
      page.module_input_id=changed===side?sha('different but well-formed'):input.module_input_id;
    },joint);
    if (changed) {
      await assert.rejects(f.compare(),/BSL_UPDATE_MISMATCH/);
      assert.equal(f.diffs.length,0);
    } else {
      assert.equal((await f.compare()).status,'preview');
      assert.equal(f.diffs.length,1);
    }
  }
});

test('joint mode never falls back to unbound reads on stale, missing or corrupt pages',{skip:!wasm},async t=>{
  const engine=await runtime(t);
  const expected={pin:'SOURCE_REF_MISMATCH',layer:'SOURCE_REF_MISMATCH',path:'SOURCE_REF_MISMATCH',
    project:'SOURCE_REF_MISMATCH',digest:'SOURCE_REF_MISMATCH',scope:'SOURCE_REF_MISMATCH',
    owner:'BSL_UPDATE_IDENTITY_CHANGED',bytes:'CONTENT_HASH_MISMATCH',absent:'INVALID_CORE_RESPONSE',
    malformed_input:'SOURCE_REF_MISMATCH',
    revoked:'PROJECT_FORBIDDEN',head:'BSL_UPDATE_HEAD',document:'EDIT_BUFFER_CHANGED'};
  for (const [change,message] of Object.entries(expected)) {
    const f=ui(engine,incoming,({cmd,first,result,calls,host})=>{
      if(cmd==='project-head' && calls.length>1 && change==='head') result.revision++;
      if(cmd!=='module-source')return;
      const page=result.module_source;
      if(first && change==='digest') {
        const changed=ref('a',current);
        page.source=source(changed,current);
        page.identity=identity(changed);
      }
      if(first)return;
      if(change==='pin')page.source.ref.snapshot=snapshot('c');
      if(change==='layer')page.source.ref.layer_id='addon';
      if(change==='path')page.identity.path='base/Other.bsl';
      if(change==='project')page.identity.project_id='wrong';
      if(change==='scope')page.scope=sha('elsewhere');
      if(change==='malformed_input')page.module_input_id='not a checksum';
      if(change==='owner')page.identity.object.sha256=sha('changed');
      if(change==='bytes')page.source.data=Buffer.from('z'.repeat(page.source.size_bytes)).toString('base64');
      if(change==='absent')delete page.source;
      if(change==='revoked')throw new Error('PROJECT_FORBIDDEN');
      if(change==='document')host.doc.version++;
    },true);
    await assert.rejects(f.compare(),{message});
    assert.equal(f.diffs.length,0);
    assert.equal(f.calls.some(cmd=>cmd==='source-read'||cmd==='semantic-query'),false);
  }
});

test('overlap shows the real head and conflict location without any guessed candidate',{skip:!wasm},async t=>{
  const target=base.replace('X = 1','X = 3');
  const f=ui(await runtime(t),target);
  const plan=await f.compare();
  assert.equal(plan.status,'conflict');
  assert.equal(f.right,target);
  assert.equal(plan.candidate_sha256,undefined);
  assert.equal(f.diffs.length,1);
  assert.match(f.warnings[0],/Начало \(стр. 2\)/);
  assert.equal(f.notes.length,0);
});

test('authority, stale context, changed head or owner and incorrect payloads stop before rendering',{skip:!wasm},async t=>{
  const runtimeInstance=await runtime(t);
  for (const change of ['trust','head','source','dirty','owner','draft','version','revoked','active','same','text','context']) {
    const f=ui(runtimeInstance,incoming,({cmd,result,first,calls,host,vscode})=>{
      if(cmd==='project-head' && calls.length===1 && change==='same') result.snapshot=snapshot('a');
      if(cmd==='project-head' && calls.length>1 && change==='head') result.revision++;
      if(cmd==='source-read' && change==='source') result.data=Buffer.from('changed').toString('base64');
      if(cmd==='semantic-query' && !first && change==='owner') result.semantic.identity.object.sha256=sha('changed');
      if(cmd!=='draft-get')return;
      if(change==='draft')result.receipt.revision++;
      if(change==='revoked')throw new Error('PROJECT_FORBIDDEN');
      if(change==='trust')vscode.workspace.isTrusted=false;
      if(change==='dirty')host.doc.isDirty=true;
      if(change==='version')host.doc.version++;
      if(change==='active')vscode.window.activeTextEditor=undefined;
      if(change==='context')host.views.contextVersion=()=>18;
      if(change==='text')host.doc.getText=()=>base;
    });
    await assert.rejects(f.compare(),/BSL_UPDATE_|PROJECT_FORBIDDEN|DRAFT_REVISION_MISMATCH|TRUST_REQUIRED|EDIT_BUFFER_CHANGED|INVALID_CORE_RESPONSE|CONTENT_HASH_MISMATCH/,change);
    assert.deepEqual(f.diffs,[],change);
    assert.equal(f.right,undefined,change);
    assert.equal(f.errors.length,1,change);
  }
});
