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
  const {revisionStatus:inspect,compareRetainedInputs:compare,discardPlan} = createRevisionUI(vscode,context,{config,views,edit,client,rustIndex:runtime});
  return {doc,client,views,vscode,inspect,notes,compare,discardPlan,command:commands.get('rentgen.inspectRevision'),
    breakpoints:commands.get('rentgen.compareBreakpoints'),
    verifyCommand:commands.get('rentgen.verifyRetainedInputs'),compareCommand:commands.get('rentgen.compareRetainedInputs')};
}

test('a captured session requires independent pins, a database and an exact target',async()=>{
  const {target}=JSON.parse(await fs.readFile(path.join(path.dirname(observations),'breakpoint-session.json')));
  const pin={...profile,workbench_wasm_sha256:'d'.repeat(64),workbench_database_id:'Учебная',
    semantic:{module:'C:\\kit\\_rentgen_semantic.pyd',cache:'C:\\cache',sha256:'f'.repeat(64),module_identity:true},
    workbench_observations_sha256:'c'.repeat(64),workbench_debug:{target,sha256:'b'.repeat(64)}};
  const value=profileConfig(pin);
  assert.ok(Object.isFrozen(value.workbench_debug.target));
  assert.deepEqual(value.workbench_debug,pin.workbench_debug);
  for (const k of ['workbench_database_id','workbench_observations_sha256','semantic','workbench_wasm_sha256']) {
    const candidate={...pin};
    delete candidate[k];
    assert.throws(()=>profileConfig(candidate),/INVALID_EDITOR_PROFILE/);
  }
  for (const update of [{sha256:''},{path:'untrusted'},{target:null},{target:{...target,connection_id:'7'}},
    {target:{...target,other:true}}]) {
    assert.throws(()=>profileConfig({...pin,workbench_debug:{...pin.workbench_debug,...update}}),/INVALID_EDITOR_PROFILE/);
  }
  await assert.rejects(ui({compareRevision(){}}).breakpoints(),/BREAKPOINT_REPLAY_UNAVAILABLE/);
});

test('the active document, verified bytes and pinned session agree before reporting a historical location',
  {skip:!wasm},async t=>{
    const {root,file,config}=await runtime(t);
    const v=JSON.parse(await fs.readFile(path.join(path.dirname(observations),'breakpoint-session.json')));
    const sessionFile=path.join(root,'workbench-debug.json');
    const saved=Buffer.from(JSON.stringify(v.observations)),session=Buffer.from(JSON.stringify(v.trace));
    const pin={target:v.target,sha256:sha(session)};
    const open=(debug=pin)=>loadIndex(root,config.workbench_wasm_sha256,sha(saved),debug);
    await fs.writeFile(file,saved);
    await fs.writeFile(sessionFile,session);
    const engine=await open();
    const {identity,snapshot_input_id,draft,proposal_content_id,source_set}=v.selection;
    function prepare(index,combined=true) {
      const f=ui(index,null,{...config,semantic:{module_identity:true,module_source:combined},workbench_debug:pin});
      const receipt={project_id:profile.project_id,draft_id:draft.draft_id,operation_id:draft.operation_id,
        revision:draft.revision,proposal_content_id,source_ref:ref};
      f.views.revisionBinding=()=>({ref,receipt});
      const source={ref,text:original,identity,snapshot_input_id,source_set,verification:v.verification};
      f.client.moduleSource=async(r,s,options)=>{
        assert.deepEqual(r,ref);assert.equal(s,undefined);assert.deepEqual(options,{verifyInputs:true});
        return source;
      };
      f.client.moduleIdentity=async(r,notify,options)=>{
        assert.deepEqual(r,ref);assert.deepEqual(options,{verifyInputs:true});
        notify(snapshot_input_id,source_set,v.verification);
        return identity;
      };
      f.client.proposal=async()=>({receipt,proposal:{source_ref:ref,original:{raw_sha256:ref.raw_sha256},
        content_id:receipt.proposal_content_id,replacement:{raw_sha256:sha(original),
          size_bytes:Buffer.byteLength(original),base64:Buffer.from(original).toString('base64')}}});
      return {f,source,receipt};
    }
    for (const combined of [true,false]) {
      const {f,receipt}=prepare(engine,combined);
      const report=await f.breakpoints();
      assert.equal(report.live_verified,false);
      assert.equal(report.write_allowed,false);
      assert.deepEqual(report.points.map(p=>p.state),['bound','rejected','pending']);
      assert.equal(report.points[0].requested.line,1);
      assert.equal(report.points[0].resolved.line,2);
      assert.ok(Object.isFrozen(report.points[0].resolved));
      assert.match(f.notes[0],/Привязана → стр\. 2/);
      assert.match(f.notes[0],/Отклонена · Нет исполняемого кода/);
      assert.match(f.notes[0],/Нет подтверждения/);
      assert.match(f.notes[0],/Текущее исполнение на платформе не проверялось/);
      receipt.revision=2;
      const stale=await f.breakpoints();
      assert.ok(stale.points.every(p=>p.state==='stale'&&!p.resolved));
      assert.match(f.notes[1],/Изменилась версия/);
    }
    const other=await open({...pin,target:{...v.target,connection_id:profile.project_id}});
    const moved=await prepare(other).f.breakpoints();
    assert.equal(moved.mismatch,'connection_changed');
    assert.ok(moved.points.every(p=>p.state==='stale'));
    for (const fault of ['text','proof','source','version','access','trust']) {
      const {f,source}=prepare(engine);
      if (fault==='text') source.text+=' ';
      if (fault==='proof') delete source.verification;
      if (fault==='source') f.client.moduleSource=async()=>{throw new Error('PROJECT_FORBIDDEN');};
      if (fault==='version') f.client.moduleSource=async()=>{f.doc.version++;return source;};
      if (fault==='access') f.client.proposal=async()=>{throw new Error('PROJECT_FORBIDDEN');};
      if (fault==='trust') f.vscode.workspace.isTrusted=false;
      await assert.rejects(f.breakpoints(),/WORKBENCH_BINDING_MISMATCH|RETAINED_INPUTS_UNAVAILABLE|EDIT_BUFFER_CHANGED|PROJECT_FORBIDDEN|TRUST_REQUIRED/);
      assert.deepEqual(f.notes,[]);
    }
    const dup=Buffer.from(session.toString().replace('"schema":1','"schema":1,"schema":1'));
    await fs.writeFile(sessionFile,dup);
    await assert.rejects(open(),/WORKBENCH_HASH_MISMATCH/);
    const invalid=await open({...pin,sha256:sha(dup)});
    await assert.rejects(prepare(invalid).f.breakpoints(),/WORKBENCH_STATE_INVALID/);
    assert.equal((await prepare(engine).f.breakpoints()).points[0].state,'bound');
    if (process.env.RENTGEN_TEST_V2_REVISION_WASM) {
      const old=await fs.readFile(process.env.RENTGEN_TEST_V2_REVISION_WASM);
      await fs.writeFile(path.join(root,'workbench.wasm'),old);
      await assert.rejects(loadIndex(root,sha(old),sha(saved),pin),/WORKBENCH_RUNTIME_OUTDATED/);
    }
  });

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
    assert.match(f.notes[0],/Текущее состояние базы и исполнение на платформе не проверялись/);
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

function canonicalId(row) {
  return sha(JSON.stringify(row,(_,v)=>v && typeof v==='object' && !Array.isArray(v)
    ? Object.fromEntries(Object.keys(v).sort().map(k=>[k,v[k]])) : v));
}

test('verify retained inputs binds the fresh Core read to exact saved bytes and discards stale responses',
  {skip:!wasm},async t=>{
    const {config,engine}=await runtime(t);
    const {selection}=JSON.parse(await fs.readFile(path.join(path.dirname(observations),'revision-bound-draft.json')));
    const {identity,snapshot_input_id,draft,proposal_content_id}=selection;
    const set={schema:1,scope:'retained-sources-v1',layers:2,files:5,other_bytes:812,
      other_sha256:'a'.repeat(64),snapshot_input_id};
    const source_set={...set,source_set_id:canonicalId(set)};
    const proof={schema:1,scope:'verified-retained-sources-v1',files:5,source_set_id:source_set.source_set_id,
      module_bytes:Buffer.byteLength(original),bytes:812+Buffer.byteLength(original),write_allowed:false,live_verified:false};
    const receipt={project_id:profile.project_id,draft_id:draft.draft_id,operation_id:draft.operation_id,
      revision:draft.revision,proposal_content_id,source_ref:ref};
    for (const joint of [true,false]) {
      for (const stage of ['saved','draft','dirty','denied','stale','lost','trust','old','bytes','file','switched']) {
        const working=stage==='dirty'||stage==='file';
        const bound={ref,receipt,text:original,working:{disk_sha256:sha(original),save_unresolved:working}};
        let checks=0;
        const f=ui(engine,{revision:async()=>++checks===2&&stage==='file'?{...bound,text:''}:bound},
          {...config,semantic:{module_source:joint,module_identity:true}});
        const replacement='// Проверенный черновик\r\n';
        if (working) {
          f.doc.uri={scheme:'file',fsPath:'checked.bsl'};
          f.doc.isDirty=true;f.doc.getText=()=>replacement+'// not saved';
        } else if(stage!=='saved') {
          f.views.revisionBinding=()=>({ref,receipt});
          f.doc.getText=()=>replacement;
        }
        if (joint) f.client.source=async()=>assert.fail('unexpected separate source');
        const read=options=>{
          assert.deepEqual(options,{verifyInputs:true});
          if(stage==='denied') throw new Error('PROJECT_FORBIDDEN');
          if(stage==='trust') f.vscode.workspace.isTrusted=false;
          if(stage==='lost') f.vscode.window.activeTextEditor=undefined;
          if(stage==='stale') f.doc.version++;
          if(stage==='switched') f.views.contextVersion=()=>2;
          return stage==='old'?undefined:stage==='bytes'?{...proof,bytes:proof.bytes+1}:proof;
        };
        f.client.moduleSource=async(_,pin,options)=>{
          assert.equal(pin,undefined);
          return {identity,ref,text:original,snapshot_input_id,source_set,verification:read(options)};
        };
        f.client.moduleIdentity=async(_,cb,options)=>{cb(snapshot_input_id,source_set,read(options));return identity;};
        f.client.proposal=async()=>({receipt,proposal:{source_ref:ref,original:{raw_sha256:ref.raw_sha256},
          content_id:proposal_content_id,replacement:{raw_sha256:sha(replacement),size_bytes:Buffer.byteLength(replacement),
            base64:Buffer.from(replacement).toString('base64')}}});
        if (['saved','draft','dirty'].includes(stage)) {
          const result=await f.verifyCommand();
          assert.deepEqual(result.verification,proof);
          assert.equal(result.saved_bytes,812+Buffer.byteLength(stage==='saved'?original:replacement));
          assert.equal(result.saved_sha256,sha(stage==='saved'?original:replacement));
          assert.equal(result.save_unresolved,working);
          assert.equal(result.editor,working?'dirty':'read_only');
          assert.equal(result.write_allowed,false);
          assert.equal(result.live_verified,false);
          assert.match(f.notes[0],/Проверено файлов.*5/);
          assert.ok(!JSON.stringify(result).includes('Проверенный черновик'));
          if (working) assert.match(f.notes[0],/несохранённый текст/);
        } else {
          await assert.rejects(f.verifyCommand(),/WORKBENCH_BINDING_MISMATCH|RETAINED_INPUTS_UNAVAILABLE|PROJECT_FORBIDDEN|EDIT_BUFFER_CHANGED|TRUST_REQUIRED/);
          assert.equal(f.notes.length,0);
        }
      }
    }
  });

test('saved vs head rechecks access and document state and exposes peer changes on combined and split readers',
  {skip:!wasm},async t=>{
    const {config,engine}=await runtime(t);
    const {selection}=JSON.parse(await fs.readFile(path.join(path.dirname(observations),'revision-bound-draft.json')));
    const snapshot={...ref.snapshot,snapshot_id:'c'.repeat(64),manifest_hash:'c'.repeat(64)};
    const head={project_id:profile.project_id,revision:6,source_revision:5,snapshot};
    const row=(snapshot,other)=>{
      const identity={...selection.identity,snapshot:snapshot.snapshot_id};
      const snapshot_input_id=canonicalId({schema:1,kind:'rentgen.snapshot-module',identity});
      const set={schema:1,scope:'retained-sources-v1',layers:2,files:5,other_bytes:812,
        other_sha256:other.repeat(64),snapshot_input_id};
      return {ref:{...ref,snapshot},identity,text:original,snapshot_input_id,
        source_set:{...set,source_set_id:canonicalId(set)}};
    };
    for (const combined of [true,false]) {
      for (const stage of ['other','same','moved','denied','context','edited','focus','old','identity','trust','absent']) {
        const f=ui(engine,null,{...config,semantic:{module_identity:true,module_source:combined}});
        let calls=0;
        f.client.head=async()=>{
          if (stage==='absent') return {...head,snapshot:null};
          if (++calls===2) {
            if (stage==='moved') return {...head,revision:7};
            if (stage==='denied') throw new Error('PROJECT_FORBIDDEN');
            if (stage==='context') f.views.contextVersion=()=>4;
            if (stage==='focus') f.vscode.window.activeTextEditor=undefined;
            if (stage==='trust') f.vscode.workspace.isTrusted=false;
          }
          return stage==='same'?{...head,snapshot:ref.snapshot}:head;
        };
        const read=s=>{
          if (s.snapshot_id===ref.snapshot.snapshot_id) return row(ref.snapshot,'a');
          const latest=row(snapshot,'b');
          if (stage==='edited') f.doc.version++;
          if (stage==='old') delete latest.source_set;
          if (stage==='identity') latest.source_set.other_bytes++;
          return latest;
        };
        f.client.moduleSource=async(r,s)=>read(s??r.snapshot);
        f.client.sourceAtSnapshot=async(_,s)=>read(s);
        f.client.moduleIdentity=async(r,notify)=>{
          const v=read(r.snapshot);
          notify(v.snapshot_input_id,v.source_set);
          return v.identity;
        };
        if (['same','other'].includes(stage)) {
          const result=await f.compareCommand();
          assert.equal(calls,2);
          assert.equal(result.module_matches,true);
          assert.equal(result.inputs_match,stage==='same');
          assert.equal(result.other_files_match,stage==='same');
          assert.equal(result.write_allowed,false);
          assert.equal(result.live_verified,false);
          assert.equal(result.same_snapshot,stage==='same');
          assert.equal(f.notes.length,1);
          assert.ok(f.notes[0].includes(result.head.snapshot.snapshot_id));
          assert.ok(f.notes[0].includes(result.selected_inputs_id));
          if(stage==='other') assert.match(f.notes[0],/Остальные файлы отличаются/);
        } else {
          const error=({moved:'WORKBENCH_HEAD_CHANGED',denied:'PROJECT_FORBIDDEN',old:'RETAINED_INPUTS_UNAVAILABLE',
            identity:'WORKBENCH_BINDING_MISMATCH',trust:'TRUST_REQUIRED',absent:'SNAPSHOT_REQUIRED'})[stage]??'EDIT_BUFFER_CHANGED';
          await assert.rejects(f.compareCommand(),new RegExp(error),stage);
          assert.deepEqual(f.notes,[]);
        }
      }
    }
    await assert.rejects(ui({compareRevision:engine.compareRevision}).compare(),/WORKBENCH_RUNTIME_OUTDATED/);
  });

test('a v3 build compares every retained input and rejects substituted sets without changing module receipts',
  {skip:!wasm},async t=>{
    const {file,config,open,root}=await runtime(t);
    const vector=JSON.parse(await fs.readFile(path.join(path.dirname(observations),'revision-bound-draft.json')));
    const {identity,draft,snapshot_input_id,proposal_content_id}=vector.selection;
    const id=canonicalId;
    const makeSet=digest=>{
      const set={schema:1,scope:'retained-sources-v1',layers:2,files:5,other_bytes:812,
        other_sha256:digest,snapshot_input_id};
      return {...set,source_set_id:id(set)};
    };
    const receipt={project_id:profile.project_id,draft_id:draft.draft_id,operation_id:draft.operation_id,
      revision:draft.revision,proposal_content_id,source_ref:ref};
    const source={ref,text:original,identity,snapshot_input_id,source_set:makeSet('b'.repeat(64))};
    const obs=vector.observations;
    const module_input_id=obs.artifact.module_input_id;
    const build_inputs_id=id({schema:1,kind:'rentgen.build-inputs',module_input_id,source_set_id:source.source_set.source_set_id});
    obs.schema=3;
    const {artifact_id,transition_id,transition,...build}=obs.artifact;
    build.schema=3;
    build.build_inputs_id=build_inputs_id;
    obs.artifact={...build,artifact_id:id(build),transition};
    obs.artifact.transition_id=id(obs.artifact);
    delete obs.applied.transition_id;
    obs.applied.artifact_id=obs.applied.readback.artifact_id=obs.artifact.artifact_id;
    obs.applied.transition_id=id(obs.applied);
    const bytes=Buffer.from(JSON.stringify(obs));
    await fs.writeFile(file,bytes);
    const index=await open(sha(bytes));
    for (const combined of [true,false]) {
      const f=ui(index,null,{...config,semantic:{module_identity:true,module_source:combined}});
      f.views.revisionBinding=()=>({ref,receipt});
      f.client.moduleSource=async()=>source;
      f.client.moduleIdentity=async(_,notify)=>{notify(snapshot_input_id,source.source_set);return identity;};
      f.client.proposal=async()=>({receipt,proposal:{source_ref:ref,original:{raw_sha256:ref.raw_sha256},
        content_id:proposal_content_id,replacement:{raw_sha256:sha(original),
          size_bytes:Buffer.byteLength(original),base64:Buffer.from(original).toString('base64')}}});
      source.source_set=makeSet('b'.repeat(64));
      const exact=await f.command();
      assert.equal(exact.receipts_match,true);
      assert.equal(exact.live_verified,false);
      assert.equal(exact.build_inputs_id,build_inputs_id);
      assert.equal(exact.build_inputs_binding,'matched');
      assert.ok(f.notes[0].includes(build_inputs_id));
      f.client.head=async()=>({project_id:profile.project_id,revision:3,source_revision:1,snapshot:ref.snapshot});
      const saved=await f.compare();
      assert.equal(saved.origin,'draft');
      assert.equal(saved.inputs_match,true);
      assert.equal(saved.selected_inputs_id,build_inputs_id);
      assert.notEqual(saved.selected_inputs_id,saved.head_inputs_id);
      assert.equal(f.notes.length,1);
      source.source_set=makeSet('c'.repeat(64));
      const stale=await f.command();
      assert.equal(stale.module_input_id,module_input_id);
      assert.equal(stale.build,'stale');
      assert.equal(stale.database,'stale');
      assert.match(f.notes[1],/набор исходников/i);
      source.source_set.other_bytes++;
      await assert.rejects(f.inspect(),/WORKBENCH_BINDING_MISMATCH/);
      delete source.source_set;
      assert.equal((await f.inspect()).build_inputs_binding,'unverified');
    }
    if (process.env.RENTGEN_TEST_V2_REVISION_WASM) {
      const old=await fs.readFile(process.env.RENTGEN_TEST_V2_REVISION_WASM);
      await fs.writeFile(path.join(root,'workbench.wasm'),old);
      const prior=await loadIndex(root,sha(old),sha(bytes));
      assert.throws(()=>prior.compareRevision({...vector.selection,source_set:makeSet('b'.repeat(64))}),
        /WORKBENCH_RUNTIME_OUTDATED|WORKBENCH_STATE_INVALID/);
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
    assert.match(f.notes[0],/Текущее состояние базы и исполнение на платформе не проверялись/);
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

test('buffer restore checks the real working file again and never requests unsaved bytes',
  {skip:!wasm},async t=>{
    const {engine,config,root}=await runtime(t);
    const service=createEditService({root,config,client:{source:async()=>original}});
    t.after(()=>service.dispose());
    const copy=await service.start(ref,'Текст из снимка');
    const f=ui(engine,service,config);
    f.vscode.EndOfLine={LF:1,CRLF:2};
    Object.assign(f.doc,{uri:{scheme:'file',fsPath:copy.file},isDirty:true,encoding:'utf8bom',eol:2,
      getText:()=>assert.fail('do not transfer the dirty buffer')});
    const reads=[];
    f.client.source=async source=>{reads.push(source);return original;};
    const first=await f.discardPlan();
    assert.deepEqual(Object.keys(first),['plan']);
    assert.equal(first.plan.confirmed,false);
    assert.equal(first.plan.revision,0);
    const confirmed=await f.discardPlan(first.plan.plan_id);
    assert.equal(confirmed.plan.confirmed,true);
    assert.equal(confirmed.text,original.slice(1));
    assert.deepEqual(reads,[ref,ref]);
    assert.equal(await fs.readFile(copy.file,'utf8'),original);
    f.doc.encoding='utf8';
    await assert.rejects(f.discardPlan(),/WORKBENCH_BINDING_MISMATCH/);
    f.doc.encoding='utf8bom';
    f.doc.version++;
    await assert.rejects(f.discardPlan(first.plan.plan_id),/WORKBENCH_BINDING_MISMATCH/);
    const {plan}=await f.discardPlan();
    f.client.source=async()=>{throw new Error('PROJECT_FORBIDDEN');};
    await assert.rejects(f.discardPlan(plan.plan_id),/PROJECT_FORBIDDEN/);
    f.client.source=async()=>{await fs.writeFile(copy.file,'another edit');return original;};
    await assert.rejects(f.discardPlan(plan.plan_id),/EDIT_BUFFER_CHANGED/);
    f.client.source=async()=>original;
    await assert.rejects(f.discardPlan(plan.plan_id),/EDIT_DISK_CHANGED/);
    assert.equal(await fs.readFile(copy.file,'utf8'),'another edit');
});

test('restore requires the same freshly authorized draft receipt as the working copy',
  {skip:!wasm},async t=>{
    const {engine,config,root}=await runtime(t);
    const text=original.replace('Тест','Правка');
    const receipt={project_id:profile.project_id,draft_id:'22222222-2222-4222-8222-222222222222',revision:4,
      operation_id:'33333333-3333-4333-8333-333333333333',proposal_content_id:'f'.repeat(64),source_ref:ref};
    const proposal={source_ref:ref,content_id:receipt.proposal_content_id,original:{raw_sha256:ref.raw_sha256},
      replacement:{size_bytes:Buffer.byteLength(text),base64:Buffer.from(text).toString('base64'),raw_sha256:sha(text)}};
    const client={proposal:async()=>({receipt,proposal})};
    const service=createEditService({root,config,client});
    t.after(()=>service.dispose());
    const copy=await service.open(receipt),f=ui(engine,service,config);
    f.vscode.EndOfLine={LF:1,CRLF:2};
    Object.assign(f.doc,{uri:{scheme:'file',fsPath:copy.file},isDirty:true,encoding:'utf8bom',eol:2});
    const reads=[];
    f.client.proposal=async(id,n)=>{reads.push([id,n]);return {receipt,proposal};};
    const {plan}=await f.discardPlan();
    assert.equal(plan.revision,4);
    assert.equal((await f.discardPlan(plan.plan_id)).text,text.slice(1));
    assert.deepEqual(reads,[[receipt.draft_id,4],[receipt.draft_id,4]]);
    f.client.proposal=async()=>({receipt:{...receipt,operation_id:receipt.draft_id},proposal});
    await assert.rejects(f.discardPlan(plan.plan_id),/DRAFT_REVISION_MISMATCH/);
    f.client.proposal=client.proposal;
    const read=service.revision.bind(service);
    service.revision=async file=>{
      const state=await read(file);state.working.save_unresolved=true;return state;
    };
    await assert.rejects(f.discardPlan(plan.plan_id),/EDIT_SAVE_UNRESOLVED/);
    assert.equal(await fs.readFile(copy.file,'utf8'),text);
});
