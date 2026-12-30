'use strict';
// Composition against constructed editor/process APIs; never native acceptance.
const test=require('node:test'),assert=require('node:assert/strict'),vm=require('node:vm');
const path=require('node:path'),{readFileSync}=require('node:fs'),{createHash}=require('node:crypto');
const root=path.join(__dirname,'..'),source=readFileSync(path.join(root,'extension.cjs'),'utf8');
const project='00000000-0000-4000-8000-000000000001';
const selected={project_id:project,snapshot_id:'a'.repeat(64),manifest_hash:'a'.repeat(64)};
const bytes=Buffer.from('Процедура Проверка()\r\nКонецПроцедуры\r\n');
const moduleRef={snapshot:selected,layer_id:'base',relative_path:'CommonModules/Probe/Ext/Module.bsl',raw_sha256:createHash('sha256').update(bytes).digest('hex')};
const objectRef={...moduleRef,relative_path:'CommonModules/Probe.xml',raw_sha256:'b'.repeat(64)};
const config={schema:1,core_version:'0.1.0.dev19',project_id:project,python:'C:\\installed\\python.exe',registry:'C:\\registry.sqlite3'};
function fixture({metadata=true,qualify=false,stored,onCapabilities,render=false,ownerMode,owned}={}){
 const calls=[],commands=new Map(),contexts=new Map(),providers=new Map(),panels=new Map(),messages=[];let state=stored;
 class EventEmitter{constructor(){this.rows=new Set();this.event=fn=>{this.rows.add(fn);return {dispose:()=>this.rows.delete(fn)};};}fire(value){for(const fn of this.rows)fn(value);}dispose(){this.rows.clear();}}
 const editor={EventEmitter,TreeItem:class{},ThemeIcon:class{},TreeItemCollapsibleState:{None:0,Collapsed:1},
  Uri:{from:value=>({query:'',fragment:'',...value}),file:fsPath=>({scheme:'file',fsPath})},
  workspace:{isTrusted:true,registerTextDocumentContentProvider:(scheme,provider)=>{providers.set(scheme,provider);return {dispose(){}};},
   onDidCloseTextDocument:()=>({dispose(){}}),onDidChangeTextDocument:()=>({dispose(){}}),
   openTextDocument:async uri=>{
    const text=render ? await providers.get(uri.scheme).provideTextDocumentContent(uri) : '';
    return {uri,getText:()=>text,isDirty:false};
   }},
  languages:{createDiagnosticCollection:()=>({clear(){},dispose(){},set(){}})},
  commands:{registerCommand:(name,fn)=>{commands.set(name,fn);return {dispose:()=>commands.delete(name)};},
   executeCommand:async(name,key,value)=>{if(name==='setContext')contexts.set(key,value);}},
  window:{createTreeView:(id,options)=>{const panel={...options,dispose(){}};panels.set(id,panel);return panel;},
   showTextDocument:async document=>{editor.window.activeTextEditor={document};},
   showErrorMessage:message=>messages.push(message),showInputBox:async()=>undefined,showQuickPick:async()=>undefined}};
 const descriptor={source_ref:objectRef,type:'CommonModule',name:'Probe',synonym:null,observed_uuid:null,uuid_status:'unverified'};
 const navigation={schema:1,snapshot:selected,identity_status:'source_path_only',parser_profiles:['designer_xml_v1'],
  completeness:'supported_layer_inventory',truncated:false,layers:[{layer_id:'base',status:'supported',completeness:'supported_layer_inventory'}],source_refs:[objectRef,moduleRef]};
 const runner={dispose(){},execute:async(_,args)=>{
  calls.push(args);let value;
  if(args[3]==='capabilities')onCapabilities?.(editor);
  if(args[3]==='project-head')value={project_id:project,snapshot:selected};
  else if(args[3]==='capabilities')value={contract_version:1,platform:'win32',scope:'os-adapter-support',capabilities:{
   'snapshot.retained.read':{supported:true,operations:metadata?['source-list','metadata-summary','metadata-search','metadata-object']:['source-list']},
   ...(qualify && {'native.evidence.read':{supported:true,operations:['test-run-qualify']}})
  }};
  else if(args[3]==='source-list')value={entries:[{ref:moduleRef}],next_cursor:null};
  else if(args[3]==='metadata-search')value={...navigation,objects:[descriptor],returned:1,total_matches:1};
  else if(args[3]==='metadata-object')value={...navigation,completeness:'parsed_supported_object',object:{...descriptor,
   modules:{items:[{source_ref:moduleRef,status:'verified_bytes',size_bytes:bytes.length,encoding:'utf-8'}],total:1,truncated:false}}};
  else if(args[3]==='source-read')value={ref:moduleRef,raw_sha256:moduleRef.raw_sha256,size_bytes:bytes.length,encoding:'base64',data:bytes.toString('base64')};
  else throw new Error('UNEXPECTED_CLI_COMMAND '+args[3]);
  return {code:0,stdout:Buffer.from(JSON.stringify({result:value}))};
 }};
 const raw=Buffer.from(JSON.stringify(config));
 const sandbox=vm.createContext({exports:{},Buffer,TextDecoder,process:{env:{RENTGEN_EDITOR_PROFILE:'C:\\profile',RENTGEN_D10_OWNER_MODE:ownerMode,...owned?.env},platform:owned?.platform ?? 'win32',arch:owned?.arch ?? 'x64',hrtime:process.hrtime},require:name=>{
  if(name==='vscode')return editor;if(name==='node:path')return path.win32;
  if(name==='node:fs/promises')return {open:async()=>({stat:async()=>({size:raw.length}),read:async buffer=>{raw.copy(buffer);return {bytesRead:raw.length};},close:async()=>{}})};
  if(name==='./lib/process.cjs')return {createRunner:()=>runner};
  if(name==='./lib/owned-review.cjs' && owned?.activate)return {activateOwnedReview:owned.activate};
  if(name.startsWith('./lib/'))return require(path.join(root,name));throw new Error('UNEXPECTED_IMPORT '+name);
 }});
 vm.runInContext(source,sandbox);
 const context={subscriptions:[],extensionPath:root,workspaceState:{get:()=>state,update:async(_,value)=>{state=value;}}};
 return {activate:()=>sandbox.exports.activate(context),commands,contexts,calls,panels,messages,providers,state:()=>state,context,editor};
}
test('an isolated component review cannot reuse an editor profile, a workspace or a cold owner',async()=>{
 const env={RENTGEN_OWNED_REVIEW_PROFILE:'/private',RENTGEN_OWNED_REVIEW_WASM:'a'.repeat(64)};
 const single={...env,RENTGEN_EDITOR_PROFILE:undefined};
 for(const [owned,workspace,expected] of [
   [{env,platform:'linux'}, {}, 'INVALID_OWNED_PROFILE'],
   [{env:single,platform:'win32'}, {}, 'INVALID_OWNED_PROFILE'],
   [{env:single,platform:'linux'}, {isTrusted:false}, 'TRUST_REQUIRED'],
   [{env:single,platform:'linux'}, {workspaceFolders:[{}]}, 'INVALID_OWNED_PROFILE'],
   [{env:single,platform:'linux'}, {workspaceFile:{}}, 'INVALID_OWNED_PROFILE'],
   [{env:{...single,RENTGEN_OWNED_REVIEW_PROFILE:undefined},platform:'linux'}, {}, 'INVALID_OWNED_PROFILE'],
   [{env:{...single,RENTGEN_OWNED_REVIEW_WASM:undefined},platform:'linux'}, {}, 'INVALID_OWNED_PROFILE']
 ]){
   const f=fixture({owned});
   Object.assign(f.editor.workspace,workspace);
   const api=await f.activate();
   assert.equal(api.ready,false);assert.equal(api.error,expected);
   assert.equal(f.commands.size,0);assert.equal(f.calls.length,0);
 }
 const f=fixture({owned:{env:single,platform:'linux'},ownerMode:'invalid'});
 assert.equal((await f.activate()).error,'OWNER_MODE_INVALID');
 assert.equal(f.commands.size,0);assert.equal(f.calls.length,0);
 const menu=JSON.parse(readFileSync(path.join(root,'package.json'),'utf8')).contributes;
 for(const name of ['openOwnedSource','compareOwnedComponent','returnToOwnedCall','reopenOwnedReview']){
   for(const [items,key] of [[menu.commands,'enablement'],[menu.menus.commandPalette,'when']]){
     const rows=items.filter(row=>row.command==='rentgen.'+name);
     assert.equal(rows.length,1);assert.ok(rows[0][key].startsWith('rentgen.ownedReviewAvailable'));
   }
 }
});

test('Windows review selection is exclusive and never falls through to a normal Core profile',async()=>{
 const profile={RENTGEN_OWNED_WINDOWS_PROFILE:'D:\\private',RENTGEN_OWNED_WINDOWS_WASM:'a'.repeat(64),
   RENTGEN_OWNED_WINDOWS_PROJECT:project,RENTGEN_OWNED_WINDOWS_PIPE:'b'.repeat(64),
   RENTGEN_OWNED_WINDOWS_REPORT:'c'.repeat(64)};
 const env={RENTGEN_EDITOR_PROFILE:undefined,...profile};
 let opened;
 const activate=(_v,_c,options)=>{opened=JSON.parse(JSON.stringify(options));return {ready:false,ownedReview:true};};
 const ok=fixture({owned:{env,activate}});
 assert.deepEqual(await ok.activate(),{ready:false,ownedReview:true});
 assert.deepEqual(opened,{windows:{root:'D:\\private',wasmSha256:'a'.repeat(64),
   project,pipe:'b'.repeat(64),reportSha256:'c'.repeat(64)}});
 assert.equal(ok.calls.length,0);
 opened=undefined;
 for(const [overrides,workspace={},expected='INVALID_OWNED_PROFILE',ownerMode] of [
   ...Object.keys(profile).map(key=>[{env:{...env,[key]:undefined}}]),
   [{env:profile}],[{platform:'linux'}],[{arch:'arm64'}],
   [{env:{...env,RENTGEN_OWNED_REVIEW_PROFILE:'/other'}}],
   [{env:{...env,RENTGEN_OWNED_REVIEW_WASM:'a'.repeat(64)}}],
   [{},{workspaceFolders:[{}]}],[{},{workspaceFile:{}}],[{},{isTrusted:false},'TRUST_REQUIRED'],
   [{},{},'OWNER_ENDPOINT_UNAVAILABLE','cold-ready']
 ]){
   const f=fixture({owned:{env,activate,...overrides},ownerMode});
   Object.assign(f.editor.workspace,workspace);
   assert.equal((await f.activate()).error,expected);
   assert.equal(opened,undefined);
   assert.equal(f.commands.size,0);
   assert.equal(f.calls.length,0);
 }
});

async function savedSource(){
 const initial=fixture(),api=await initial.activate();
 await api.openSourceRef(moduleRef);
 return initial.state();
}
const flush=()=>new Promise(resolve=>setImmediate(resolve));
function observeContexts(f,intercept){
 const execute=f.editor.commands.executeCommand;
 f.editor.commands.executeCommand=(command,key,value)=>{
  const apply=()=>execute(command,key,value);
  return command==='setContext'?intercept(key,value,apply):apply();
 };
}
test('independent context writes overlap within each phase and finish before restore or readiness',async()=>{
 const f=fixture({stored:await savedSource(),render:true,qualify:true});
 const writes=[],pending=[];
 const show=f.editor.window.showTextDocument;
 f.editor.window.showTextDocument=document=>new Promise(resolve=>pending.push(()=>resolve(show(document))));
 observeContexts(f,(key,value,apply)=>{
  writes.push([key,value]);
  if(key==='rentgen.metadataAvailable' || key==='rentgen.profileLoaded' || (key==='rentgen.ready' && !value))
   return new Promise(resolve=>pending.push(()=>resolve(apply())));
  return apply();
 });
 const release=async()=>{assert.equal(pending.length,1);pending.shift()();await flush();};
 const activation=f.activate();
 await flush();
 assert.deepEqual(writes,[['rentgen.ready',false]]);
 await release();
 assert.deepEqual(writes,[['rentgen.ready',false],['rentgen.profileLoaded',false]]);
 await release();
 const reset=writes.slice(2);
 assert.ok(reset.every(([,value])=>value===false));
 for(const name of ['testsRunning','testsAvailable','testQualifyAvailable'])
  assert.equal(f.contexts.get('rentgen.'+name),false);
 assert.equal(f.calls.length,0);
 await release();
 const published=writes.slice(2+reset.length);
 assert.deepEqual(published.map(([key])=>key).sort(),
  reset.map(([key])=>key).filter(key=>key.endsWith('Available') && key!=='rentgen.ownedReviewAvailable').sort());
 assert.equal(f.contexts.get('rentgen.ownedReviewAvailable'),false);
 assert.equal(f.contexts.get('rentgen.testsAvailable'),true);
 assert.equal(f.contexts.get('rentgen.testQualifyAvailable'),true);
 assert.equal(f.contexts.get('rentgen.testsRunning'),false);
 assert.equal(f.contexts.get('rentgen.metadataAvailable'),false);
 assert.deepEqual(f.calls.map(args=>args[3]),['capabilities']);
 await release();
 assert.deepEqual(writes.at(-1),['rentgen.profileLoaded',true]);
 assert.equal(f.contexts.get('rentgen.metadataAvailable'),true);
 assert.equal(f.contexts.get('rentgen.ready'),false);
 assert.deepEqual(f.calls.map(args=>args[3]),['capabilities']);
 await release();
 assert.equal(f.calls.filter(args=>args[3]==='source-read').length,1);
 assert.equal(f.editor.window.activeTextEditor,undefined);
 assert.equal(f.contexts.get('rentgen.ready'),false);
 await release();
 assert.equal((await activation).ready,true);
 assert.deepEqual(writes.at(-1),['rentgen.ready',true]);
 assert.equal(f.editor.window.activeTextEditor.document.getText(),bytes.toString());
});
for(const publishing of [false,true]) test('failed context '+(publishing?'publication':'reset')+' drains late writes before returning',async()=>{
 const f=fixture();
 let release,settled=false,lateFailure=false;
 observeContexts(f,(key,value,apply)=>{
  if(value===publishing){
   if(key==='rentgen.metadataAvailable') return new Promise(resolve=>{release=()=>resolve(apply());});
   if(key==='rentgen.repairAvailable') throw new Error('CONTEXT_FAILED');
   if(key==='rentgen.testsAvailable'){lateFailure=true;return Promise.reject(new Error('OTHER_FAILURE'));}
  }
  return apply();
 });
 const activation=f.activate().then(api=>api,error=>({rejection:error.message})).finally(()=>{settled=true;});
 await flush();
 assert.equal(lateFailure,true);
 assert.equal(settled,false);
 assert.equal(f.contexts.get('rentgen.profileLoaded'),false);
 assert.equal(f.contexts.get('rentgen.ready'),false);
 release();
 const result=await activation;
 if(publishing){
  assert.equal(result.ready,false);
  assert.equal(result.error,'CONTEXT_FAILED');
  assert.equal(f.context.subscriptions.length,0);
 }else assert.equal(result.rejection,'CONTEXT_FAILED');
 assert.ok([...f.contexts.values()].every(value=>value===false));
 assert.deepEqual(f.calls.map(args=>args[3]),publishing?['capabilities']:[]);
});
test('a refused cold owner clears stale test availability and running state before returning',async()=>{
 const f=fixture({ownerMode:'cold-ready'});
 for(const name of ['testsRunning','testsAvailable','testQualifyAvailable','ownedReviewAvailable']) f.contexts.set('rentgen.'+name,true);
 const api=await f.activate();
 assert.equal(api.ready,false);
 assert.equal(api.error,'OWNER_ENDPOINT_UNAVAILABLE');
 assert.ok([...f.contexts.values()].every(value=>value===false));
 assert.equal(f.calls.length,0);
});
test('activation reports only immutable ordered local milestones',async()=>{
 const f=fixture();
 const begin=Date.now(), api=await f.activate();
 assert.equal(api.ready,true);
 const clock=api.activationClock;
 assert.deepEqual(Object.keys(clock).sort(),['entry_ms','marks_us']);
 assert.ok(Number.isSafeInteger(clock.entry_ms) && clock.entry_ms>0 && clock.entry_ms<=begin);
 assert.ok(Object.isFrozen(clock) && Object.isFrozen(clock.marks_us));
 assert.equal(clock.marks_us.length,8);
 assert.ok(clock.marks_us.every((v,i,a)=>Number.isSafeInteger(v) && v>=0 && (!i || v>=a[i-1])));
 assert.ok(clock.marks_us[7]>0);
 for(const item of f.context.subscriptions.splice(0).reverse()) item.dispose();
});
test('a late startup file cannot displace a restored source during capability discovery',async()=>{
 const stored=await savedSource();
 for(const dirty of [false,true]){
  const file={uri:{scheme:'file'},isDirty:dirty};
  const f=fixture({stored,render:true,onCapabilities:editor=>{editor.window.activeTextEditor={document:file};}});
  const api=await f.activate();
  assert.equal(api.ready,true);
  const doc=f.editor.window.activeTextEditor.document;
  assert.equal(doc.uri.scheme,dirty?'file':'rentgen-view');
  if (dirty) assert.equal(doc,file);
  else {
   assert.equal(doc.getText(),bytes.toString());
   assert.deepEqual(api.revisionBinding(doc.uri).ref,moduleRef);
  }
  assert.equal(f.calls.filter(args=>args[3]==='capabilities').length,1);
  assert.equal(f.calls.filter(args=>args[3]==='source-read').length,1);
  assert.deepEqual(f.state(),stored);
 }
});

test('a failure of the shared capability request keeps both optional paths closed',async()=>{
 const f=fixture({stored:await savedSource(),render:true,onCapabilities:()=>{throw new Error('CLI_TIMEOUT');}});
 const api=await f.activate();
 assert.equal(api.ready,true);
 assert.equal(api.navigationAvailable,false);
 assert.equal(api.testQualifyAvailable,false);
 assert.equal(f.editor.window.activeTextEditor.document.uri.scheme,'rentgen-view');
 assert.equal(f.calls.filter(args=>args[3]==='capabilities').length,1);
});

if(process.env.RENTGEN_MEASURE_ACTIVATION==='1') test('measure activation with a retained source', async()=>{
 const stored=await savedSource(),count=128;
 let queries=0;
 const run=async()=>{
  const f=fixture({stored,render:true});
  const api=await f.activate();
  assert.equal(api.ready,true);
  assert.equal(f.editor.window.activeTextEditor.document.getText(),bytes.toString());
  queries+=f.calls.filter(args=>args[3]==='capabilities').length;
  for(const resource of f.context.subscriptions.reverse())resource.dispose();
 };
 for(let i=0;i<16;i++)await run();
 queries=0;
 const start=process.hrtime.bigint();
 for(let i=0;i<count;i++)await run();
 console.log('RENTGEN_ACTIVATE '+JSON.stringify({count,queries,ns:Number(process.hrtime.bigint()-start),rss_kib:process.resourceUsage().maxRSS}));
});
test('published dev19 without navigation commands retains existing modules and draft activation',async()=>{
 const f=fixture({metadata:false}),api=await f.activate();assert.equal(api.ready,true);assert.equal(api.navigationAvailable,false);
 assert.equal(f.contexts.get('rentgen.ready'),true);assert.equal(f.contexts.get('rentgen.metadataAvailable'),false);
 assert.deepEqual(await api.metadataRoots(),[]);assert.equal((await api.sources()).length,1);
 assert.equal(f.calls.some(args=>args[3].startsWith('metadata-')),false);
 assert.ok(f.commands.has('rentgen.editSource'));assert.ok(f.commands.has('rentgen.bslCheck'));
 assert.deepEqual(f.calls.find(args=>args[3]==='capabilities'),['-I','-m','rentgen_core','capabilities']);
});
test('advertised current Core wires actual metadata tree through the same source handles as modules',async()=>{
 const f=fixture(),api=await f.activate();assert.equal(api.ready,true);assert.equal(api.navigationAvailable,true);
 const groups=await api.metadataSearch('Probe'),objects=await api.metadataChildren(groups[0].token);
 assert.equal(objects[0].object.name,'Probe');const modules=await api.metadataChildren(objects[0].token);
 assert.deepEqual(api.selectedSource(modules[0].token),moduleRef);
 const source=await api.openSourceRef(modules[0].ref);
 assert.equal(await f.providers.get('rentgen-view').provideTextDocumentContent(source[0]),bytes.toString('utf8'));
 assert.equal(f.state().selection.kind,'source');assert.deepEqual(f.state().selection.ref,moduleRef);
});
test('corrupt stored context leaves an explicit reset path instead of selecting current head',async()=>{
 const f=fixture({stored:{schema:99}}),api=await f.activate();assert.equal(api.ready,false);assert.equal(api.error,'WORKBENCH_STATE_INVALID');
 assert.equal(f.contexts.get('rentgen.ready'),false);assert.equal(f.contexts.get('rentgen.profileLoaded'),true);
 assert.equal(f.calls.some(args=>args[3]==='project-head'),false);assert.equal(f.state().schema,99);
 await f.commands.get('rentgen.resetWorkbench')();assert.deepEqual(api.selectedSnapshot(),selected);
 assert.equal(f.contexts.get('rentgen.ready'),true);assert.equal(f.state().schema,1);
 assert.equal(api.ready,true);assert.equal(api.error,undefined);
 assert.ok(f.messages.some(message=>message.includes('WORKBENCH_STATE_INVALID')));
});
