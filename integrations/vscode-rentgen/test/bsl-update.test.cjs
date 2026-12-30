'use strict';
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const {createClient} = require('../lib/core.cjs');
const {createBslUpdate} = require('../lib/bsl-update.cjs');
const {createGitBase} = require('../lib/git-base.cjs');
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
const gitConfig={repository:'C:\\Repo',executable:'C:\\Kit\\git.exe',sha256:'6'.repeat(64)};
const pins=width=>({base_commit:'1'.repeat(width),tip_commit:'2'.repeat(width)});
function digestObject(value) {
  const keys=new Set();
  JSON.stringify(value,(key,v)=>{keys.add(key);return v;});
  return sha(JSON.stringify(value,[...keys].sort()));
}
function observation(args) {
  const arg=key=>args[args.indexOf(key)+1];
  const commit=arg('--base-commit'), tip=arg('--tip-commit');
  const entry=(c,id)=>({snapshot:snapshot(c),commit:id,object_format:id.length===40?'sha1':'sha256',
    tree:'e'.repeat(id.length),source_digest:sha(c),files:7,git_metadata_files:id.length===40?1:0,
    tree_entries_outside_snapshot:2,tree_entries_outside_layers:3});
  const value={schema:1,scope:'retained-git-base-v1',project_id,git_sha256:gitConfig.sha256,merge_base:commit,
    head:{project_id,source_revision:1,revision:15,snapshot:snapshot('b')},base:entry('a',commit),upstream:entry('b',tip),
    git_ancestry_verified:true,capture_origin_verified:false,vendor_verified:false,full_tree_verified:false,
    write_allowed:false,live_verified:false};
  if (args.includes('--draft-commit')) {
    assert.equal(arg('--draft-id'),receipt.draft_id);
    assert.equal(arg('--revision'),String(receipt.revision));
    for(const side of [value.base,value.upstream]) {
      side.tree_entries_outside_snapshot=0;
      side.tree_entries_outside_layers=0;
    }
    Object.assign(value,{schema:2,scope:'retained-git-merge-base-v2',tracked_files_verified:true,current:{
      commit:arg('--draft-commit'),object_format:value.base.object_format,tree:'4'.repeat(commit.length),
      files:value.base.files,source_ref_sha256:digestObject(before),proposal_content_id:receipt.proposal_content_id,
      draft:{draft_id:receipt.draft_id,revision:receipt.revision,operation_id:receipt.operation_id,sha256:sha(current)}}});
  }
  value.evidence_id=digestObject(value);
  return value;
}
function ui(rustIndex, upstream=incoming, beforeReturn=()=>{}, joint=false, git=false) {
  const config={...cfg,semantic:{...cfg.semantic,...(joint?{module_source:true}:{}),...(git?{git_base:gitConfig}:{})}};
  const calls=[],diffs=[],errors=[],notes=[],warnings=[],context={subscriptions:[]};
  const document={uri:{scheme:'rentgen-view',authority:'draft'},version:1,getText:()=>display(current)};
  const host={doc:document,views:{revisionBinding:()=>({ref:before,receipt}),contextVersion:()=>17,
    selectedSnapshot:()=>before.snapshot}};
  class EventEmitter {
    listeners=new Set();
    event=fn=>{this.listeners.add(fn);return {dispose:()=>this.listeners.delete(fn)};};
    fire(value){for(const fn of this.listeners)fn(value);}
    dispose(){this.listeners.clear();}
  }
  class CancellationTokenSource {
    token={isCancellationRequested:false};
    cancel(){this.token.isCancellationRequested=true;}
    dispose(){}
  }
  const opened=new EventEmitter(),changed=new EventEmitter(),closed=new EventEmitter(),refresh=[];
  const vscode={EventEmitter,CancellationTokenSource,Uri:{from:v=>v},window:{activeTextEditor:{document},
    showErrorMessage:msg=>errors.push(msg),showInformationMessage:msg=>notes.push(msg),showWarningMessage:msg=>warnings.push(msg)},
    commands:{registerCommand(name,fn){
        if(name==='rentgen.previewBslUpdate') host.compare=fn;
        else if(name==='rentgen.previewBslWithGit') host.prove=fn;
        else if(name==='rentgen.resolveBslWithGit') host.resolveGit=fn;
        else if(name==='rentgen.verifyGitBase') host.verify=fn;
        else if(name==='rentgen.reviewGitPlan') host.review=fn;
        else if(name==='rentgen.returnToGitPlan') host.back=fn;
        else {assert.equal(name,'rentgen.resolveBslUpdate');host.resolve=fn;}
        return {dispose(){}};
      },
      executeCommand(name,...args){assert.equal(name,'vscode.diff');diffs.push(args);}},
    workspace:{isTrusted:true,textDocuments:[],onDidOpenTextDocument:opened.event,
      onDidChangeTextDocument:changed.event,onDidCloseTextDocument:closed.event,
      registerTextDocumentContentProvider(scheme,p){assert.equal(scheme,'rentgen-bsl-update');host.provider=p;return {dispose(){}};},
      async openTextDocument(uri){
        const get=host.provider.provideTextDocumentContent;
        for(const bad of [{query:'other'},{fragment:'other'},{authority:'other'},{path:'/other'}])
          assert.throws(()=>get({...uri,...bad}),/UNKNOWN_VIEW_HANDLE/);
        const text=get(uri);
        assert.throws(()=>get(uri),/UNKNOWN_VIEW_HANDLE/);
        host.right=text;
        const doc={uri,isClosed:false,text:display(text),getText:()=>doc.text,lineAt:()=>({text:doc.text}),
          get lineCount(){return doc.text.split('\n').length;}};
        if(host.beforeOpen)await host.beforeOpen();
        vscode.workspace.textDocuments.push(doc);
        opened.fire(doc);
        return doc;
      }}};
  const client=createClient(config,{trusted:()=>vscode.workspace.isTrusted,execute:async(exe,args)=>{
    assert.equal(exe,cfg.python);
    const cmd=args[3], selected=args[args.indexOf('--snapshot')+1];
    calls.push(cmd);
    if(host.denied)return {code:1,stdout:Buffer.from(JSON.stringify({error:{code:host.denied}}))};
    const first=selected===before.snapshot.snapshot_id, item=first?before:ref('b',upstream);
    let result;
    if(cmd==='project-head') result={project_id,source_revision:1,revision:15,snapshot:snapshot('b')};
    else if(cmd==='snapshot-git-base') result={git_base:observation(args)};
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
  const gitBase=createGitBase(vscode,context,{config,client,views:host.views,rustIndex});
  const ready=createBslUpdate(vscode,context,{config,client,views:host.views,rustIndex,gitBase});
  if(ready)host.provider.onDidChange(uri=>refresh.push(uri));
  async function refuse(code='PROJECT_FORBIDDEN') {
    host.denied=code;
    try {await assert.rejects(client.head(),{message:code});}
    finally {delete host.denied;}
  }
  return Object.assign(host,{vscode,calls,diffs,errors,notes,warnings,ready,context,refuse,refresh,opened,changed,closed});
}

test('the same Git proof describes a selection or accompanies a concrete read-only BSL plan',{skip:!wasm},async t=>{
  const engine=await runtime(t);
  const plain=ui(engine,incoming,undefined,true);
  const control=await plain.compare();
  assert.equal(plain.verify,undefined);
  assert.equal(plain.prove,undefined);
  assert.equal(plain.back,undefined);
  for (const width of [40,64]) {
    const f=ui(engine,incoming,undefined,true,true), ids=pins(width);
    assert.equal(typeof f.back,'function');
    const prompts=Object.values(ids);
    f.vscode.window.showInputBox=async()=>prompts.shift();
    const selection=await f.verify();
    assert.equal(selection.correlation.plan_id,null);
    assert.equal(selection.git_base.git_ancestry_verified,true);
    assert.deepEqual(f.calls,['project-head','snapshot-git-base','project-head']);
    const request=f.prove(ids);
    ids.tip_commit=ids.base_commit;
    const result=await request;
    assert.deepEqual(result.plan,control);
    assert.equal(result.plan.ancestry_verified,false);
    assert.equal(result.git_base.vendor_verified,false);
    assert.equal(result.git_base.write_allowed,false);
    assert.equal(result.correlation.plan_id,control.plan_id);
    assert.equal(result.correlation.evidence_id,selection.git_base.evidence_id);
    assert.equal(result.correlation.evidence_id,result.git_base.evidence_id);
    assert.equal(result.git_base.base.git_metadata_files,width===40?1:0);
    assert.notEqual(result.correlation.comparison_id,selection.correlation.comparison_id);
    assert.equal(f.calls.length,10);
    assert.match(f.diffs[0][2],/Git 111111111111 → 222222222222/);
    assert.equal(f.right,plain.right);
    assert.doesNotMatch(JSON.stringify(result),/комментарий|C:\\\\/);
  }
});

test('a third commit is specific to the saved BSL plan and survives an interactive decision',{skip:!wasm},async t=>{
  const engine=await runtime(t), target=incoming.replace('X = 1','X = 3');
  for(const width of [40,64]) {
    const ids={...pins(width),draft_commit:'3'.repeat(width)};
    const f=ui(engine,target,undefined,true,true);
    await assert.rejects(f.verify(ids),/GIT_BASE_INVALID/);
    assert.equal(f.calls.length,0);
    const preview=await f.prove(ids);
    assert.equal(preview.git_base.current.draft.operation_id,receipt.operation_id);
    assert.equal(preview.correlation.scope,'git-merge-selection-v2');
    assert.equal(preview.plan.ancestry_verified,false);
    assert.equal(preview.plan.status,'conflict');
    assert.match(f.diffs[0][2],/333333333333/);
    const prompts=Object.values(ids);
    f.vscode.window.showInputBox=async()=>prompts.shift();
    f.vscode.window.showQuickPick=async items=>items[2];
    const resolved=await f.resolveGit();
    assert.equal(prompts.length,0);
    assert.equal(f.calls.filter(c=>c==='snapshot-git-base').length,3);
    assert.equal(resolved.correlation.evidence_id,preview.correlation.evidence_id);
    assert.notEqual(resolved.correlation.comparison_id,preview.correlation.comparison_id);
    assert.equal(resolved.plan.write_allowed,false);
    assert.equal(f.right,target);
    assert.match(f.notes.at(-1),/333333333333/);
    const cancel=ui(engine,target,undefined,true,true);
    const partial=Object.values(pins(width));
    cancel.vscode.window.showInputBox=async()=>partial.shift();
    assert.equal(await cancel.prove(),undefined);
    assert.deepEqual(cancel.calls,[]);
  }
});

test('a third Git side cannot be omitted, replaced or supplied through a picker argument',{skip:!wasm},async t=>{
  const engine=await runtime(t), ids={...pins(40),draft_commit:'3'.repeat(40)};
  for (const bad of [{...ids,draft_id:receipt.draft_id},{...ids,draft_commit:ids.tip_commit},
    {...ids,draft_commit:'HEAD'},{...ids,draft_commit:null},{...ids,draft_commit:'3'.repeat(64)}]) {
    const f=ui(engine,incoming,undefined,true,true);
    await assert.rejects(f.prove(bad),/GIT_BASE_INVALID/);
    assert.deepEqual(f.calls,[]);
  }
  for(const downgrade of [true,false]) {
    const f=ui(engine,incoming,({cmd,result})=>{
      if(cmd!=='snapshot-git-base')return;
      if(downgrade)result.git_base=observation(['--base-commit',ids.base_commit,'--tip-commit',ids.tip_commit]);
      else {
        const value=result.git_base;
        value.current.draft.revision++;
        delete value.evidence_id;
        value.evidence_id=digestObject(value);
      }
    },true,true);
    await assert.rejects(f.prove(ids),/GIT_BASE_MISMATCH/);
    assert.deepEqual(f.diffs,[]);
  }
});

test('a Git conflict choice is bound to the same history before and after the picker',{skip:!wasm},async t=>{
  const engine=await runtime(t), target=incoming.replace('X = 1','X = 3');
  assert.equal(ui(engine,target,undefined,true).resolveGit,undefined);
  const prior=await ui(engine,target,undefined,true,true).prove(pins(40));
  const request={schema:1,conflict_plan_id:prior.plan.plan_id,choices:[{index:0,side:'upstream'}]};
  for (const interactive of [true,false]) {
    const f=ui(engine,target,undefined,true,true);
    const prompts=[...Object.values(pins(40)),''];
    f.vscode.window.showInputBox=async()=>prompts.shift();
    f.vscode.window.showQuickPick=async items=>{
      assert.equal(f.calls.filter(c=>c==='snapshot-git-base').length,1);
      return items[2];
    };
    const decisions=structuredClone(request);
    const pending=interactive?f.resolveGit():f.resolveGit(pins(40),decisions);
    decisions.choices[0].side='current';
    const result=await pending;
    assert.deepEqual(result.plan.resolution,request);
    assert.equal(f.calls.filter(c=>c==='snapshot-git-base').length,interactive?2:1);
    assert.equal(result.correlation.plan_id,result.plan.plan_id);
    assert.equal(result.correlation.evidence_id,prior.correlation.evidence_id);
    assert.notEqual(result.correlation.comparison_id,prior.correlation.comparison_id);
    assert.equal(result.plan.write_allowed,false);
    assert.equal(f.right,target);
    assert.equal(f.diffs.length,1);
  }
  let count=0;
  const changed=ui(engine,target,({cmd,result})=>{
    if(cmd!=='snapshot-git-base'||++count!==2)return;
    const report=result.git_base;
    report.upstream.source_digest=sha('changed catalog');
    delete report.evidence_id;
    const keys=new Set();
    JSON.stringify(report,(key,v)=>{keys.add(key);return v;});
    report.evidence_id=sha(JSON.stringify(report,[...keys].sort()));
  },true,true);
  changed.vscode.window.showQuickPick=async items=>items[1];
  await assert.rejects(changed.resolveGit(pins(40)),/GIT_BASE_MISMATCH/);
  assert.equal(count,2);
  assert.deepEqual(changed.diffs,[]);
  const cancel=ui(engine,target,undefined,true,true);
  cancel.vscode.window.showQuickPick=async()=>undefined;
  assert.equal(await cancel.resolveGit(pins(40)),undefined);
  assert.deepEqual(cancel.diffs,[]);
});

test('Git cancellation, stale versions, revocation or a mismatched proof cannot display a diff',{skip:!wasm},async t=>{
  const engine=await runtime(t);
  for (const command of ['verify','prove']) {
    for (const values of [[],[pins(40).base_commit]]) {
      const f=ui(engine,incoming,undefined,true,true);
      f.vscode.window.showInputBox=async()=>values.shift();
      assert.equal(await f[command](),undefined);
      assert.deepEqual(f.calls,[]);
      assert.deepEqual(f.errors,[]);
    }
    for (const change of ['trust','denied','evidence','head','context','git','disposed']) {
      const f=ui(engine,incoming,({cmd,result,host,vscode,calls})=>{
        if (cmd==='project-head' && calls.includes('snapshot-git-base') && change==='head') result.revision++;
        if (cmd!=='snapshot-git-base') return;
        if (change==='denied') throw new Error('PROJECT_FORBIDDEN');
        if (change==='trust') vscode.workspace.isTrusted=false;
        if (change==='context') host.views.contextVersion=()=>19;
        if (change==='evidence') result.git_base.base.files++;
        if (change==='git') result.git_base.upstream.commit='3'.repeat(40);
        if (change==='disposed') host.context.subscriptions.forEach(x=>x.dispose());
      },true,true);
      await assert.rejects(f[command](pins(40)),/HEAD_CONFLICT|PROJECT_FORBIDDEN|TRUST_REQUIRED|EDIT_BUFFER_CHANGED|GIT_BASE_MISMATCH/);
      assert.deepEqual(f.diffs,[]);
      assert.deepEqual(f.notes,[]);
      assert.equal(f.right,undefined);
    }
  }
});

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

const withheld='Документ недоступен. После восстановления доступа откройте его заново.';
test('a denied Core read withdraws old comparisons without consuming a fresh delivery',{skip:!wasm},async t=>{
  const f=ui(await runtime(t));
  const get=f.provider.provideTextDocumentContent;
  const models=f.vscode.workspace.textDocuments;
  await f.compare();
  await f.compare();
  const [old,dirty]=models;
  // A language change must not orphan a still-open comparison.
  f.closed.fire(old);
  f.opened.fire(old);
  dirty.isDirty=true;
  const original=dirty.getText();
  const alias={...old.uri,path:'/different.bsl'};
  models.push({uri:alias},{uri:{...old.uri,scheme:'file'}});
  await f.refuse('SNAPSHOT_NOT_FOUND');
  assert.deepEqual(f.refresh,[]);
  await f.refuse();
  assert.deepEqual(f.refresh,[old.uri]);
  assert.equal(dirty.getText(),original);
  assert.throws(()=>get(dirty.uri),/UNKNOWN_VIEW_HANDLE/);
  assert.throws(()=>get(alias),/UNKNOWN_VIEW_HANDLE/);
  const reads=f.calls.length;
  old.text=get(f.refresh.shift());
  assert.equal(old.getText(),withheld);
  f.changed.fire({document:old});
  assert.deepEqual(f.refresh,[]);
  assert.equal(f.calls.length,reads);
  const open=f.vscode.workspace.openTextDocument;
  f.vscode.workspace.openTextDocument=uri=>{
    assert.equal(get(old.uri),withheld);
    return open(uri);
  };
  await f.compare();
  const fresh=models.at(-1);
  assert.notEqual(fresh.uri.authority,old.uri.authority);
  assert.equal(fresh.getText(),original);
  assert.throws(()=>get(fresh.uri),/UNKNOWN_VIEW_HANDLE/);
  dirty.isDirty=false;
  f.changed.fire({document:dirty});
  assert.deepEqual(f.refresh,[dirty.uri]);
  assert.equal(get(f.refresh[0]),withheld);
  f.closed.fire({uri:alias});
  assert.equal(get(old.uri),withheld);
  old.isClosed=true;
  f.closed.fire(old);
  assert.throws(()=>get(old.uri),/UNKNOWN_VIEW_HANDLE/);
});

test('refusal during delivery, model publication or diff suppresses late results',{skip:!wasm},async t=>{
  const engine=await runtime(t);
  for(const when of ['pending','open','diff']) {
    const f=ui(engine);
    if(when==='pending')f.vscode.workspace.openTextDocument=async uri=>{
      await f.refuse();
      f.provider.provideTextDocumentContent(uri);
    };
    if(when==='open')f.beforeOpen=()=>f.refuse('PROJECT_ACCESS_UNAVAILABLE');
    if(when==='diff')f.vscode.commands.executeCommand=async name=>{
      assert.equal(name,'vscode.diff');
      await f.refuse();
    };
    await assert.rejects(f.compare(),{message:when==='pending'?'UNKNOWN_VIEW_HANDLE':'PROJECT_ACCESS_UNAVAILABLE'});
    assert.deepEqual(f.notes,[]);
    assert.deepEqual(f.diffs,[]);
    if(when==='pending')assert.deepEqual(f.refresh,[]);
    else {
      const [model]=f.vscode.workspace.textDocuments;
      assert.deepEqual(f.refresh,[model.uri]);
      assert.equal(f.provider.provideTextDocumentContent(model.uri),withheld);
    }
  }
});

test('revocation cancels a conflict picker with source hints and ignores a late choice',{skip:!wasm},async t=>{
  const f=ui(await runtime(t),base.replace('X = 1','X = 3'));
  f.vscode.window.showQuickPick=async (items,options,token)=>{
    assert.match(items[1].description,/X = 100/);
    assert.equal(token.isCancellationRequested,false);
    await f.refuse();
    assert.equal(token.isCancellationRequested,true);
    return items[1];
  };
  await assert.rejects(f.resolve(),/PROJECT_ACCESS_UNAVAILABLE/);
  assert.deepEqual(f.diffs,[]);
  assert.equal(f.right,undefined);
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
    assert.equal(old.resolve,undefined);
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

test('manual conflict choice rereads exact sources and displays a checked immutable result',{skip:!wasm},async t=>{
  const engine=await runtime(t);
  const target=incoming.replace('X = 1','X = 3');
  for (const [mode,side] of [[true,'current'],[false,'upstream']]) {
    const f=ui(engine,target,undefined,mode);
    let shown=0;
    f.vscode.window.showQuickPick=async(items,options)=>{
      shown++;
      assert.equal(items[0].side,undefined);
      assert.match(options.title,/Начало .*1 из 1/);
      assert.match(items[1].label,/черновика v3/);
      assert.match(items[2].label,/снимка bbbbbbbbbbbb/);
      assert.equal(items[1].description,'Стр. 2 · X = 100;');
      assert.equal(items[2].description,'Стр. 2 · X = 3;');
      assert.match(items[1].detail,/Строк в теле — 2 /);
      assert.match(items[2].detail,/Строк в теле — 1 /);
      assert.match(items[1].detail,/[0-9a-f]{64}/);
      await assert.rejects(f.compare(),/BSL_UPDATE_BUSY/);
      return items.find(i=>i.side===side);
    };
    const plan=await f.resolve();
    assert.equal(shown,1);
    assert.equal(plan.scope,'bsl-body-resolution-v1');
    assert.doesNotMatch(JSON.stringify(plan),/X = |Стр\.|комментарий/);
    assert.equal(plan.status,'preview');
    assert.equal(plan.write_allowed,false);
    assert.equal(plan.live_verified,false);
    assert.equal(plan.ancestry_verified,false);
    assert.deepEqual(plan.resolution.choices,[{index:0,side}]);
    assert.equal(plan.changes[0].conflict_index,0);
    assert.equal(plan.changes[1].conflict_index,undefined);
    assert.equal(plan.changes[1].action,'take_upstream');
    assert.equal(f.right,side==='current'?current.replace('Return 2','Return 22'):target);
    assert.equal(plan.candidate_sha256,sha(f.right));
    assert.equal(f.diffs.length,1);
    assert.throws(()=>f.provider.provideTextDocumentContent(f.diffs[0][1]),/UNKNOWN_VIEW_HANDLE/);
    const cycle=mode?['project-head','module-source','module-source','draft-get','project-head']:
      ['project-head','source-read','semantic-query','source-read','semantic-query','draft-get','project-head'];
    assert.deepEqual(f.calls,[...cycle,...cycle]);
  }
});

test('picker never reads beyond a shorter body or renders control characters as labels',{skip:!wasm},async t=>{
  const engine=await runtime(t);
  const target=base.replace('X = 1;','X = 100;');
  const long=target.replace('X = 100;', 'X = 100;\r\n    // $(warning) \u202e'+ 'я'.repeat(200));
  for(const [text,expected] of [[target,'Конец тела'],[long,'Стр. 3 · // ＄(warning) �']]) {
    const f=ui(engine,text,undefined,true);
    f.vscode.window.showQuickPick=async items=>{
      assert.equal(items[1].description,'Стр. 3 · // комментарий');
      const shown=items[2].description;
      assert.ok(shown.startsWith(expected));
      assert.doesNotMatch(shown,/КонецПроцедуры|\$\(|\u202e|\r|\n/);
      assert.ok(shown.length<102);
      if (text===long) assert.ok(shown.endsWith('…'));
      else assert.equal(shown,expected);
      return items[0];
    };
    assert.equal(await f.resolve(),undefined);
    assert.deepEqual(f.diffs,[]);
  }
});

test('cancel and scope changes at the decision prompt produce no partial preview',{skip:!wasm},async t=>{
  const engine=await runtime(t),target=incoming.replace('X = 1','X = 77');
  for (const why of ['cancel','escape','stale','trust','dirty','head','revision','revoke','owner','forged']) {
    let answered=false;
    const f=ui(engine,target,({cmd,first,result})=>{
      if (!answered) return;
      if(why==='head' && cmd==='project-head') result.revision++;
      if(why==='revision' && cmd==='draft-get') result.receipt.revision++;
      if(why==='revoke' && cmd==='module-source') throw new Error('PROJECT_FORBIDDEN');
      if(why==='owner' && cmd==='module-source' && !first) result.module_source.identity.object.sha256=sha('changed');
    },true);
    f.vscode.window.showQuickPick=async items=>{
      answered=true;
      if(why==='cancel') return items[0];
      if(why==='escape') return undefined;
      if(why==='stale') f.views.contextVersion=()=>99;
      if(why==='trust') f.vscode.workspace.isTrusted=false;
      if(why==='dirty') f.doc.isDirty=true;
      if(why==='forged') return {side:'other'};
      return items[1];
    };
    if(why==='escape'||why==='cancel') {
      assert.equal(await f.resolve(),undefined);
      assert.deepEqual(f.errors,[]);
      assert.equal(f.calls.length,5);
    } else {
      const expected={stale:'EDIT_BUFFER_CHANGED',trust:'TRUST_REQUIRED',dirty:'EDIT_BUFFER_CHANGED',
        head:'BSL_UPDATE_STALE_DECISION',revision:'DRAFT_REVISION_MISMATCH',revoke:'PROJECT_FORBIDDEN',
        owner:'BSL_UPDATE_IDENTITY_CHANGED',forged:'BSL_UPDATE_DECISION'};
      await assert.rejects(f.resolve(),{message:expected[why]});
    }
    assert.ok(answered);
    assert.deepEqual(f.diffs,[]);
    assert.equal(f.right,undefined);
  }
});

test('supplied read-only choices require the exact prior plan and are owned before any I/O',{skip:!wasm},async t=>{
  const engine=await runtime(t),target=base.replace('X = 1','X = 3');
  const conflict=await ui(engine,target).compare();
  const request={schema:1,conflict_plan_id:conflict.plan_id,choices:[{index:0,side:'current'}]};
  const f=ui(engine,target,undefined,true);
  const running=f.resolve(request);
  request.choices[0].side='upstream';
  const plan=await running;
  assert.equal(f.right,current);
  assert.equal(plan.resolution.choices[0].side,'current');
  assert.equal(f.calls.length,5);
  assert.doesNotMatch(JSON.stringify(plan),/комментарий/);
  for(const [change,code] of [[{schema:2},'DECISION'],[{conflict_plan_id:sha('other')},'STALE_DECISION'],
    [{choices:[]},'DECISION'],[{choices:[{index:0,side:'both'}]},'DECISION'],[{write_allowed:true},'DECISION'],
    [{extra:'a'.repeat(16384)},'LIMIT']]) {
    const other=ui(engine,target);
    await assert.rejects(other.resolve({...request,...change}),{message:'BSL_UPDATE_'+code});
    assert.deepEqual(other.diffs,[]);
  }
  const clean=ui(engine);
  await assert.rejects(clean.resolve(),/BSL_UPDATE_NO_CONFLICT/);
  assert.deepEqual(clean.diffs,[]);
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
