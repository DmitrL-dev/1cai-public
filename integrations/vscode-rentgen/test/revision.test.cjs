'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const {loadIndex} = require('../lib/rust-index.cjs');
const {profileConfig} = require('../lib/core.cjs');
const {createRevisionUI} = require('../lib/revision-ui.cjs');
const {createEditService} = require('../lib/edit.cjs');
const {createWorkbenchState} = require('../lib/workbench-state.cjs');
const {navigationStorage} = require('../lib/navigation-storage.cjs');

const profile = {schema:1,project_id:'11111111-1111-4111-8111-111111111111',
  core_version:'0.1.0.dev20',python:'C:\\kit\\python.exe',registry:'C:\\retained\\registry.sqlite3'};
const sha = bytes => createHash('sha256').update(bytes).digest('hex');
const original = '\ufeffПроцедура Тест()\r\nКонецПроцедуры\r\n';
const ref = {snapshot:{project_id:profile.project_id,snapshot_id:'a'.repeat(64),manifest_hash:'a'.repeat(64)},
  layer_id:'main',relative_path:'CommonModules/Пример/Ext/Module.bsl',raw_sha256:sha(original)};
const wasm = process.env.RENTGEN_TEST_WORKBENCH_WASM;
const observations = path.join(__dirname, '../../../rust/workbench-runtime/tests/fixtures/revision-observations.json');

function ui(runtime, edit = null, config = profile) {
  const commands = new Map(), notes = [], context = {subscriptions:[]};
  const doc = {version:1,isDirty:false,uri:{scheme:'rentgen-view'},getText:()=>original.slice(1).replaceAll('\r\n','\n')};
  const vscode = {workspace:{isTrusted:true},window:{activeTextEditor:{document:doc},
    showInformationMessage:(_,options)=>notes.push(options.detail),showErrorMessage:()=>{}},
    commands:{registerCommand:(name,fn)=>{commands.set(name,fn);return {dispose(){}};}}};
  const views = {contextVersion:()=>1,revisionBinding:()=>({ref})};
  const client = {source:async target=>{assert.deepEqual(target,ref);return original;}};
  const inspect = createRevisionUI(vscode,context,{config,views,edit,client,rustIndex:runtime});
  return {doc,client,views,vscode,inspect,notes,command:commands.get('rentgen.inspectRevision')};
}

test('revision profile requires independent pins and a bounded explicit target',()=>{
  const config = {...profile,workbench_wasm_sha256:'b'.repeat(64),workbench_observations_sha256:'c'.repeat(64),
    workbench_database_id:'Учебная'};
  assert.equal(profileConfig(config).workbench_database_id,'Учебная');
  assert.ok(!Object.hasOwn(profileConfig(profile),'workbench_database_id'));
  for (const change of [{workbench_database_id:'  '},{workbench_database_id:'bad\nline'},
    {workbench_database_id:'x'.repeat(1025)}, {workbench_wasm_sha256:undefined},
    {workbench_observations_sha256:'A'.repeat(64)}]) {
    assert.throws(()=>profileConfig({...config,...change}),/INVALID_EDITOR_PROFILE/);
  }
  assert.throws(()=>profileConfig({...profile,workbench_database_id:'x'}),/INVALID_EDITOR_PROFILE/);
});

test('inspect refuses lost trust, a new document, a changed context and denied reads before comparison',async()=>{
  for (const change of ['denied','trust','version','context','text','closed','active']) {
    const f=ui({compareRevision:()=>assert.fail('stale evidence reached runtime')});
    f.client.source = async ()=>{
      if (change==='denied') throw new Error('PROJECT_FORBIDDEN');
      if (change==='trust') f.vscode.workspace.isTrusted=false;
      if (change==='version') f.doc.version++;
      if (change==='closed') f.doc.isClosed=true;
      if (change==='context') f.views.contextVersion=()=>2;
      if (change==='active') f.vscode.window.activeTextEditor={document:{...f.doc}};
      return change==='text'?'changed':original;
    };
    await assert.rejects(f.command(),/TRUST_REQUIRED|PROJECT_FORBIDDEN|EDIT_BUFFER_CHANGED/);
    assert.deepEqual(f.notes,[]);
  }
  await assert.rejects(ui({}).inspect(),/WORKBENCH_RUNTIME_REQUIRED/);
});

async function runtime(t) {
  const root = await fs.mkdtemp(path.join(os.tmpdir(),'rentgen-revision-'));
  t.after(()=>fs.rm(root,{recursive:true,force:true}));
  const file = path.join(root,'workbench-observations.json');
  const bytes = await fs.readFile(wasm), observationsRaw = await fs.readFile(observations);
  await fs.writeFile(path.join(root,'workbench.wasm'),bytes);
  await fs.writeFile(file,observationsRaw);
  const config = profileConfig({...profile,workbench_wasm_sha256:sha(bytes),
    workbench_observations_sha256:sha(observationsRaw),workbench_database_id:'Учебная'});
  const engine = await loadIndex(root,sha(bytes),sha(observationsRaw));
  return {root,file,engine,config,open:(pin)=>loadIndex(root,sha(bytes),pin)};
}

test('a descriptor from Core is mandatory in the selected profile and binds before showing a receipt',
  {skip:!wasm},async t=>{
    const {engine,config}=await runtime(t);
    const f=ui(engine,null,{...config,semantic:{module_identity:true}});
    const binding={project_id:ref.snapshot.project_id,snapshot:ref.snapshot.snapshot_id,path:'main/'+ref.relative_path,
      sha256:ref.raw_sha256,source_format:'designer_xml',encoding:'xml',owner:null,
      object:{path:'main/CommonModules/Пример.xml',uuid:'22222222-2222-4222-8222-222222222222',
        sha256:'c'.repeat(64),kind:'CommonModule',name:'Пример'}};
    f.client.moduleIdentity=async target=>{assert.deepEqual(target,ref);return structuredClone(binding);};
    const valid=await f.command();
    assert.deepEqual(valid.identity,binding);
    assert.equal(valid.receipts_match,true);
    assert.equal(valid.live_verified,false);
    assert.match(f.notes[0],/Пример\.xml/);
    const joint=ui(engine,null,{...config,semantic:{module_identity:true,module_source:true}});
    joint.client.source=async()=>assert.fail('unexpected second source read');
    joint.client.moduleSource=async target=>{assert.deepEqual(target,ref);return {ref,text:original,identity:binding};};
    assert.deepEqual(await joint.command(),valid);
    joint.client.moduleSource=async()=>({ref,text:original});
    await assert.rejects(joint.command(),/SOURCE_REF_MISMATCH/);
    joint.client.moduleSource=async()=>{joint.doc.version++;return {ref,text:original,identity:binding};};
    await assert.rejects(joint.command(),/EDIT_BUFFER_CHANGED/);
    assert.equal(joint.notes.length,1);
    binding.object.uuid='22222222-2222-4222-8222-222222222223';
    const stale=await f.command();
    assert.equal(stale.build,'stale');
    assert.equal(stale.receipts_match,false);
    assert.match(f.notes[1],/UUID/);
    binding.object.name='Other';
    await assert.rejects(f.command(),/WORKBENCH_BINDING_MISMATCH/);
    f.client.moduleIdentity=async()=>null;
    await assert.rejects(f.command(),/SOURCE_REF_MISMATCH/);
    f.client.moduleIdentity=async()=>{throw new Error('PROJECT_FORBIDDEN');};
    await assert.rejects(f.command(),/PROJECT_FORBIDDEN/);
    f.client.moduleIdentity=async()=>{f.doc.version++;return binding;};
    await assert.rejects(f.command(),/EDIT_BUFFER_CHANGED/);
    assert.equal(f.notes.length,2);
  });

test('durable navigation is an explicit option with a pinned runtime',()=>{
  assert.throws(()=>profileConfig({...profile,workbench_navigation:'durable-v1'}),/INVALID_EDITOR_PROFILE/);
  const pinned={...profile,workbench_wasm_sha256:sha('pinned')};
  assert.throws(()=>profileConfig({...pinned,workbench_navigation:true}),/INVALID_EDITOR_PROFILE/);
  assert.equal(profileConfig({...pinned,workbench_navigation:'durable-v1'}).workbench_navigation,'durable-v1');
  assert.throws(()=>navigationStorage({},'/',{},{}),/INVALID_WORKBENCH_RUNTIME/);
});

test('a v2 build input pins the exact draft even if several revisions have the original bytes',
  {skip:!wasm},async t=>{
    const {engine,open,file,config,root}=await runtime(t);
    const vector=JSON.parse(await fs.readFile(path.join(path.dirname(observations),'revision-bound-draft.json')));
    const {identity,draft,snapshot_input_id,proposal_content_id}=vector.selection;
    const raw=Buffer.from(JSON.stringify(vector.observations));
    await fs.writeFile(file,raw);
    const pinned=await open(sha(raw));
    function prepare(index) {
      const f=ui(index,null,{...config,semantic:{module_identity:true,module_source:true}});
      const receipt={project_id:profile.project_id,draft_id:draft.draft_id,operation_id:draft.operation_id,
        revision:draft.revision,proposal_content_id,source_ref:ref};
      f.views.revisionBinding=()=>({ref,receipt});
      const source={ref,text:original,identity,snapshot_input_id};
      f.client.moduleSource=async()=>source;
      f.client.proposal=async()=>({receipt,proposal:{source_ref:ref,original:{raw_sha256:ref.raw_sha256},
        content_id:receipt.proposal_content_id,replacement:{raw_sha256:sha(original),
          size_bytes:Buffer.byteLength(original),base64:Buffer.from(original).toString('base64')}}});
      return {f,receipt,source};
    }
    const {f,receipt,source}=prepare(pinned);
    const exact=await f.command();
    assert.equal(exact.receipts_match,true);
    assert.equal(exact.receipt_binding,'matched');
    assert.equal(exact.live_verified,false);
    assert.equal(exact.module_input_id,vector.observations.artifact.module_input_id);
    assert.ok(f.notes[0].includes(exact.module_input_id));
    assert.match(f.notes[0],/исполнение в 1С не проверялись/);
    receipt.revision=3;
    const stale=await f.command();
    assert.equal(stale.receipts_match,false);
    assert.equal(stale.receipt_binding,'different');
    assert.match(f.notes[1],/другому входу модуля/);
    source.snapshot_input_id='d'.repeat(64);
    await assert.rejects(f.inspect(),/WORKBENCH_BINDING_MISMATCH/);
    const old=prepare(engine);
    const unbound=await old.f.command();
    assert.equal(unbound.build,'stale');
    assert.equal(unbound.database,'stale');
    assert.equal(unbound.receipts_match,false);
    assert.match(old.f.notes[0],/не указывает ревизию/);
    if(process.env.RENTGEN_TEST_OLD_REVISION_WASM) {
      const bytes=await fs.readFile(process.env.RENTGEN_TEST_OLD_REVISION_WASM);
      const legacy=await fs.readFile(observations);
      await fs.writeFile(path.join(root,'workbench.wasm'),bytes);
      await fs.writeFile(file,legacy);
      const previous=prepare(await loadIndex(root,sha(bytes),sha(legacy)));
      await assert.rejects(previous.f.inspect(),/WORKBENCH_RUNTIME_OUTDATED/);
      previous.f.views.revisionBinding=()=>({ref});
      assert.equal((await previous.f.inspect()).build,'passed');
    }
  });

function desktop(root) {
  return {env:{appName:'Workbench'},workspace:{isTrusted:true,
    workspaceFolders:[{uri:{scheme:'file',fsPath:path.join(root,'workspace')}}]}};
}
const source = {snapshot:ref.snapshot,query:'Пример',selection:{kind:'source',ref}};
const draftState = {...source,selection:{kind:'draft',draft_id:'33333333-3333-4333-8333-333333333333',revision:9}};
test('immediate reopen uses the synced record with an empty or stale host memento and a fresh runtime',
  {skip:!wasm},async t=>{
    const {engine,config,root,open}=await runtime(t);
    let old, writes=0;
    const legacy={get:()=>old,update:(_,v)=>{old=v;writes++;}};
    await createWorkbenchState(legacy,config).save(source);
    const state = (host,instance,profile=config) =>
      createWorkbenchState(navigationStorage(host,root,instance,legacy),profile);
    const first=state(desktop(root),engine);
    assert.deepEqual(await first.load(),source);
    await first.save(draftState);
    assert.equal(writes,1);
    const second=state(desktop(root),await open(undefined));
    assert.deepEqual(await second.load(),draftState);
    const files=(await fs.readdir(root)).filter(name=>name.startsWith('navigation-'));
    assert.equal(files.length,1);
    const file=path.join(root,files[0]);
    const bytes=await fs.readFile(file,'utf8');
    for(const secret of [root,config.python,config.registry,config.workbench_database_id,original]) {
      assert.ok(!bytes.includes(JSON.stringify(secret).slice(1,-1)));
    }
    const mismatch=state(desktop(root),engine,{...config,registry:'D:\\other.sqlite3'});
    await assert.rejects(mismatch.load(),/WORKBENCH_PROFILE_MISMATCH/);
    await second.clear();
    assert.equal(await state(desktop(root),engine).load(),null);
    old=undefined;
    await second.save(source);
    assert.deepEqual(await state(desktop(root),engine).load(),source);
    const other=desktop(root);
    other.workspace.workspaceFolders[0].uri.fsPath+='-other';
    assert.equal(await state(other,engine).load(),null);
    await state(other,engine).save(draftState);
    assert.deepEqual(await second.load(),source);
    const copy=await fs.readFile(file);
    for(const corrupt of [Buffer.alloc(0),Buffer.alloc(17000),Buffer.from(bytes.replace('Пример','Другое'))]){
      await fs.writeFile(file,corrupt);
      await assert.rejects(second.load(),/WORKBENCH_STATE_INVALID/);
      await assert.rejects(second.save(source),/WORKBENCH_STATE_INVALID/);
      assert.deepEqual(await fs.readFile(file),corrupt);
    }
    await fs.writeFile(file,copy);
    const link=path.join(root,'linked');
    await fs.link(file,link);
    await assert.rejects(second.load(),/WORKBENCH_STATE_INVALID/);
    await assert.rejects(second.clear(),/WORKBENCH_STATE_INVALID/);
    assert.deepEqual(await fs.readFile(link),copy);
    await fs.unlink(link);
    // The damaged record that this window read has been replaced externally.
    // A reset cannot silently remove somebody else's recovered state.
    await assert.rejects(second.clear(),/WORKBENCH_STATE_CONFLICT/);
    assert.deepEqual(await fs.readFile(file),copy);
    assert.deepEqual(await second.reload(),source);
    await second.clear();
    assert.equal(await second.load(),null);
  });

test('workspace and trust changes before publishing the file leave the previous selection intact',
  {skip:!wasm},async t=>{
    const {engine,config,root}=await runtime(t);
    const host=desktop(root),legacy={get:()=>undefined};
    const newState=runtime=>createWorkbenchState(navigationStorage(host,root,runtime,legacy),config);
    await newState(engine).save(source);
    for(const change of ['trust','workspace']) {
      const value=newState({storage(...args){
        const result=engine.storage(...args);
        if(args[0]==='save') {
          if(change==='trust') host.workspace.isTrusted=false;
          else host.workspace.workspaceFolders=[];
        }
        return result;
      }});
      await assert.rejects(value.save(draftState),/TRUST_REQUIRED|WORKBENCH_STATE_INVALID/);
      host.workspace=desktop(root).workspace;
      assert.deepEqual(await newState(engine).load(),source);
      assert.ok(!(await fs.readdir(root)).some(x=>x.endsWith('.pending')));
    }
  });

test('pinned Rust WASM compares actual Core v1 records without claiming a live observation',
  {skip:!wasm},async t=>{
    const {engine,config,file,open}=await runtime(t);
    const f=ui(engine,null,config);
    const report=await f.command();
    assert.equal(report.receipts_match,true);
    assert.equal(report.live_verified,false);
    assert.equal(report.database,'receipt_matched');
    assert.equal(report.saved_sha256,sha(original));
    assert.match(f.notes[0],/исполнение в 1С не проверялись/);
    assert.doesNotMatch(f.notes[0],/Учебная|Процедура/);
    assert.deepEqual(engine.stats(),{scans:0,hits:0});
    assert.equal((await ui(engine,null,{...config,workbench_database_id:'Другая'}).inspect()).database,'stale');
    assert.equal((await ui(engine).inspect()).database,'stale');
    const unbound=await open(undefined);
    assert.equal((await ui(unbound).inspect()).database,'unobserved');
    const bad=(await fs.readFile(file,'utf8')).replace('"schema": 1','"schema": 1, "schema": 1');
    await fs.writeFile(file,bad);
    await assert.rejects(open(config.workbench_observations_sha256),/WORKBENCH_HASH_MISMATCH/);
    await assert.rejects(ui(await open(sha(bad))).inspect(),/WORKBENCH_STATE_INVALID/);
    await fs.writeFile(file,'x'.repeat(65537));
    await assert.rejects(open(sha('x'.repeat(65537))),/INVALID_WORKBENCH_RUNTIME/);
  });

test('real working copy and exact draft bytes are separate from build and apply',
  {skip:!wasm},async t=>{
    const {engine,config,root}=await runtime(t);
    const service=createEditService({root,config,client:{source:async()=>original},trusted:()=>true});
    t.after(()=>service.dispose());
    const copy=await service.start(ref,'Рабочая копия');
    const f=ui(engine,service,config);
    f.doc.uri={scheme:'file',fsPath:copy.file};
    assert.equal((await f.inspect()).editor,'clean');
    f.doc.isDirty=true;
    f.doc.getText=()=>original+'// unsaved';
    const dirty=await f.inspect();
    assert.equal(dirty.editor,'dirty');
    assert.equal(dirty.receipts_match,false);
    assert.equal(dirty.database,'receipt_matched');
    f.doc.isDirty=false;
    await assert.rejects(f.inspect(),/EDIT_BUFFER_CHANGED/);
    const bytes=Buffer.from(f.doc.getText());
    await fs.writeFile(copy.file,bytes);
    assert.equal((await f.inspect()).editor,'modified');
    const read = f.client.source;
    f.client.source = async target => {
      await fs.writeFile(copy.file, 'external change');
      return read(target);
    };
    await assert.rejects(f.inspect(),/EDIT_BUFFER_CHANGED/);
    f.client.source = read;
    const receipt={project_id:profile.project_id,draft_id:copy.draft_id,revision:1,
      operation_id:'33333333-3333-4333-8333-333333333333',proposal_content_id:'f'.repeat(64),source_ref:ref};
    const proposal={source_ref:ref,content_id:receipt.proposal_content_id,original:{raw_sha256:ref.raw_sha256},
      replacement:{size_bytes:bytes.length,base64:bytes.toString('base64'),raw_sha256:sha(bytes)}};
    f.views.revisionBinding=()=>({ref,receipt});
    f.doc.uri={scheme:'rentgen-view'};
    f.client.proposal=async()=>({receipt,proposal});
    const saved=await f.inspect();
    assert.equal(saved.save_operation_id,receipt.operation_id);
    assert.equal(saved.build,'stale');
    assert.equal(saved.saved_sha256,sha(bytes));
    f.client.proposal=async()=>({receipt:{...receipt,revision:2},proposal});
    await assert.rejects(f.inspect(),/DRAFT_REVISION_MISMATCH/);
    proposal.replacement.raw_sha256=ref.raw_sha256;
    f.client.proposal=async()=>({receipt,proposal});
    await assert.rejects(f.inspect(),/CONTENT_HASH_MISMATCH/);
});
