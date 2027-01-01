'use strict';
// Constructed editor surface; installed Windows Extension Host is a separate gate.
const test = require('node:test'), assert = require('node:assert/strict');
const {createViews} = require('../lib/views.cjs');
const {createWorkbenchState} = require('../lib/workbench-state.cjs');
const {createEditUI} = require('../lib/edit-ui.cjs');
const project = '00000000-0000-4000-8000-000000000001';
const config = {schema:1,core_version:'0.1.0.dev19',project_id:project,python:'C:\\installed\\python.exe',registry:'C:\\registry.sqlite3'};
const snapshot = char => ({project_id:project,snapshot_id:char.repeat(64),manifest_hash:char.repeat(64)});
const ref = selected => ({snapshot:selected,layer_id:'base',relative_path:'CommonModules/Первый/Ext/Module.bsl',raw_sha256:'c'.repeat(64)});
const receipt = revision => ({project_id:project,draft_id:'00000000-0000-4000-8000-000000000002',revision,
  source_ref:ref(snapshot('a')),title:'Manual',proposal_content_id:'d'.repeat(64)});
function memory() {let value;return {get:()=>value,update:async(_,next)=>{value=next;},value:()=>value};}
function fixture(storage=memory(),rustIndex=null,editRevision=null,layoutTrial,retainModels=false) {
  const commands=new Map(),shown=[],comparisons=[],panels=new Map(),context={subscriptions:[]};
  const state={head:snapshot('a'),headReads:0,sourceReads:[],draftReads:[],denied:null};
  let provider,closed;
  class EventEmitter {
    constructor(){this.listeners=new Set();this.event=fn=>{this.listeners.add(fn);return {dispose:()=>this.listeners.delete(fn)};};}
    fire(value){for(const fn of this.listeners)fn(value);}dispose(){this.listeners.clear();}
  }
  const failures=new EventEmitter();
  const client={onDidRejectProject:fn=>failures.event(([name,code])=>fn(name,code)),
    head:async()=>{state.headReads++;if(state.denied)throw state.denied;return {snapshot:state.head};},
    sources:async selected=>{state.sourceReads.push(selected);if(state.denied)throw state.denied;return {entries:[{ref:ref(selected)}],next_cursor:null};},
    source:async value=>{if(state.denied)throw state.denied;return value.snapshot.snapshot_id;},
    draft:async(id,revision)=>{state.draftReads.push([id,revision]);if(state.denied)throw state.denied;return {receipt:receipt(revision),text:'saved '+revision};},
    drafts:async()=>({items:[receipt(3)],next_after:null}),history:async()=>({items:[receipt(2)],next_before:null})};
  const vscode={EventEmitter,TreeItemCollapsibleState:{None:0,Collapsed:1},TreeItem:class{},ThemeIcon:class{},
    Uri:{from:fields=>({query:'',fragment:'',...fields})},
    workspace:{isTrusted:true,registerTextDocumentContentProvider:(_,value)=>{provider=value;return {dispose(){}};},onDidCloseTextDocument:fn=>{closed=fn;return {dispose(){}};},
      openTextDocument:async uri=>({uri,text:await provider.provideTextDocumentContent(uri)})},
    commands:{registerCommand:(id,fn)=>{commands.set(id,fn);return {dispose(){}};},executeCommand:async(...args)=>comparisons.push(args)},
    window:{activeTextEditor:null,createTreeView:(id,opts)=>{const panel={...opts,dispose(){}};panels.set(id,panel);return panel;},
      showTextDocument:async doc=>{
        shown.push(doc);
        vscode.window.activeTextEditor={document:doc};
        return vscode.window.activeTextEditor;
      },showErrorMessage(){},showInputBox:async()=>undefined,showQuickPick:async()=>undefined}};
  const opened=new EventEmitter(), changed=new EventEmitter(), refresh=[];
  if (retainModels) Object.assign(vscode.workspace,{textDocuments:[],
    onDidOpenTextDocument:opened.event,onDidChangeTextDocument:changed.event});
  let trusted=true;
  const workbench=createWorkbenchState(storage,config);
  const views=createViews(vscode,client,context,{workbench,projectId:project,trusted:()=>trusted,rustIndex,editRevision,layoutTrial});
  if (retainModels) provider.onDidChange(uri=>refresh.push(uri));
  return {views,client,state,vscode,commands,shown,comparisons,storage,context,panels,workbench,
    models:{opened,changed,refresh},
    read:uri=>provider.provideTextDocumentContent(uri),close:uri=>closed({uri}),
    reject:(name,code='PROJECT_FORBIDDEN')=>failures.fire([name,code]),
    trust:value=>{trusted=value;},dispose:()=>context.subscriptions.slice().reverse().forEach(item=>item.dispose())};
}

function retainedViews() {
  const f=fixture(memory(),{clear(){},resetHandles(){},readRefused:(name,code)=>
    name==='source-read' && ['PROJECT_FORBIDDEN','PROJECT_ACCESS_UNAVAILABLE'].includes(code)},null,undefined,true);
  const {opened,changed,refresh}=f.models, docs=f.vscode.workspace.textDocuments;
  function publish(uri,text,isDirty=false) {
    const doc={uri,text,isDirty,isClosed:false,lineCount:1,lineAt:()=>({text:doc.text})};
    docs.push(doc);
    opened.fire(doc);
    return doc;
  }
  async function replace(doc) {
    assert.equal(refresh.shift(),doc.uri);
    doc.text=await f.read(doc.uri);
    changed.fire({document:doc});
    assert.equal(doc.text,'Документ недоступен. После восстановления доступа откройте его заново.');
  }
  return {...f,publish,replace,refresh,changed};
}

test('a read refusal redacts visible and hidden models once without reading, writing or moving focus',async()=>{
  const f=retainedViews();
  await f.views.initialize();
  const [uri]=await f.views.openSourceRef(ref(snapshot('a')));
  const source=f.publish(uri,f.shown[0].text);
  const saved=await f.views.draftDocument(receipt(3));
  const draft=f.publish(saved.uri,await f.read(saved.uri));
  const foreign=f.publish({...uri,scheme:'file'},'local',true);
  const alias=f.publish({...uri,query:'other'},'unrelated');
  const unrelated=f.publish({...uri,path:'/other.bsl'},'private');
  const active={document:foreign};
  f.vscode.window.activeTextEditor=active;
  f.vscode.window.visibleTextEditors=[active,{document:draft}];
  const pin=f.storage.value();
  f.reject('draft-save');
  f.reject('source-read','SNAPSHOT_NOT_FOUND');
  assert.deepEqual(f.refresh,[]);
  f.reject('source-read');
  assert.deepEqual(f.refresh,[uri,saved.uri]);
  const reads=f.state.draftReads.length;
  f.state.denied=new Error('PROJECT_FORBIDDEN');
  await f.replace(source);
  await f.replace(draft);
  assert.equal(f.state.draftReads.length,reads);
  assert.deepEqual(f.refresh,[]);
  assert.equal(f.vscode.window.activeTextEditor,active);
  assert.deepEqual([foreign.text,alias.text,unrelated.text],['local','unrelated','private']);
  assert.equal(foreign.isDirty,true);
  for(const name of ['reloadWorkbench','resetWorkbench'])
    await assert.rejects(f.commands.get('rentgen.'+name)(),/PROJECT_FORBIDDEN/);
  assert.equal(f.storage.value(),pin);
  f.state.denied=null;
  await f.commands.get('rentgen.reloadWorkbench')();
  assert.equal(f.vscode.window.activeTextEditor,active);
  for(const model of [source,draft]) {
    assert.equal(await f.read(model.uri),model.text);
    assert.throws(()=>f.views.revisionBinding(model.uri),/UNKNOWN_VIEW_HANDLE/);
  }
  const fresh=await f.views.draftDocument(receipt(3));
  assert.notEqual(fresh.uri.authority,saved.uri.authority);
  assert.equal(await f.read(fresh.uri),'saved 3');
  f.close(alias.uri);
  assert.equal(await f.read(source.uri),source.text);
  source.isClosed=true;
  f.close(source.uri);
  await assert.rejects(f.read(uri),/UNKNOWN_VIEW_HANDLE/);
});

test('old provider replies arriving after reset cannot repopulate a model or displace the new grant',async()=>{
  const f=retainedViews();
  await f.views.initialize();
  const exact=ref(snapshot('a'));
  const [old]=await f.views.openSourceRef(exact);
  const pendingText=f.shown[0].text;
  f.reject('source-read','PROJECT_ACCESS_UNAVAILABLE');
  await assert.rejects(f.read(old),/UNKNOWN_VIEW_HANDLE/);
  await f.commands.get('rentgen.resetWorkbench')();
  const [fresh]=await f.views.openSourceRef(exact);
  const current=f.publish(fresh,f.shown[1].text);
  const delayed=f.publish(old,pendingText);
  await f.replace(delayed);
  delayed.text=pendingText;
  f.changed.fire({document:delayed});
  await f.replace(delayed);
  assert.deepEqual(f.refresh,[]);
  assert.equal(await f.read(fresh),pendingText);
  assert.deepEqual(f.views.revisionBinding(fresh).ref,exact);
  current.isDirty=true;
  f.reject('source-read');
  assert.deepEqual(f.refresh,[]);
  await assert.rejects(f.read(fresh),/UNKNOWN_VIEW_HANDLE/);
  current.isDirty=false;
  f.changed.fire({document:current});
  await f.replace(current);
  f.dispose();
  await assert.rejects(f.read(fresh),/TRUST_REQUIRED/);
});

test('read refusal drops cached rows, document bindings and delayed replies without touching the user buffer or saved pin',async()=>{
  const engine={clear(){},resetHandles(){},readRefused:(name,code)=>name==='draft-get'&&code==='PROJECT_FORBIDDEN'};
  const f=fixture(memory(),engine);
  await f.views.initialize();
  const [source]=await f.views.sources(), [draft]=await f.views.drafts();
  const [historic]=await f.views.history(draft.token);
  const [uri]=await f.views.openSourceRef(source.ref);
  const saved=f.storage.value(), candidate=await f.views.draftDocument(draft.receipt);
  const dirty={document:{isDirty:true,getText:()=> 'личный буфер'}};
  f.vscode.window.activeTextEditor=dirty;
  f.reject('draft-save');
  assert.deepEqual(f.views.selectedDraft(historic.token),historic.receipt);
  f.reject('draft-get','SNAPSHOT_NOT_FOUND');
  assert.deepEqual(f.views.revisionBinding(uri).ref,source.ref);
  let resume;
  f.client.source=async()=>new Promise(resolve=>{resume=resolve;});
  const pending=f.read(uri);
  const version=f.views.contextVersion();
  f.reject('draft-get');
  assert.ok(f.views.contextVersion()>version);
  assert.equal(f.views.selectedSnapshot(),null);
  assert.deepEqual(await f.views.sources(),[]);
  assert.deepEqual(await f.views.drafts(),[]);
  assert.throws(()=>f.views.selectedSource(source.token),/UNKNOWN_VIEW_HANDLE/);
  for(const item of [draft,historic])assert.throws(()=>f.views.selectedDraft(item.token),/UNKNOWN_VIEW_HANDLE/);
  for(const item of [uri,candidate.uri]) {
    assert.throws(()=>f.views.revisionBinding(item),/UNKNOWN_VIEW_HANDLE/);
    await assert.rejects(f.read(item),/UNKNOWN_VIEW_HANDLE/);
  }
  assert.equal(f.vscode.window.activeTextEditor,dirty);
  assert.equal(f.storage.value(),saved);
  assert.match(f.panels.get('rentgen.drafts').message,/PROJECT_FORBIDDEN/);
  f.client.source=async()=>source.ref.snapshot.snapshot_id;
  await f.commands.get('rentgen.reloadWorkbench')();
  assert.deepEqual(f.views.workbenchSnapshot().selection,{kind:'source',ref:source.ref});
  assert.notEqual((await f.views.drafts())[0].token,draft.token);
  assert.equal(f.vscode.window.activeTextEditor,dirty);
  resume('private after revoke');
  await assert.rejects(pending,/UNKNOWN_VIEW_HANDLE|PROJECT_FORBIDDEN/);
  assert.equal(f.storage.value(),saved);
});

test('permission recovery does not adopt a delayed draft or history from the earlier grant',async()=>{
  const engine={clear(){},resetHandles(){},readRefused:name=>name==='draft-get'};
  const f=fixture(memory(),engine);
  await f.views.initialize();
  const [draft]=await f.views.drafts();
  let draftReply,historyReply;
  const old=f.client.draft;
  f.client.draft=()=>new Promise(resolve=>{draftReply=resolve;});
  f.client.history=()=>new Promise(resolve=>{historyReply=resolve;});
  const saved=f.views.draftDocument(draft.receipt);
  const earlier=f.views.history(draft.token);
  await Promise.resolve();
  f.reject('draft-get');
  assert.equal(f.views.workbenchError(),'PROJECT_FORBIDDEN');
  f.client.draft=old;
  await f.commands.get('rentgen.reloadWorkbench')();
  assert.equal(f.views.workbenchError(),undefined);
  const fresh=await f.views.draftDocument(draft.receipt);
  const refused=assert.rejects(saved,/PROJECT_ACCESS_UNAVAILABLE/);
  draftReply({receipt:draft.receipt,text:'obsolete'});
  historyReply({items:[receipt(1)],next_before:null});
  await refused;
  assert.deepEqual(await earlier,[]);
  assert.deepEqual(f.views.revisionBinding(fresh.uri).receipt,draft.receipt);
  assert.equal(await f.read(fresh.uri),'saved 3');
});

test('revision binding accepts only a retained URI with an exact immutable source or draft',async()=>{
  const f=fixture();await f.views.initialize();
  const source=ref(snapshot('a'));
  const [uri]=await f.views.openSourceRef(source);
  assert.deepEqual(f.views.revisionBinding(uri),{ref:source,receipt:null});
  for(const change of [{scheme:'file'},{query:'q'},{fragment:'x'},{path:'/other'}])
    assert.throws(()=>f.views.revisionBinding({...uri,...change}),/UNKNOWN_VIEW_HANDLE/);
  f.close(uri);
  assert.throws(()=>f.views.revisionBinding(uri),/UNKNOWN_VIEW_HANDLE/);
  const saved=await f.views.draftDocument(receipt(3));
  const binding=f.views.revisionBinding(saved.uri);
  assert.deepEqual(binding,{ref:source,receipt:receipt(3)});
  binding.receipt.revision=9;
  assert.equal(f.views.revisionBinding(saved.uri).receipt.revision,3);
  f.trust(false);
  assert.throws(()=>f.views.revisionBinding(saved.uri),/TRUST_REQUIRED/);
});
test('compare reads two authorized modules once, discards temporary bytes and preserves the selection', async()=>{
  const f=fixture();await f.views.initialize();
  const compare=f.commands.get('rentgen.compareModules');
  const left=ref(snapshot('a')),right={...left,layer_id:'addon',raw_sha256:'d'.repeat(64)};
  f.client.sourceBatchAvailable=true;
  const other=f.views.registerSource(right);
  await assert.rejects(compare(other),/Откройте/);
  await f.views.openSourceRef(left);
  await assert.rejects(compare({ref:right}),/UNKNOWN_VIEW_HANDLE/);
  await assert.rejects(compare(f.views.registerSource(left)),/другой модуль/);
  const open=f.vscode.workspace.openTextDocument, contents=[];
  f.vscode.workspace.openTextDocument=async uri=>{const doc=await open(uri);contents.push(doc.text);return doc;};
  let requests=0;
  f.client.sourceBatch=async refs=>{requests++;assert.deepEqual(refs,[left,right]);return ['base','extension'];};
  f.client.source=async()=>{throw new Error('REAUTH_REQUIRED');};
  const uris=await compare({...other,ref:left});
  assert.deepEqual(contents,['base','extension']);
  assert.equal(requests,1);
  assert.deepEqual(f.comparisons[0].slice(0,3),['vscode.diff',...uris]);
  assert.deepEqual(f.views.workbenchSnapshot().selection.ref,left);
  for (const uri of uris) {
    await assert.rejects(f.read(uri),/REAUTH_REQUIRED/);
    f.close(uri);
    await assert.rejects(f.read(uri),/UNKNOWN_VIEW_HANDLE/);
  }
  f.dispose();
});
test('compare cannot display a stale response after selection change, failed open or trust loss',async()=>{
  for(const race of ['context','trust','second']) {
    const f=fixture();await f.views.initialize();
    const left=ref(snapshot('a')),right={...left,layer_id:'addon'};
    await f.views.openSourceRef(left);
    f.client.sourceBatchAvailable=true;
    f.client.sourceBatch=async()=>{
      if (race==='context') {await f.views.selectSnapshot(snapshot('b'));await f.views.selectSnapshot(snapshot('a'));}
      if (race==='trust') f.trust(false);
      return ['one','two'];
    };
    const open=f.vscode.workspace.openTextDocument,opened=[];
    f.vscode.workspace.openTextDocument=async uri=>{opened.push(uri);if(opened.length===2)throw new Error('STOP');return open(uri);};
    const compare=f.commands.get('rentgen.compareModules')(f.views.registerSource(right));
    if (race==='context') assert.equal(await compare,null);
    else await assert.rejects(compare,race==='trust'?/TRUST_REQUIRED/:/STOP/);
    assert.equal(f.comparisons.length,0);
    for(const uri of opened) await assert.rejects(f.read(uri),/UNKNOWN_VIEW_HANDLE/);
    f.dispose();
  }
});
function selectedRange(start, end, isReversed=true) {
  return {start:{line:0,character:start}, end:{line:0,character:end}, isReversed,
    isEqual(other) {return other.start.line===0 && other.end.line===0 &&
      other.start.character===start && other.end.character===end;}};
}
async function selectedFixture(text='😀.Заказ_2();', range=selectedRange(3,10)) {
  const f=fixture(), w=f.vscode.window, ws=f.vscode.workspace;
  const active=new f.vscode.EventEmitter(), move=new f.vscode.EventEmitter();
  const seen=[], requests=[], targets=[];
  w.onDidChangeActiveTextEditor=active.event;
  w.onDidChangeTextEditorSelection=move.event;
  w.showInputBox=async()=>assert.fail('no manual input');
  f.client.semanticAvailable=true;
  f.client.semantic=async(selected,query,args)=>{
    assert.deepEqual(selected,snapshot('a'));
    requests.push([query,args]);
    const item={kind:'definition',name:'заказ_2',path:'base/Main.bsl',line:1,sha256:'3'.repeat(64)};
    return {next_offset:null,rows:query==='definitions'
      ? [item,{...item,path:'addon/Main.bsl',sha256:'1'.repeat(64)}]
      : [{...item,kind:'site',path:'addon/Call.bsl',column:3}]};
  };
  w.showQuickPick=async(items,options)=>{seen.push(options.title);return items.at(-1);};
  const read=ws.openTextDocument;
  f.client.source=async value=>{targets.push(value);return text;};
  ws.openTextDocument=async uri=>({...await read(uri),lineCount:1,version:2,isClosed:false,isDirty:false,lineAt:()=>({text})});
  f.vscode.Range=class {constructor(...args){f.position=args;}};
  await f.views.initialize();
  await f.views.openSourceRef(ref(snapshot('a')));
  const editor=w.activeTextEditor;
  editor.selection=range;
  editor.selections=[range];
  const call=()=>f.commands.get('rentgen.referencesFromSelection')({name:'Forged',path:'base/Main.bsl'});
  return {...f,editor,doc:editor.document,seen,move,active,requests,targets,w,call,positionOf:()=>f.position};
}
test('selected references use the complete Unicode name and the declaration chosen in the other layer',async()=>{
  const f=await selectedFixture();
  await f.call();
  assert.deepEqual(f.requests,[['definitions',{name:'Заказ_2',offset:0}],
    ['references',{name:'Заказ_2',path:'addon/Main.bsl',offset:0}]]);
  assert.equal(f.seen.length,2);
  assert.ok(f.seen.every(title=>title.includes('Заказ_2')));
  assert.deepEqual(f.targets[1],{snapshot:snapshot('a'),layer_id:'addon',relative_path:'Call.bsl',raw_sha256:'3'.repeat(64)});
  assert.deepEqual(f.positionOf(),[0,3,0,3]);
  assert.equal(f.shown.length,2);
  assert.equal(f.move.listeners.size+f.active.listeners.size,0);
  const menus=require('../package.json').contributes.menus;
  for (const menu of ['commandPalette','editor/context']) {
    const item=menus[menu].find(x=>x.command==='rentgen.referencesFromSelection');
    assert.ok(item.when.includes('resourceExtname =~ /^[.]bsl$/i'));
    assert.match(item.when,/resourceScheme == rentgen-view.*editorHasSelection && !editorHasMultipleSelections/);
  }
  f.dispose();
});
test('selection search rejects a partial, non-identifier or unbound origin before consulting Core',async()=>{
  for (const [text,left,right] of [['Foo',1,3], ['Foo2',0,3], ['Имя',0,0], ['Имя',0,4], ['A.B',0,3],
    [' x',0,2], ['123',0,3], ['Ж'.repeat(513),0,513], ['𐐀X',2,3], ['X𐐀',0,1]]) {
    const f=await selectedFixture(text,selectedRange(left,right));
    await assert.rejects(f.call(),/Выделите целиком/);
    assert.deepEqual(f.requests,[]);
    f.dispose();
  }
  for (const change of [f=>{f.editor.selections.push(f.editor.selection);}, f=>{f.doc.version++;},
    f=>{f.editor.selection.end.line=1;}, f=>{f.doc.isDirty=true;}, f=>{f.doc.isClosed=true;},
    f=>{f.doc.uri.query='other';}, f=>{f.editor.document={...f.doc};},
    f=>{f.doc.uri.scheme='file';}, f=>{f.client.semanticAvailable=false;}]) {
    const f=await selectedFixture();
    change(f);
    await assert.rejects(f.call());
    assert.deepEqual(f.requests,[]);
    assert.equal(f.shown.length,1);
    f.dispose();
  }
});
test('cancelling either selection picker does not issue the next request or replace the editor',async()=>{
  for (const cancel of [1,2]) {
    const f=await selectedFixture('Имя',selectedRange(0,3,false));
    f.w.showQuickPick=async rows=>f.requests.length===cancel?undefined:rows[0];
    await f.call();
    assert.equal(f.requests.length,cancel);
    assert.equal(f.targets.length,1);
    assert.equal(f.editor,f.w.activeTextEditor);
    assert.equal(f.move.listeners.size+f.active.listeners.size,0);
    f.dispose();
  }
});
test('a stale selection cannot silently move focus while loading either page or the final source',async()=>{
  for (const when of ['definitions','picker','references','source']) {
    const f=await selectedFixture();
    const choose=f.w.showQuickPick, query=f.client.semantic, read=f.client.source;
    f.w.showQuickPick=async(...args)=>{
      if (when==='picker') f.move.fire({textEditor:f.editor,selections:[selectedRange(3,10,false)]});
      return choose(...args);
    };
    f.client.semantic=async(...args)=>{
      if (args[1]===when) {
        f.active.fire({document:f.doc});
        f.active.fire(f.editor);
      }
      return query(...args);
    };
    f.client.source=async value=>{if (when==='source') f.doc.version++;return read(value);};
    await assert.rejects(f.call(),/STALE_SEMANTIC_PAGE/);
    assert.equal(f.shown.length,1);
    assert.equal(f.seen.length,{definitions:0,picker:1,references:1,source:2}[when]);
    assert.equal(f.move.listeners.size+f.active.listeners.size,0);
    assert.equal(f.editor,f.w.activeTextEditor);
    f.dispose();
  }
});
test('semantic navigation mints a single-snapshot result and maps Unicode scalars to UTF-16', async()=>{
  const f=fixture();await f.views.initialize();
  const row={kind:'site',path:'base/Call.bsl',sha256:'f'.repeat(64),line:2,column:3};
  let seen,range;
  f.client.semantic=async selected=>({rows:[row],snapshot:selected.snapshot_id});
  f.client.source=async value=>{seen=value;return 'procedure\n😀ЯCall()';};
  const open=f.vscode.workspace.openTextDocument;
  f.vscode.workspace.openTextDocument=async uri=>{
    const doc=await open(uri);
    return {...doc,lineCount:2,lineAt:n=>({text:doc.text.split('\n')[n]})};
  };
  f.vscode.Range=class {constructor(...args){range=args;}};
  const page=await f.views.semanticPage('references',{path:'base/api.bsl',name:'Call'});
  assert.throws(()=>f.views.openSemantic({...row}),/SEMANTIC_LOCATION_UNAVAILABLE/);
  await f.views.openSemantic(page.rows[0]);
  assert.deepEqual(range,[1,3,1,3]);
  assert.deepEqual(seen,{snapshot:snapshot('a'),layer_id:'base',relative_path:'Call.bsl',raw_sha256:row.sha256});
  await f.views.selectSnapshot(snapshot('b'));
  assert.throws(()=>f.views.openSemantic(row),/STALE_SEMANTIC_PAGE/);
  assert.equal(f.shown.length,1);
});
test('unlinked picker separates event and hint, refuses a stale choice and never mints a definition',async()=>{
  const f=fixture();await f.views.initialize();
  const path='Catalogs/A/Forms/Item/Ext/Form';
  const row={kind:'handler',path:'base/'+path+'.xml',sha256:'3'.repeat(64),line:null,form_line:2,
    name:'Click',module:'base/'+path+'/Module.bsl',module_sha256:'4'.repeat(64),hint_line:3,
    unresolved:'FORM_HANDLER_NOT_FOUND',evidence:'COMMENTED_DECLARATION'};
  let target='form',range,last;
  f.client.semantic=async(s,q,args)=>{
    assert.equal(q,'unlinked');
    assert.deepEqual(args,{offset:0});
    return {counts:{handlers:4,linked:3,truncated_forms:1},rows:[row],next_offset:null};
  };
  f.client.source=async ref=>{
    last=ref;
    return ref.relative_path.endsWith('.xml')?'<Form>\n<Event>Click</Event></Form>':'//\n//\n// Procedure Click()';
  };
  const open=f.vscode.workspace.openTextDocument;
  f.vscode.workspace.openTextDocument=async uri=>{
    const doc=await open(uri);
    return {...doc,lineCount:3,lineAt:n=>({text:doc.text.split('\n')[n]})};
  };
  f.vscode.Range=class {constructor(...args){range=args;}};
  f.vscode.window.showQuickPick=async(items,options)=>{
    if(items[0].query){
      const action=items.find(i=>i.query==='unlinked');
      assert.ok(action);
      return action;
    }
    if(items[0].row){
      assert.match(options.title,/1.*неполн.*1/i);
      assert.match(items[0].label,/Click/);
      assert.match(items[0].description,/Form\.xml.*2/);
      assert.match(items[0].detail,/закомментирован.*3/i);
      return items[0];
    }
    assert.match(items[0].label,/событие.*2/i);
    assert.match(items[1].label,/подсказк.*3/i);
    if(target==='stale')await f.views.selectSnapshot(snapshot('b'));
    return items[target==='form'?0:1];
  };
  const search=f.commands.get('rentgen.semanticSearch');
  await search();
  assert.deepEqual(last,{snapshot:snapshot('a'),layer_id:'base',relative_path:path+'.xml',raw_sha256:row.sha256});
  assert.deepEqual(range,[1,0,1,0]);
  assert.throws(()=>f.views.openSemantic(row),/SEMANTIC_LOCATION_UNAVAILABLE/);
  target='hint';await search();
  assert.deepEqual(last,{snapshot:snapshot('a'),layer_id:'base',relative_path:path+'/Module.bsl',raw_sha256:row.module_sha256});
  assert.deepEqual(range,[2,0,2,0]);
  target='stale';
  await assert.rejects(search(),/STALE_SEMANTIC_PAGE/);
  assert.equal(f.shown.length,2);
  f.dispose();
});
test('unlinked absent name opens only its form, and an incomplete empty page remains explicit',async()=>{
  const f=fixture();await f.views.initialize();
  const row=Object.freeze({kind:'handler',path:'edt/Catalogs/A/Forms/F/Form.form',sha256:'3'.repeat(64),
    line:null,form_line:1,name:'Missing',hint_line:null,unresolved:'MODULE_NOT_FOUND',evidence:'MODULE_NOT_FOUND'});
  let rows=[row],message;
  f.client.semantic=async()=>({counts:{handlers:rows.length,linked:0,truncated_forms:1},rows,next_offset:null});
  f.vscode.window.showQuickPick=async items=>items[0].query?items.find(i=>i.query==='unlinked'):items[0];
  f.vscode.window.showInformationMessage=async text=>{message=text;};
  f.vscode.Range=class {};
  const open=f.vscode.workspace.openTextDocument;
  f.vscode.workspace.openTextDocument=async uri=>({...await open(uri),lineCount:1,lineAt:()=>({text:'<form/>'})});
  const search=f.commands.get('rentgen.semanticSearch');
  await f.views.semanticPage('unlinked');
  assert.throws(()=>f.views.openUnlinked({...row},'form'),/SEMANTIC_LOCATION_UNAVAILABLE/);
  assert.throws(()=>f.views.openUnlinked(row,'hint'),/SEMANTIC_LOCATION_UNAVAILABLE/);
  assert.throws(()=>f.views.openUnlinked(row,'handler'),/SEMANTIC_LOCATION_UNAVAILABLE/);
  await search();
  assert.equal(f.shown.length,1);
  assert.equal(f.views.workbenchSnapshot().selection.ref.relative_path,'Catalogs/A/Forms/F/Form.form');
  assert.throws(()=>f.views.openUnlinked(row,'form'),/STALE_SEMANTIC_PAGE/);
  rows=[];
  await search();
  assert.match(message,/Неполных форм 1/);
  f.dispose();
});
test('literal picker highlights only the exact reopened text, preserving spaces, BOM and UTF-16',async()=>{
  const f=fixture();await f.views.initialize();
  const literal=' 🧩Я ';
  f.client.textSearchAvailable=true;
  const row={kind:'text',path:'base/Code.bsp',sha256:'e'.repeat(64),line:1,column:4,length:4};
  f.client.semantic=async(s,q,args)=>{
    assert.equal(q,'text');
    assert.deepEqual(args,{name:literal,offset:0});
    return {rows:[row],read_modules:1,modules:2,total_matches:1,next_offset:null};
  };
  let range, text='\ufeff//😀'+literal;
  f.client.source=async()=>text;
  f.vscode.window.showQuickPick=async(items,options)=>{
    if(items[0].query)return items.find(i=>i.query==='text');
    assert.match(items[0].label,/Текст/);
    assert.match(options.title,/найдено 1.*1\/2/);
    return items[0];
  };
  f.vscode.window.showInputBox=async()=>literal;
  f.vscode.Range=class {constructor(...args){range=args;}};
  const open=f.vscode.workspace.openTextDocument;
  f.vscode.workspace.openTextDocument=async uri=>({...await open(uri),lineCount:1,lineAt:()=>({text})});
  const search=f.commands.get('rentgen.semanticSearch');
  await search();
  assert.deepEqual(range,[0,5,0,10]);
  text='\ufeff//😀 🧩я ';
  await assert.rejects(search(),/STALE_SEMANTIC_PAGE/);
  assert.equal(f.shown.length,1);
  f.dispose();
});
test('semantic page never follows HEAD or a late A-B-A response, and checks trust again',async()=>{
  const f=fixture();await f.views.initialize();
  let deliver;
  f.client.semantic=()=>new Promise(resolve=>{deliver=resolve;});
  const pending=f.views.semanticPage('summary');
  await f.views.selectSnapshot(snapshot('b'));await f.views.selectSnapshot(snapshot('a'));
  deliver({rows:[]});await assert.rejects(pending,/STALE_SEMANTIC_PAGE/);
  const changed=f.views.semanticPage('summary');
  f.trust(false);deliver({rows:[]});await assert.rejects(changed,/TRUST_REQUIRED/);
  assert.equal(f.state.headReads,1);
});
test('semantic picker follows a second page and opens the handler module instead of XML',async()=>{
  const f=fixture();await f.views.initialize();
  const queries=[];
  f.client.semantic=async (selected,q,args)=>{
    queries.push([q,args]);
    if(q==='definitions')return {rows:[{kind:'definition',path:'base/Form.bsl',sha256:'d'.repeat(64),name:'work',line:2}],next_offset:null};
    if(args.offset===0)return {rows:[{kind:'hypothesis',name:null,line:1,path:'base/m.bsl',sha256:'f'.repeat(64)}],next_offset:1};
    return {rows:[{kind:'handler',path:'base/Form.xml',module:'base/Form.bsl',module_sha256:'d'.repeat(64),name:'work',line:2}],next_offset:null};
  };
  let current;
  f.vscode.window.showQuickPick=async items=>items.find(item=>item.query==='references'||item.more||item.row?.kind==='handler')||items[0];
  f.vscode.window.showInputBox=async()=>'Work';
  f.vscode.Range=class{};
  f.client.source=async value=>{current=value;return 'x\ny';};
  const open=f.vscode.workspace.openTextDocument;
  f.vscode.workspace.openTextDocument=async uri=>({...await open(uri),lineCount:2,lineAt:()=>({text:'y'})});
  await f.commands.get('rentgen.semanticSearch')({path:'forged'});
  assert.equal(current.relative_path,'Form.bsl');
  assert.equal(current.raw_sha256,'d'.repeat(64));
  assert.deepEqual(queries,[['definitions',{name:'Work',offset:0}],
    ['references',{name:'Work',path:'base/Form.bsl',offset:0}],['references',{name:'Work',path:'base/Form.bsl',offset:1}]]);
});
test('second process restores exact historical snapshot and selected saved draft without reading newer head',async()=>{
  const storage=memory(),first=fixture(storage);await first.views.initialize();
  await first.views.openDraft(receipt(3));await first.workbench.drain();first.dispose();
  const second=fixture(storage);second.state.head=snapshot('b');await second.views.initialize();
  assert.deepEqual(second.views.selectedSnapshot(),snapshot('a'));assert.equal(second.state.headReads,0);
  assert.deepEqual(second.state.sourceReads,[snapshot('a')]);
  assert.deepEqual(second.views.workbenchSnapshot().selection,{kind:'draft',draft_id:receipt(3).draft_id,revision:3});
  assert.equal(second.comparisons.length,1);assert.match(second.comparisons[0][3],/v3/);
  assert.equal(second.views.draftRestoreStatus(),'direct');
  assert.deepEqual(second.comparisons[0][4],{preview:false});
  assert.ok(second.state.draftReads.every(([,revision])=>revision===3));
});
test('restored source is re-read by its exact reference and keeps the saved module query',async()=>{
  const storage=memory(),first=fixture(storage);await first.views.initialize();await first.views.search('Первый');
  const selected=(await first.views.sources())[0];await first.commands.get('rentgen.openSelection')(selected.token);first.dispose();
  const second=fixture(storage);second.state.head=snapshot('b');await second.views.initialize();
  assert.equal(second.views.workbenchSnapshot().query,'Первый');assert.equal(second.shown.length,1);
  assert.equal(second.shown[0].text,'a'.repeat(64));assert.equal(second.state.headReads,0);
});
async function sourceRestore(engine=null,layoutTrial) {
  const storage=memory(),first=fixture(storage);
  await first.views.initialize();
  const selected=(await first.views.sources())[0];
  await first.commands.get('rentgen.openSelection')(selected.token);
  first.dispose();
  const f=fixture(storage,engine,null,layoutTrial);
  f.state.head=snapshot('b');
  const opened=new f.vscode.EventEmitter(),active=new f.vscode.EventEmitter();
  Object.assign(f.vscode.workspace,{textDocuments:[],onDidOpenTextDocument:opened.event});
  Object.assign(f.vscode.window,{onDidChangeActiveTextEditor:active.event});
  f.vscode.ViewColumn={Active:-1};
  const calls=[];
  const source=f.client.source;
  f.client.source=async value=>{calls.push(value);return source(value);};
  return {...f,opened,active,calls};
}

test('first restore reauthorizes the historical source once and never caches text in a document handle',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    assert.equal(typeof engine.initialSource,'function');
    for (const direct of [false,true]) {
      const f=await sourceRestore(direct?engine:{...engine,initialSource:undefined});
      const pin=f.storage.value();
      const exact=ref(snapshot('a'));
      await f.views.initialize();
      assert.equal(f.storage.value(),pin);
      assert.equal(f.state.headReads,0);
      assert.deepEqual(f.state.sourceReads,direct?[]:[snapshot('a')]);
      assert.deepEqual(f.calls,[exact]);
      assert.deepEqual(f.views.workbenchSnapshot().selection,{kind:'source',ref:exact});
      assert.equal(f.shown.length,1);
      assert.equal(f.shown[0].text,'a'.repeat(64));
      const status=f.views.sourceRestoreStatus();
      if (direct) assert.ok(Number.isSafeInteger(status.initial_read_us) && status.initial_read_us>0);
      else assert.equal(status.initial_read_us,undefined);
      // The provider must perform a fresh check when asked a second time.
      f.state.denied=new Error('PROJECT_FORBIDDEN');
      await assert.rejects(f.read(f.shown[0].uri),/PROJECT_FORBIDDEN/);
      assert.deepEqual(f.calls,[exact,exact]);
      assert.equal(f.active.listeners.size,0);
      f.dispose();
    }
  });
test('first restore cannot publish a stale, unauthorized or unconsumed transfer or steal a dirty editor',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    for (const reason of ['dirty','denied','untrusted','changed','invalid','unconsumed','revoked']) {
      const f=await sourceRestore(engine), win=f.vscode.window, original=f.storage.value();
      const prior={document:{uri:{scheme:'file'},isDirty:false}};
      win.activeTextEditor=prior;
      const read=f.client.source;
      f.client.source=async ref=>{
        if (reason==='denied') f.state.denied=new Error('PROJECT_FORBIDDEN');
        const text=await read(ref);
        assert.equal(f.views.selectedSnapshot(),null);
        if (reason==='dirty') prior.document.isDirty=true;
        if (reason==='changed') f.views.refreshDrafts();
        if (reason==='untrusted') f.trust(false);
        if (reason==='revoked') f.reject('source-read');
        return reason==='invalid'?undefined:text;
      };
      let unused;
      if (reason==='unconsumed') f.vscode.workspace.openTextDocument=async uri=>{
        unused=uri; return {uri,text:'previous model'};
      };
      const error={denied:/PROJECT_FORBIDDEN/,untrusted:/TRUST_REQUIRED/,changed:/WORKBENCH_OPEN_UNCONFIRMED/,
        invalid:/INVALID_SOURCE_TRANSFER/,unconsumed:/WORKBENCH_OPEN_UNCONFIRMED/}[reason];
      if (error) await assert.rejects(f.views.initialize(),error);
      else await f.views.initialize();
      if (reason==='untrusted') f.trust(true);
      if (reason==='revoked') assert.equal(f.views.workbenchError(),'PROJECT_FORBIDDEN');
      if (unused) await assert.rejects(f.read(unused),/UNKNOWN_VIEW_HANDLE/);
      assert.deepEqual(f.calls,[ref(snapshot('a'))]);
      assert.deepEqual(f.state.sourceReads,[]);
      assert.equal(f.state.headReads,0);
      assert.equal(f.views.sourceRestoreStatus(),undefined);
      assert.deepEqual(f.views.selectedSnapshot(),reason==='dirty'?snapshot('a'):null);
      assert.equal(f.storage.value(),original);
      assert.equal(win.activeTextEditor,prior);
      assert.equal(f.shown.length,0);
      f.dispose();
    }
  });
test('input or blur during the first Core read defers the editor even after focus returns',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    for (const reason of ['mouse','keyboard','blur','typing']) {
      const f=await sourceRestore(engine), win=f.vscode.window;
      const prior={document:{uri:{scheme:'file'},isDirty:false}};
      win.activeTextEditor=prior;
      const [selection,state,edits]=Array.from({length:3},()=>new f.vscode.EventEmitter());
      f.vscode.TextEditorSelectionChangeKind={Keyboard:1,Mouse:2};
      win.onDidChangeTextEditorSelection=selection.event;
      win.onDidChangeWindowState=state.event;
      f.vscode.workspace.onDidChangeTextDocument=edits.event;
      const read=f.client.source;
      f.client.source=async ref=>{
        if(reason==='blur') {state.fire({focused:false});state.fire({focused:true});}
        else if(reason==='typing') edits.fire({document:prior.document,contentChanges:[{}]});
        else selection.fire({kind:reason==='mouse'?2:1});
        return read(ref);
      };
      await f.views.initialize();
      assert.equal(win.activeTextEditor,prior);
      assert.equal(f.shown.length,0);
      assert.deepEqual(f.views.selectedSnapshot(),snapshot('a'));
      assert.equal(f.views.sourceRestoreStatus(),undefined);
      assert.equal(f.calls.length,1);
      assert.deepEqual(f.state.sourceReads,[]);
      for (const event of [selection,state,edits]) assert.equal(event.listeners.size,0);
      f.dispose();
    }
  });
test('a late document or editor notification can confirm one restored source without a second open',async()=>{
  for (const immediate of [false,true]) {
    const f=await sourceRestore(), {workspace,window}=f.vscode;
    const open=workspace.openTextDocument;
    let requested=0,shows=0;
    workspace.openTextDocument=async uri=>{
      requested++;
      const doc=await open(uri);
      const publish=()=>{
        f.opened.fire({...doc,uri:{...uri,authority:'stale'}});
        workspace.textDocuments.push(doc);
        f.opened.fire(doc);
      };
      if (immediate) publish(); else setImmediate(publish);
      return undefined;
    };
    window.showTextDocument=async(doc,options)=>{
      shows++;
      assert.ok(doc?.uri,'source document is not available at showTextDocument');
      assert.equal(doc,workspace.textDocuments[0]);
      assert.equal(options.viewColumn,-1);
      assert.equal(options.preview,false);
      const publish=()=>{
        window.activeTextEditor={document:doc};
        f.active.fire(window.activeTextEditor);
      };
      if (immediate) publish(); else setImmediate(publish);
      throw new Error('Failed to show text document [object Object]');
    };
    const saved=f.storage.value();
    await f.views.initialize();
    assert.equal(f.storage.value(),saved);
    assert.equal(f.state.headReads,0);
    assert.deepEqual(f.calls,[ref(snapshot('a'))]);
    assert.equal(requested,1);
    assert.equal(shows,1);
    assert.equal(f.opened.listeners.size+f.active.listeners.size,0);
    assert.equal(window.activeTextEditor.document.text,'a'.repeat(64));
    assert.deepEqual(f.views.workbenchSnapshot().selection,{kind:'source',ref:ref(snapshot('a'))});
    f.dispose();
  }
});

test('a visible source is not confirmed until the same clean model becomes active',async()=>{
  const f=await sourceRestore(),{window}=f.vscode;
  const saved=f.storage.value();
  window.activeTextEditor={document:{uri:{scheme:'file'}}};
  let done=false,visible;
  window.showTextDocument=async doc=>{
    visible={document:doc};
    return visible;
  };
  const opening=f.views.initialize().then(()=>{done=true;});
  await new Promise(resolve=>setImmediate(resolve));
  assert.ok(visible);
  assert.equal(done,false);
  f.active.fire(window.activeTextEditor);
  assert.equal(f.active.listeners.size,1);
  window.activeTextEditor=visible;
  f.active.fire(visible);
  await opening;
  assert.equal(done,true);
  assert.equal(f.active.listeners.size,0);
  assert.equal(f.storage.value(),saved);
  assert.deepEqual(f.calls,[ref(snapshot('a'))]);
  f.dispose();
});
test('a host that publishes the active model without another event is rechecked at the deadline',async t=>{
  t.mock.timers.enable({apis:['setTimeout']});
  const f=await sourceRestore(),{window}=f.vscode;
  const before=f.storage.value();
  let doc,shows=0;
  window.showTextDocument=async value=>{doc=value;shows++;return {document:value};};
  const ready=f.views.initialize();
  await new Promise(resolve=>setImmediate(resolve));
  assert.ok(doc);
  window.activeTextEditor={document:doc};
  t.mock.timers.tick(2500);
  await ready;
  assert.deepEqual(f.views.revisionBinding(doc.uri),{ref:ref(snapshot('a')),receipt:null});
  assert.equal(shows,1);
  assert.equal(f.views.sourceRestoreStatus().path,'deferred');
  assert.equal(f.active.listeners.size,0);
  assert.equal(f.storage.value(),before);
  f.dispose();
});
async function focusEngine(t) {
  const fs=require('node:fs/promises'),path=require('node:path');
  const dir=await fs.mkdtemp(path.join(require('node:os').tmpdir(),'rentgen-focus-'));
  t.after(()=>fs.rm(dir,{recursive:true,force:true}));
  const wasm=await fs.readFile(process.env.RENTGEN_TEST_WORKBENCH_WASM);
  await fs.writeFile(path.join(dir,'workbench.wasm'),wasm);
  return require('../lib/rust-index.cjs').loadIndex(dir,require('node:crypto').createHash('sha256').update(wasm).digest('hex'));
}
test('the attachment command moves within verified BSL and keeps both dynamic alternatives visible',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t), f=fixture(memory(),engine), win=f.vscode.window;
    const {sourceText}=require('../lib/core.cjs');
    const bytes=await require('node:fs/promises').readFile(require('node:path').join(
      __dirname,'../../../rust/platform-research/fixtures/attached.bsl'));
    const digest=require('node:crypto').createHash('sha256').update(bytes).digest('hex');
    const pinned={...ref(snapshot('a')),raw_sha256:digest};
    const envelope={ref:pinned,encoding:'base64',size_bytes:bytes.length,raw_sha256:digest,data:bytes.toString('base64')};
    const positions=[], messages=[], lines=bytes.toString().split(/\r?\n/);
    const open=f.vscode.workspace.openTextDocument;
    f.vscode.workspace.openTextDocument=async uri=>({...await open(uri),version:1,
      lineAt:i=>({text:lines[i]}),lineCount:lines.length,isClosed:false,isDirty:false});
    f.vscode.Selection=class {
      constructor(line,character,last,end){
        this.anchor={line,character};this.active={line:last,character:end};
        this.start=line<last || (line===last && character<end) ? this.anchor : this.active;
      }
    };
    win.setStatusBarMessage=message=>messages.push(message);
    let reads=0;
    const read=async(r,transfer)=>{reads++;return sourceText(envelope,r,transfer);};
    f.client.source=read;
    await f.views.initialize();
    await f.views.openSourceRef(pinned);
    const editor=win.activeTextEditor;
    editor.revealRange=range=>positions.push(range);
    const jump=f.commands.get('rentgen.revealAttachment'), original=f.storage.value();
    const back=f.commands.get('rentgen.returnToComponentCall');
    const point=()=>{editor.selection={anchor:{line:8,character:27},active:{line:8,character:19}};};
    point();
    await assert.rejects(back(),/Сначала перейдите/);
    editor.selections=[editor.selection,{active:{line:1,character:4}}];
    await assert.rejects(jump(),/один курсор/);
    assert.equal(editor.selections.length,2);
    delete editor.selections;
    await jump();
    assert.equal(reads,2);
    assert.equal(positions.length,1);
    assert.deepEqual(positions[0].start,{line:1,character:4});
    assert.match(messages[0],/Delivery.*AddIn\.Route\.Fast, AddIn\.Route\.Standard.*не подтверждена/);
    const highlighted=editor.selection;
    win.activeTextEditor={...editor};
    await assert.rejects(back(),/Сначала перейдите/);
    win.activeTextEditor=editor;
    f.client.source=async()=>{throw new Error('PROJECT_FORBIDDEN');};
    await assert.rejects(back(),/PROJECT_FORBIDDEN/);
    assert.equal(editor.selection,highlighted);
    f.client.source=read;
    editor.selection={...highlighted,anchor:{line:1,character:5}};
    await assert.rejects(back(),/WORKBENCH_BINDING_MISMATCH/);
    editor.selection=highlighted;
    f.client.source=async(r,transfer)=>{
      const text=await read(r,transfer);
      editor.selection={...highlighted,anchor:{line:1,character:6}};
      return text;
    };
    await assert.rejects(back(),/STALE_SEMANTIC_PAGE/);
    assert.equal(positions.length,1);
    editor.selection=highlighted;
    f.client.source=async(r,transfer)=>{
      const text=await read(r,transfer);
      editor.selections=[highlighted,{active:{line:3,character:0}}];
      return text;
    };
    await assert.rejects(back(),/STALE_SEMANTIC_PAGE/);
    assert.equal(positions.length,1);
    assert.equal(editor.selections.length,2);
    delete editor.selections;
    f.client.source=read;
    const count=reads;
    await back({line:0,character:0});
    assert.equal(reads,count+1);
    assert.deepEqual(editor.selection.anchor,{line:8,character:27});
    assert.deepEqual(editor.selection.active,{line:8,character:19});
    assert.equal(positions.length,2);
    await assert.rejects(back(),/Сначала перейдите/);
    editor.selection={active:{line:8,character:5}};
    await jump();
    assert.match(messages.at(-1),/не найдено/);
    point();
    f.client.source=async()=>{throw new Error('PROJECT_FORBIDDEN');};
    await assert.rejects(jump(),/PROJECT_FORBIDDEN/);
    f.client.source=async(r,transfer)=>{const text=await read(r,transfer);editor.selection.active.character++;return text;};
    await assert.rejects(jump(),/STALE_SEMANTIC_PAGE/);
    point();
    f.client.source=async(r,transfer)=>{const text=await read(r,transfer);win.activeTextEditor=null;return text;};
    await assert.rejects(jump(),/STALE_SEMANTIC_PAGE/);
    win.activeTextEditor=editor;
    f.client.source=read;
    const valid=lines[1];
    lines[1]='changed';
    await assert.rejects(jump(),/STALE_SEMANTIC_PAGE/);
    lines[1]=valid;
    envelope.data=Buffer.alloc(bytes.length).toString('base64');
    await assert.rejects(jump(),/CONTENT_HASH_MISMATCH/);
    assert.equal(positions.length,2);
    assert.equal(f.shown.length,1);
    assert.equal(f.storage.value(),original);
    f.dispose();
  });
test('an unsaved working draft navigates its own text, reauthorizes and never saves or switches tabs',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const fs=require('node:fs/promises'), path=require('node:path');
    const root=await fs.mkdtemp(path.join(require('node:os').tmpdir(),'rentgen-local-call-'));
    t.after(()=>fs.rm(root,{recursive:true,force:true}));
    const engine=await focusEngine(t);
    let ui;
    const f=fixture(memory(),engine,()=>ui.editRevision()), win=f.vscode.window;
    const api=f.views, raw=await fs.readFile(path.join(__dirname,'../../../rust/platform-research/fixtures/attached.bsl'),'utf8');
    const hash=v=>require('node:crypto').createHash('sha256').update(v).digest('hex');
    const pin={...ref(snapshot('a')),raw_sha256:hash(raw)}, bytes=Buffer.from('// saved\n'+raw);
    const saved={...receipt(3),source_ref:pin,operation_id:'33333333-3333-4333-8333-333333333333'};
    const proposal={source_ref:pin,content_id:saved.proposal_content_id,original:{raw_sha256:pin.raw_sha256},
      replacement:{size_bytes:bytes.length,base64:bytes.toString('base64'),raw_sha256:hash(bytes)}};
    let reads=0,proposals=0;
    f.client.source=async(...args)=>{reads++;assert.deepEqual(args,[pin]);return raw;};
    const exact=async(...args)=>{proposals++;assert.deepEqual(args,[saved.draft_id,3]);return {receipt:saved,proposal};};
    f.client.proposal=exact;
    const edit=require('../lib/edit.cjs').createEditService({root,config,client:f.client});
    t.after(()=>{edit.dispose();f.dispose();});
    ui=require('../lib/revision-ui.cjs').createRevisionUI(f.vscode,f.context,{views:api,client:f.client,config,edit,rustIndex:engine});
    await api.initialize();
    const before=f.storage.value(), copy=await edit.open(saved);
    const text='// unsaved\n'+bytes.toString(), lines=text.split(/\r?\n/), moves=[], notes=[];
    const doc={uri:{scheme:'file',fsPath:copy.file},isDirty:true,isClosed:false,version:7,lineCount:lines.length,
      lineAt:i=>({text:lines[i]}),getText:()=>text,save:()=>assert.fail('Unexpected save')};
    const atCall={anchor:{line:10,character:27},active:{line:10,character:19}};
    const editor=win.activeTextEditor={document:doc,selection:atCall,revealRange:r=>moves.push(r)};
    f.vscode.Selection=class {
      constructor(line,character,last,end) {
        this.anchor={line,character};this.active={line:last,character:end};
      }
    };
    const focus=new f.vscode.EventEmitter();
    win.onDidChangeWindowState=focus.event;
    win.setStatusBarMessage=m=>notes.push(m);
    const jump=f.commands.get('rentgen.revealAttachment'), back=f.commands.get('rentgen.returnToComponentCall');
    await jump();
    assert.equal(reads,1);assert.equal(proposals,2);
    assert.match(notes[0],/рабочей копии.*Delivery.*Fast.*Standard/);
    const target=editor.selection;
    assert.deepEqual(target.anchor,{line:3,character:4});
    f.client.proposal=async()=>({receipt:{...saved,revision:4},proposal});
    await assert.rejects(back(),/DRAFT_REVISION_MISMATCH/);
    f.client.proposal=async()=>{throw new Error('PROJECT_FORBIDDEN');};
    await assert.rejects(back(),/PROJECT_FORBIDDEN/);
    f.client.proposal=async(...args)=>{focus.fire({focused:false});return exact(...args);};
    await assert.rejects(back(),/EDIT_BUFFER_CHANGED/);
    assert.equal(editor.selection,target);
    f.client.proposal=exact;
    await back();
    assert.deepEqual(editor.selection.anchor,atCall.anchor);
    assert.deepEqual(editor.selection.active,atCall.active);
    await assert.rejects(back(),/Сначала перейдите/);
    await jump();
    doc.version++;
    await assert.rejects(back(),/WORKBENCH_BINDING_MISMATCH/);
    editor.selection=atCall;
    await jump();
    f.client.proposal=async(...args)=>{doc.version++;return exact(...args);};
    await assert.rejects(back(),/EDIT_BUFFER_CHANGED/);
    f.client.proposal=exact;
    const other=path.join(root,'module.bsl');
    await fs.writeFile(other,bytes,{flag:'wx'});
    doc.uri={scheme:'file',fsPath:other};
    const count=reads;
    await assert.rejects(jump(),/UNKNOWN_EDIT_DOCUMENT/);
    assert.equal(reads,count);
    assert.equal(moves.length,4);
    assert.deepEqual(await fs.readFile(copy.file),bytes);
    assert.equal(doc.isDirty,true);
    assert.equal(focus.listeners.size,0);
    assert.equal(f.shown.length,0);
    assert.equal(f.storage.value(),before);
    assert.throws(()=>engine.attachmentEdit({},'\ud800'),/DOCUMENT_NOT_UTF8/);
    assert.throws(()=>engine.attachmentEdit({},'я'.repeat(524289)),/MODULE_INDEX_LIMIT/);
  });
async function activeSource(engine) {
  const f=fixture(memory(),engine), win=f.vscode.window;
  const open=f.vscode.workspace.openTextDocument, event=new f.vscode.EventEmitter();
  win.onDidChangeActiveTextEditor=event.event;
  f.vscode.workspace.openTextDocument=async uri=>({...await open(uri),version:1,isDirty:false,isClosed:false});
  await f.views.initialize();
  await f.commands.get('rentgen.openSelection')((await f.views.sources())[0].token);
  const doc=win.activeTextEditor.document;
  return {f,win,doc,event,reload:f.commands.get('rentgen.reloadWorkbench')};
}
test('reloading a verified active source beyond the handle limit reads Core each time with a single model',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    assert.equal(typeof engine.reuseSource,'function');
    assert.equal(typeof engine.repeatSource,'function');
    const {f,win,doc,event,reload}=await activeSource(engine);
    const lists=f.state.sourceReads.length;
    const original=f.storage.value(), source=f.client.source;
    const selection=Object.freeze({anchor:{line:1,character:15},active:{line:1,character:10}});
    win.activeTextEditor.selection=selection;
    let reads=0;
    f.client.source=async r=>{reads++;assert.deepEqual(r,ref(snapshot('a')));return source(r);};
    for (let i=0;i<130;i++) {
      assert.deepEqual(await reload(),snapshot('a'));
      assert.equal(win.activeTextEditor.document,doc);
      assert.equal(win.activeTextEditor.selection,selection);
      assert.equal(f.views.sourceRestoreStatus().path,'retained');
      assert.equal(f.views.sourceRestoreStatus().direct,true);
      assert.equal(event.listeners.size,0);
    }
    assert.equal(f.shown.length,1);
    assert.equal(reads,130);
    assert.equal(f.state.sourceReads.length,lists);
    assert.equal(f.storage.value(),original);
    assert.deepEqual(f.views.revisionBinding(doc.uri),{ref:ref(snapshot('a')),receipt:null});
    f.client.source=async()=>{throw new Error('PROJECT_FORBIDDEN');};
    await assert.rejects(reload(),/PROJECT_FORBIDDEN/);
    assert.equal(f.state.sourceReads.length,lists);
    assert.equal(f.views.selectedSnapshot(),null);
    assert.equal(f.views.sourceRestoreStatus(),undefined);
    assert.equal(event.listeners.size,0);
    assert.equal(f.storage.value(),original);
    f.dispose();
  });
test('a new filter and an older WASM each require catalog authorization before the exact read',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    for (const variant of ['filter','older']) {
      const {f,reload}=await activeSource(variant==='older'?{...engine,repeatSource:undefined}:engine);
      const calls=[],sources=f.client.sources,source=f.client.source;
      if (variant==='filter') await f.workbench.save({...f.views.workbenchSnapshot(),query:'Первый'});
      f.client.sources=async (...args)=>{calls.push('list');return sources(...args);};
      f.client.source=async (...args)=>{calls.push('read');return source(...args);};
      await reload();
      assert.deepEqual(calls,['list','read']);
      assert.equal(f.views.sourceRestoreStatus().direct,false);
      if (variant==='filter') {
        calls.length=0;
        await reload();
        assert.deepEqual(calls,['read']);
        assert.equal(f.views.sourceRestoreStatus().direct,true);
      }
      f.dispose();
    }
  });
test('a stale model, closed handle or different document instance must not reuse its view',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    for(const change of ['version','closed','replacement']) {
      const {f,win,doc,reload}=await activeSource(engine);
      if (change==='version') doc.version++;
      if (change==='closed') {doc.isClosed=true;f.close(doc.uri);}
      if (change==='replacement') win.activeTextEditor={document:{...doc}};
      await reload();
      assert.equal(f.shown.length,2);
      assert.notEqual(win.activeTextEditor.document.uri.authority,doc.uri.authority);
      f.dispose();
    }
  });
test('never take back focus or claim reuse if the live document changes during Core verification',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    for (const change of ['switch','return','dirty','closed','version']) {
      const {f,win,doc,event,reload}=await activeSource(engine);
      const prior=win.activeTextEditor, other={document:{uri:{scheme:'file'}}};
      const original=f.storage.value();
      f.client.source=async()=>{
        if (change==='switch'||change==='return') {win.activeTextEditor=other;event.fire(other);}
        if (change==='return') {win.activeTextEditor=prior;event.fire(prior);}
        if (change==='dirty') doc.isDirty=true;
        if (change==='closed') {doc.isClosed=true;f.close(doc.uri);}
        if (change==='version') doc.version++;
        return doc.text;
      };
      await assert.rejects(reload(),/WORKBENCH_SHOW_UNCONFIRMED/);
      assert.equal(f.views.sourceRestoreStatus(),undefined);
      assert.equal(win.activeTextEditor,change==='switch'?other:prior);
      assert.equal(f.shown.length,1);
      assert.equal(f.storage.value(),original);
      assert.equal(event.listeners.size,0);
      f.dispose();
    }
  });
test('Theia initial draft comparison yields to typing, blur and selection changes without replacing the pin',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    assert.equal(typeof engine.beforeDraft,'function');
    t.mock.timers.enable({apis:['setTimeout']});
    const flush=()=>new Promise(resolve=>setImmediate(resolve));
    for(const stage of ['stable','background','dirty','blur','switch','keyboard','layout']) {
      const store=memory(),first=fixture(store);
      await first.views.initialize();await first.views.openDraft(receipt(3));
      await first.workbench.drain();first.dispose();
      const original=store.value(),f=fixture(store,engine),win=f.vscode.window;
      f.vscode.env={appName:'Theia IDE'};
      win.state={focused:stage!=='background'};
      win.activeTextEditor={document:{isDirty:false,isClosed:false}};
      const events=Array.from({length:4},()=>new f.vscode.EventEmitter());
      const [active,focus,selection,visible]=events;
      win.onDidChangeActiveTextEditor=active.event;
      win.onDidChangeWindowState=focus.event;
      win.onDidChangeTextEditorSelection=selection.event;
      win.onDidChangeVisibleTextEditors=visible.event;
      f.vscode.TextEditorSelectionChangeKind={Mouse:2,Keyboard:1};
      const started=f.views.initialize();
      await flush();
      assert.equal(f.comparisons.length,0,stage);
      if(stage==='dirty') win.activeTextEditor.document.isDirty=true;
      if(stage==='blur') {focus.fire({focused:false});focus.fire({focused:true});}
      if(stage==='switch') {win.activeTextEditor={document:{isDirty:false}};active.fire(win.activeTextEditor);}
      if(stage==='keyboard') selection.fire({kind:1});
      if(stage==='layout') visible.fire([]);
      const prior=win.activeTextEditor;
      t.mock.timers.tick(1100);await flush();
      if(stage==='layout') assert.equal(f.comparisons.length,0);
      t.mock.timers.tick(200);await flush();
      await started;
      const show=stage==='stable'||stage==='layout';
      assert.equal(f.views.draftRestoreStatus(),show?'passive':'deferred',stage);
      assert.equal(f.comparisons.length,show?1:0,stage);
      if(show) assert.deepEqual(f.comparisons[0][4],{preview:false,preserveFocus:true});
      assert.equal(win.activeTextEditor,prior);
      assert.equal(store.value(),original);
      assert.deepEqual(f.views.workbenchSnapshot().selection,{kind:'draft',draft_id:receipt(3).draft_id,revision:3});
      assert.ok(events.every(e=>!e.listeners.size));
      assert.equal(f.views.workbenchError(),undefined);
      if(stage==='keyboard') {
        await f.views.openDraft(receipt(3));
        assert.deepEqual(f.comparisons[0][4],{preview:false});
      }
      f.dispose();
    }
  });
test('Theia counts only an uninterrupted Core read and preserves a full quiet interval',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    assert.equal(typeof engine.layoutOverlap,'function');
    t.mock.timers.enable({apis:['setTimeout']});
    const flush=()=>new Promise(resolve=>setImmediate(resolve));
    let clock=10000000000n;
    t.mock.method(process.hrtime,'bigint',()=>clock);
    for (const stage of ['stable','slow','visibility','hidden','background','old','unsupported','late','switched','returned','silent',
                         'typing','blur','late-key']) {
      const f=await sourceRestore(stage==='old'?{...engine,layoutOverlap:undefined}:engine);
      const {window:win,workspace,EventEmitter}=f.vscode;
      const signals=Array.from({length:4},()=>new EventEmitter());
      const [visible,selection,edits,focus]=signals;
      const previous={document:{uri:{scheme:'file'},isClosed:false,isDirty:false}};
      win.activeTextEditor=previous;
      win.visibleTextEditors=stage==='hidden'?[]:[previous];
      win.state={focused:stage!=='background'};
      win.onDidChangeTextEditorSelection=selection.event;
      if (stage!=='unsupported') win.onDidChangeVisibleTextEditors=visible.event;
      win.onDidChangeWindowState=focus.event;
      workspace.onDidChangeTextDocument=edits.event;
      f.vscode.TextEditorSelectionChangeKind={Keyboard:1,Mouse:2};
      f.vscode.env={appName:'Theia IDE'};
      const initial=f.storage.value(), source=f.client.source;
      f.client.source=async pin=>{
        clock+=stage==='slow'?3000000000n:341999000n;
        if (stage==='visibility') visible.fire([previous]);
        if (stage==='background') {win.state.focused=true;focus.fire({focused:true});}
        if (stage==='switched'||stage==='returned'||stage==='silent') {
          win.activeTextEditor={document:{uri:{scheme:'file'},isDirty:false}};
          if (stage!=='silent') f.active.fire(win.activeTextEditor);
          if(stage==='returned') {win.activeTextEditor=previous;f.active.fire(previous);}
        }
        if (stage==='typing') edits.fire({document:previous.document,contentChanges:[{}]});
        if (stage==='blur') {focus.fire({focused:false});focus.fire({focused:true});}
        return source(pin);
      };
      const done=f.views.initialize().then(()=>null,e=>e.message);
      await flush();
      const cancelled=['switched','returned','silent','typing','blur'].includes(stage);
      const overlap=stage==='slow'?900:['stable','late','late-key'].includes(stage)?341:0;
      t.mock.timers.tick(1100-overlap-1);await flush();
      assert.equal(f.shown.length,0,stage);
      if (stage==='late') visible.fire([previous]);
      if (stage==='late-key') selection.fire({kind:1});
      t.mock.timers.tick(1);await flush();
      if (stage==='late') {
        t.mock.timers.tick(199);await flush();
        assert.equal(f.shown.length,0);
        t.mock.timers.tick(1);await flush();
      }
      assert.equal(await done,stage==='late-key'?'WORKBENCH_FOCUS_ELSEWHERE':null,stage);
      if (cancelled || stage==='late-key') {
        assert.equal(f.shown.length,0,stage);
        assert.equal(f.views.sourceRestoreStatus(),undefined);
      } else {
        assert.equal(f.shown.length,1,stage);
        const status=f.views.sourceRestoreStatus();
        assert.equal(status.layout_overlap_ms,overlap,stage);
        assert.equal(status.layout_ms,stage==='late'?1300:1100,stage);
      }
      assert.deepEqual(f.calls,[ref(snapshot('a'))]);
      assert.equal(f.storage.value(),initial);
      for(const event of [f.active,...signals]) assert.equal(event.listeners.size,0,stage);
      f.dispose();
    }
  });
test('empty Theia cannot spend a read as settled layout before a late file appears',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    t.mock.timers.enable({apis:['setTimeout']});
    let now=1000000000n;
    t.mock.method(process.hrtime,'bigint',()=>now);
    const flush=()=>new Promise(resolve=>setImmediate(resolve));
    for (const stage of ['empty','late','typing']) {
      const f=await sourceRestore(engine),win=f.vscode.window;
      const [visible,focus,selection]=Array.from({length:3},()=>new f.vscode.EventEmitter());
      f.vscode.env={appName:'Theia IDE'};
      win.state={focused:true};
      win.visibleTextEditors=[];
      win.onDidChangeVisibleTextEditors=visible.event;
      win.onDidChangeWindowState=focus.event;
      win.onDidChangeTextEditorSelection=selection.event;
      f.vscode.TextEditorSelectionChangeKind={Keyboard:1,Mouse:2};
      const source=f.client.source;
      f.client.source=async pin=>{now+=430000000n;return source(pin);};
      const done=f.views.initialize().then(()=>null,e=>e.message);
      await flush();
      t.mock.timers.tick(670);await flush();
      assert.equal(f.shown.length,0);
      t.mock.timers.tick(430);await flush();
      assert.equal(f.shown.length,0);
      if (stage!=='empty') {
        const file={document:{uri:{scheme:'file'},isDirty:false,isClosed:false}};
        win.activeTextEditor=file;win.visibleTextEditors=[file];
        f.active.fire(file);visible.fire([file]);
        if (stage==='typing') selection.fire({kind:1});
      }
      t.mock.timers.tick(200);await flush();
      if (stage==='late') {
        assert.equal(f.shown.length,0);
        t.mock.timers.tick(200);await flush();
      }
      assert.equal(await done,stage==='typing'?'WORKBENCH_FOCUS_ELSEWHERE':null,stage);
      assert.equal(f.shown.length,stage==='typing'?0:1);
      if (stage!=='typing') {
        assert.equal(f.views.sourceRestoreStatus().layout_overlap_ms,0);
        assert.equal(f.views.sourceRestoreStatus().layout_ms,stage==='empty'?1300:1500);
      }
      assert.deepEqual(f.calls,[ref(snapshot('a'))]);
      for (const event of [visible,focus,selection,f.active]) assert.equal(event.listeners.size,0);
      f.dispose();
    }
  });
test('only the ordinary installed Theia trial observes the exact layout calls and tab counts',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    t.mock.timers.enable({apis:['setTimeout']});
    const flush=()=>new Promise(resolve=>setImmediate(resolve));
    for (const [phase,probe,record] of [[undefined,true,false],['reload-1',false,false],
        ['reload-01',true,false],['visible-1',true,false],['nav-reopen',true,false],['reload-1',true,true]]) {
      const calls=[];
      let read,tabReads=0;
      const f=await sourceRestore({...engine,
        layoutOverlap(state) {read=structuredClone(state);return engine.layoutOverlap(state);},
        beforeShow(frame) {
          const wait_ms=engine.beforeShow(frame);
          calls.push({frame:structuredClone(frame),wait_ms});
          return wait_ms;
        }},phase);
      const win=f.vscode.window, visible=new f.vscode.EventEmitter(),focus=new f.vscode.EventEmitter();
      f.vscode.env={appName:'Theia IDE'};
      f.vscode.extensions={getExtension:id=>probe && id==='rentgen-verification.editor-workbench-acceptance'?{}:undefined};
      win.state={focused:true};
      win.visibleTextEditors=[];
      win.onDidChangeVisibleTextEditors=visible.event;
      win.onDidChangeWindowState=focus.event;
      Object.defineProperty(win,'tabGroups',{get(){
        tabReads++;
        if (tabReads===1) throw new Error('unavailable');
        return {all:[{tabs:win.visibleTextEditors.map(()=>({label:'private'}))}]};
      }});
      const done=f.views.initialize();
      await flush();
      t.mock.timers.tick(1100);await flush();
      assert.equal(f.shown.length,0);
      const file={document:{uri:{scheme:'file',path:'private'},isDirty:false,isClosed:false}};
      win.activeTextEditor=file;win.visibleTextEditors=[file];
      f.active.fire(file);visible.fire([file]);
      t.mock.timers.tick(200);await flush();
      assert.equal(f.shown.length,0);
      t.mock.timers.tick(200);await done;
      const status=f.views.sourceRestoreStatus();
      assert.equal(status.layout_ms,1500);
      assert.equal(f.shown.length,1);
      assert.equal(tabReads,record?4:0);
      assert.equal(Object.hasOwn(status,'layout_trace'),record);
      if (record) {
        const trace=status.layout_trace;
        assert.deepEqual(trace,{read,rounds:calls.map((call,i)=>({...call,
          visible:i<2?0:1,tabs:i===0?null:i===1?0:1}))});
        assert.deepEqual(calls.map(c=>c.wait_ms),[1100,200,200,0]);
        assert.deepEqual(calls.map(c=>c.frame.changed),[false,false,true,false]);
        assert.ok([trace,trace.read,trace.rounds,...trace.rounds,...trace.rounds.map(r=>r.frame)].every(Object.isFrozen));
        assert.ok(!JSON.stringify(trace).includes('private'));
        await f.commands.get('rentgen.reloadWorkbench')();
        assert.ok(!Object.hasOwn(f.views.sourceRestoreStatus(),'layout_trace'));
      }
      f.dispose();
    }
  });
test('startup layout can restore a file after activation but before the first source show',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    t.mock.timers.enable({apis:['setTimeout']});
    const f=await sourceRestore(engine),win=f.vscode.window;
    f.vscode.env={appName:'Theia IDE'};
    win.state={focused:true};
    const visible=new f.vscode.EventEmitter();
    win.onDidChangeVisibleTextEditors=visible.event;
    const file={document:{uri:{scheme:'file'},isDirty:false,isClosed:false}};
    const previous=f.storage.value();
    let restoring=true,shows=0;
    win.showTextDocument=async document=>{
      shows++;
      // The restored layout can displace an open request before the
      // shell publishes a visible editor to the extension host.
      if(restoring) throw new Error('Failed to show text document during layout');
      const target={document};
      win.activeTextEditor=target; win.visibleTextEditors=[target];
      f.active.fire(target);
      return target;
    };
    const opening=f.views.initialize();
    const settled=opening.then(()=>null,error=>error.message);
    await new Promise(resolve=>setImmediate(resolve));
    t.mock.timers.tick(900);
    win.activeTextEditor=file;win.visibleTextEditors=[file];
    f.active.fire(file);visible.fire([file]);
    restoring=false;
    for(let i=0;i<16;i++) {
      t.mock.timers.tick(250);
      await new Promise(resolve=>setImmediate(resolve));
    }
    assert.equal(await settled,null);
    assert.equal(f.views.sourceRestoreStatus().layout_ms,1300);
    assert.equal(shows,1);
    assert.equal(win.activeTextEditor.document.uri.scheme,'rentgen-view');
    assert.equal(file.document.isDirty,false);
    assert.equal(f.active.listeners.size+visible.listeners.size,0);
    assert.deepEqual(f.calls,[ref(snapshot('a'))]);
    assert.equal(f.storage.value(),previous);
    f.dispose();
  });
test('Theia never shows over an interrupted startup and releases every listener',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    t.mock.timers.enable({apis:['setTimeout']});
    for (const why of ['editor','mouse','keyboard','modified','dirty','blur','trust','churn','background','explicit']) {
      const f=await sourceRestore(engine), {window:win,workspace,EventEmitter}=f.vscode;
      f.vscode.env={appName:'Theia IDE'};
      f.vscode.TextEditorSelectionChangeKind={Keyboard:1,Mouse:2,Command:3};
      const file={document:{uri:{scheme:'file'},isDirty:false,isClosed:false}};
      win.state={focused:why!=='background'};
      win.activeTextEditor=file;
      const events=Array.from({length:4},()=>new EventEmitter());
      const [visible,selection,changed,focus]=events;
      win.onDidChangeVisibleTextEditors=visible.event;
      win.onDidChangeTextEditorSelection=selection.event;
      win.onDidChangeWindowState=focus.event;
      workspace.onDidChangeTextDocument=changed.event;
      let shows=0;
      win.showTextDocument=async document=>{shows++;win.activeTextEditor={document};return win.activeTextEditor;};
      const before=f.storage.value();
      const loading=why==='explicit'?f.commands.get('rentgen.reloadWorkbench')():f.views.initialize();
      const done=loading.then(()=>null,e=>e.message);
      await new Promise(resolve=>setImmediate(resolve));
      if (why==='editor') f.active.fire({document:{uri:{scheme:'file'},isDirty:false}});
      if (why==='mouse'||why==='keyboard') selection.fire({kind:why==='mouse'?2:1});
      if (why==='modified') changed.fire({document:file.document,contentChanges:[{}]});
      if (why==='dirty') file.document.isDirty=true;
      if (why==='blur') {focus.fire({focused:false});focus.fire({focused:true});}
      if (why==='trust') f.trust(false);
      for(let i=0;i<10;i++) {
        if (why==='churn') visible.fire([file]);
        t.mock.timers.tick(i===0?1100:200);
        await new Promise(resolve=>setImmediate(resolve));
      }
      const outcome=await done;
      if (why==='explicit') {
        assert.equal(outcome,null);
        assert.equal(f.views.sourceRestoreStatus().layout_ms,0);
        assert.equal(shows,1);
      } else {
        const error=({dirty:'WORKBENCH_SHOW_UNCONFIRMED',trust:'TRUST_REQUIRED',
          churn:'WORKBENCH_FOCUS_UNAVAILABLE',background:'WORKBENCH_FOCUS_UNAVAILABLE'})[why];
        assert.equal(outcome,error??'WORKBENCH_FOCUS_ELSEWHERE',why);
        assert.equal(shows,0,why);
        assert.equal(win.activeTextEditor,file);
        assert.equal(f.views.sourceRestoreStatus(),undefined);
      }
      assert.equal(f.storage.value(),before);
      for(const emitter of [f.active,...events]) assert.equal(emitter.listeners.size,0,why);
      f.dispose();
    }
  });
test('Rust allows a single focus request only for an unclaimed, already selected tab in the foreground',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    assert.equal(typeof engine.restoreFocus,'function');
    t.mock.timers.enable({apis:['setTimeout']});
    for (const stage of ['active','late','focus','never','wrong','elsewhere','closed','background','hidden',
        'blur','tab','dirtyTab','duplicate','explicit','selectedThenLeft','replaced','trust','unbound','changed']) {
      const f=await sourceRestore(engine), {window}=f.vscode, state=new f.vscode.EventEmitter();
      const before=f.storage.value();
      window.state={focused:stage!=='background'};
      window.onDidChangeWindowState=state.event;
      let shows=0,original;
      window.showTextDocument=async(doc,options)=>{
        shows++;
        assert.equal(options.preview,false);
        assert.equal(options.viewColumn,-1);
        assert.ok(shows<=2);
        const target={document:doc};
        if (shows===1) {
          original=doc;
          const other={document:{uri:{scheme:'file'}}};
          window.visibleTextEditors=stage==='hidden'?[]:[target];
          if(stage==='duplicate') window.visibleTextEditors.push({document:doc});
          if(stage==='replaced') window.visibleTextEditors=[{document:{...doc}}];
          window.tabGroups={activeTabGroup:{activeTab:{isActive:true,isDirty:stage==='dirtyTab',
            input:{uri:stage==='tab'?other.document.uri:doc.uri}}}};
          if(stage==='active') window.activeTextEditor=target;
          if(stage==='elsewhere') window.activeTextEditor=other;
          if(stage==='wrong') window.activeTextEditor={document:{...doc}};
          if(stage==='closed') doc.isClosed=true;
          if(stage==='blur') {state.fire({focused:false});state.fire({focused:true});}
          if(stage==='selectedThenLeft') {f.active.fire(other);f.active.fire(undefined);}
          if(stage==='unbound') f.close(doc.uri);
          if(stage==='trust') f.trust(false);
        } else {
          assert.equal(doc,original);
          if(stage==='changed') doc.isDirty=true;
          if(stage!=='never') window.activeTextEditor=target;
        }
        return target;
      };
      const ok=['focus','active','late'].includes(stage);
      const error=({never:'WORKBENCH_FOCUS_UNCONFIRMED',elsewhere:'WORKBENCH_FOCUS_ELSEWHERE',
        hidden:'WORKBENCH_NOT_VISIBLE',closed:'WORKBENCH_SHOW_UNCONFIRMED',changed:'WORKBENCH_SHOW_UNCONFIRMED',
        wrong:'WORKBENCH_MODEL_CHANGED',duplicate:'WORKBENCH_MODEL_CHANGED',replaced:'WORKBENCH_MODEL_CHANGED',
        unbound:'UNKNOWN_VIEW_HANDLE',trust:'TRUST_REQUIRED'})[stage]??'WORKBENCH_FOCUS_UNAVAILABLE';
      const opening=stage==='explicit'?f.commands.get('rentgen.reloadWorkbench')():f.views.initialize();
      const checked=ok?opening:assert.rejects(opening,new RegExp(error),stage);
      await new Promise(resolve=>setImmediate(resolve));
      assert.equal(shows,1,stage);
      if (stage==='late') window.activeTextEditor={document:original};
      t.mock.timers.tick(2500);
      await new Promise(resolve=>setImmediate(resolve));
      if(stage==='never') t.mock.timers.tick(2500);
      await checked;
      assert.equal(shows,['focus','never','changed'].includes(stage)?2:1,stage);
      if (ok) {
        assert.equal(window.activeTextEditor.document,original);
        assert.equal(f.views.sourceRestoreStatus().path,({active:'direct',late:'deferred',focus:'refocused'})[stage]);
        assert.ok(f.views.sourceRestoreStatus().elapsed_us>0);
      } else assert.equal(f.views.sourceRestoreStatus(),undefined);
      assert.equal(f.active.listeners.size+state.listeners.size,0);
      assert.deepEqual(f.calls,[ref(snapshot('a'))]);
      assert.equal(f.storage.value(),before);
      f.dispose();
    }
  });
test('an acknowledged visible tab can receive delayed activation without showing over the prior editor',
  {skip:!process.env.RENTGEN_TEST_WORKBENCH_WASM},async t=>{
    const engine=await focusEngine(t);
    t.mock.timers.enable({apis:['setTimeout']});
    for(const stage of ['late','never','moved','hidden','wrong','dirty','prior-dirty','untrusted','other-tab','unacknowledged']) {
      const f=await sourceRestore(engine), win=f.vscode.window, before=f.storage.value();
      const prior={document:{uri:{scheme:'file'},isDirty:false,isClosed:false}};
      win.activeTextEditor=prior;win.state={focused:true};
      let target,shows=0;
      win.showTextDocument=async doc=>{
        assert.equal(++shows,1);
        target={document:doc};
        win.visibleTextEditors=stage==='hidden'?[]:[target];
        win.tabGroups={activeTabGroup:{activeTab:{isActive:true,isDirty:false,
          input:{uri:stage==='other-tab'?prior.document.uri:doc.uri}}}};
        if(stage==='moved'){f.active.fire(undefined);f.active.fire(prior);}
        return stage==='unacknowledged'?prior:target;
      };
      const opening=f.views.initialize();
      const wait=stage==='late'?opening:assert.rejects(opening,stage.endsWith('dirty')?/SHOW_UNCONFIRMED/:
        stage==='untrusted'?/TRUST_REQUIRED/:stage==='wrong'?/MODEL_CHANGED/:/FOCUS_ELSEWHERE/);
      // Observe a rejection before the fake timers have advanced through both windows.
      let outcome;wait.then(()=>{outcome=true;},e=>{outcome=e;});
      await new Promise(resolve=>setImmediate(resolve));
      t.mock.timers.tick(2500);
      await new Promise(resolve=>setImmediate(resolve));
      assert.equal(win.activeTextEditor,prior);
      if(['moved','hidden','other-tab','unacknowledged'].includes(stage)) assert.equal(outcome,true,stage);
      else {
        assert.equal(outcome,undefined,stage);
        if(stage==='dirty') target.document.isDirty=true;
        if(stage==='prior-dirty') prior.document.isDirty=true;
        if(stage==='untrusted') f.trust(false);
        if(stage==='never') t.mock.timers.tick(2500);
        else {
          win.activeTextEditor=stage==='wrong'?{document:{...target.document}}:target;
          f.active.fire(win.activeTextEditor);
        }
      }
      await wait;
      assert.equal(f.views.sourceRestoreStatus()?.path,stage==='late'?'deferred':undefined);
      assert.equal(shows,1);
      assert.equal(f.active.listeners.size,0);
      assert.equal(f.storage.value(),before);
      assert.deepEqual(f.calls,[ref(snapshot('a'))]);
      f.dispose();
    }
  });

test('a successful show cannot confirm missing focus, a substituted model, or an invalid handle',async t=>{
  t.mock.timers.enable({apis:['setTimeout']});
  for (const state of ['visible','wrong','closed','dirty','removed']) {
    const f=await sourceRestore(),{window}=f.vscode;
    const saved=f.storage.value();
    window.showTextDocument=async doc=>{
      if(state!=='visible') window.activeTextEditor={document:state==='wrong'?{...doc}:doc};
      if(state==='closed') doc.isClosed=true;
      if(state==='dirty') doc.isDirty=true;
      if(state==='removed') f.close(doc.uri);
      return {document:doc};
    };
    const refused=assert.rejects(f.views.initialize(),/WORKBENCH_SHOW_UNCONFIRMED|UNKNOWN_VIEW_HANDLE/);
    await new Promise(resolve=>setImmediate(resolve));
    t.mock.timers.tick(2500);
    await refused;
    assert.equal(f.active.listeners.size,0);
    assert.equal(f.storage.value(),saved);
    assert.deepEqual(f.calls,[ref(snapshot('a'))]);
    f.dispose();
  }
});
test('late display never hides a different error, wrong document, dirty editor or lost trust',async()=>{
  for (const cause of ['denied','other','dirty','trust','closed']) {
    const f=await sourceRestore(), {window}=f.vscode;
    const saved=f.storage.value();
    window.showTextDocument=async doc=>{
      const editor={document:cause==='other'?{...doc}:doc};
      window.activeTextEditor=editor;
      if (cause==='denied') throw new Error('PROJECT_FORBIDDEN');
      if (cause==='dirty') doc.isDirty=true;
      if (cause==='trust') f.trust(false);
      if (cause==='closed') doc.isClosed=true;
      throw new Error('Failed to show text document [object Object]');
    };
    await assert.rejects(f.views.initialize(),cause==='denied'?/PROJECT_FORBIDDEN/:/WORKBENCH_SHOW_UNCONFIRMED|TRUST_REQUIRED|Failed to show text document/);
    assert.equal(f.storage.value(),saved);
    assert.equal(f.state.headReads,0);
    assert.equal(f.opened.listeners.size+f.active.listeners.size,0);
    f.dispose();
  }
});
test('an unconfirmed model expires, unsubscribes and keeps the previous pin',async t=>{
  t.mock.timers.enable({apis:['setTimeout']});
  const f=await sourceRestore(), saved=f.storage.value();
  f.vscode.workspace.openTextDocument=async()=>undefined;
  const refused=assert.rejects(f.views.initialize(),/WORKBENCH_OPEN_UNCONFIRMED/);
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(f.opened.listeners.size,1);
  t.mock.timers.tick(2500);
  await refused;
  assert.equal(f.opened.listeners.size,0);
  assert.equal(f.state.headReads,0);
  assert.equal(f.storage.value(),saved);
  assert.deepEqual(f.shown,[]);
  f.dispose();
});

if (process.env.RENTGEN_MEASURE_RESTORE==='1') test('measure ordinary pinned source restoration',async t=>{
  // Host adapter only. Keep the same fixture on both sides. No disk access,
  // CLI, workbench process or delayed notifications inside the timed loop.
  const engine=process.env.RENTGEN_TEST_WORKBENCH_WASM?await focusEngine(t):null;
  const f=await sourceRestore(engine),count=4096;
  const focus=new f.vscode.EventEmitter();
  f.vscode.window.onDidChangeWindowState=focus.event;
  let seen=0;
  f.vscode.window.showTextDocument=async doc=>{
    assert.equal(doc.text,'a'.repeat(64));
    f.vscode.window.activeTextEditor={document:doc};
    seen++;
  };
  async function iteration() {
    await f.views.initialize();
    f.close(f.vscode.window.activeTextEditor.document.uri);
    f.vscode.window.activeTextEditor=null;
    f.state.sourceReads.length=0;
    f.calls.length=0;
  }
  for (let i=0;i<256;i++) await iteration();
  const started=process.hrtime.bigint();
  for (let i=0;i<count;i++) await iteration();
  const elapsed=Number(process.hrtime.bigint()-started);
  assert.equal(seen,count+256);
  assert.equal(f.state.headReads,0);
  assert.equal(f.opened.listeners.size+f.active.listeners.size+focus.listeners.size,0);
  console.log('RENTGEN_RESTORE', JSON.stringify({count,ns:elapsed,rss_kib:process.resourceUsage().maxRSS}));
  f.dispose();
});
test('a failed restore cannot replace a saved selection with an unverified empty context',async()=>{
  const storage=memory(),first=fixture(storage);
  await first.views.initialize();
  await first.views.search('Договор');
  await first.views.openDraft(receipt(2));
  first.dispose();
  const saved=storage.value(),second=fixture(storage);
  second.state.head=snapshot('b');
  second.state.denied=new Error('PROJECT_FORBIDDEN');
  await assert.rejects(second.views.initialize(),/PROJECT_FORBIDDEN/);
  second.vscode.window.showInputBox=async()=> 'другое';
  const error=await second.commands.get('rentgen.searchSources')().then(()=>null,error=>error);
  assert.equal(storage.value(),saved);
  assert.match(error?.message,/SNAPSHOT_REQUIRED/);
  assert.equal(second.state.headReads,0);
  second.state.denied=null;
  await second.commands.get('rentgen.reloadWorkbench')();
  assert.deepEqual(second.views.selectedSnapshot(),snapshot('a'));
  assert.equal(second.views.workbenchSnapshot().selection.revision,2);
  assert.equal(second.views.workbenchSnapshot().query,'Договор');
  await second.views.search('другое');
  assert.equal(storage.value().query,'другое');
});
test('reset cannot erase a saved pin or replace local text when Core refuses the head',async()=>{
  const f=fixture();
  await f.views.initialize();
  await f.views.search('Первый');
  const [source]=await f.views.sources();
  await f.commands.get('rentgen.openSelection')(source.token);
  const prior=f.storage.value();
  const local={document:{isDirty:true, getText:()=> 'не сохранено'}};
  f.vscode.window.activeTextEditor=local;
  f.state.denied=new Error('PROJECT_FORBIDDEN');
  await assert.rejects(f.commands.get('rentgen.resetWorkbench')(),/PROJECT_FORBIDDEN/);
  assert.equal(f.storage.value(),prior);
  assert.equal(f.vscode.window.activeTextEditor,local);
  f.state.denied=null;
  f.state.head=snapshot('b');
  await f.commands.get('rentgen.reloadWorkbench')();
  assert.deepEqual(f.views.workbenchSnapshot(),{snapshot:snapshot('a'),query:'Первый',
    selection:{kind:'source',ref:source.ref}});
  assert.equal(f.vscode.window.activeTextEditor,local);
});

test('reset never publishes an intermediate clear or changes the active pin after a failed write',async()=>{
  const f=fixture();
  await f.views.initialize();
  await f.views.search('Первый');
  const [source]=await f.views.sources();
  await f.commands.get('rentgen.openSelection')(source.token);
  const prior=f.views.workbenchSnapshot(), saved=f.storage.value();
  const writes=[],update=f.storage.update;
  f.storage.update=async(key,value)=>{writes.push(value);throw new Error('WORKBENCH_STATE_CONFLICT');};
  f.state.head=snapshot('b');
  const reset=f.commands.get('rentgen.resetWorkbench');
  await assert.rejects(reset(),/WORKBENCH_STATE_CONFLICT/);
  assert.deepEqual(f.views.workbenchSnapshot(),prior);
  assert.equal(f.storage.value(),saved);
  assert.equal(writes.length,1);
  assert.deepEqual(writes[0],{...saved,snapshot:snapshot('b'),selection:null});
  f.storage.update=async(key,value)=>{writes.push(value);await update(key,value);};
  assert.deepEqual(await reset(),snapshot('b'));
  assert.equal(writes.length,2);
  assert.deepEqual(writes[1],writes[0]);
  assert.deepEqual(f.storage.value(),writes[1]);
  assert.deepEqual(f.views.workbenchSnapshot(),{snapshot:snapshot('b'),query:'Первый',selection:null});
});

test('a dirty editor still requires the exact pinned source during reload',async()=>{
  const storage=memory(),first=fixture(storage);
  await first.views.initialize();
  const [source]=await first.views.sources();
  await first.commands.get('rentgen.openSelection')(source.token);
  first.dispose();
  const saved=storage.value(),second=fixture(storage),dirty={isDirty:true,getText:()=> 'local'};
  second.vscode.window.activeTextEditor={document:dirty};
  let reads=0;
  second.client.source=async value=>{
    assert.deepEqual(value,saved.selection.ref);
    reads++;
    throw new Error('PROJECT_FORBIDDEN');
  };
  await assert.rejects(second.commands.get('rentgen.reloadWorkbench')(),/PROJECT_FORBIDDEN/);
  assert.equal(reads,1);
  assert.equal(second.views.selectedSnapshot(),null);
  assert.equal(second.state.headReads,0);
  assert.equal(storage.value(),saved);
  assert.equal(second.vscode.window.activeTextEditor.document,dirty);
  assert.equal(dirty.getText(),'local');
  assert.deepEqual(second.shown,[]);
});
test('unavailable historical pin fails explicitly and only reset selects the latest head',async()=>{
  const storage=memory(),first=fixture(storage);await first.views.initialize();first.dispose();
  const second=fixture(storage);second.state.head=snapshot('b');second.state.denied=new Error('SNAPSHOT_NOT_FOUND');
  await assert.rejects(second.views.initialize(),/SNAPSHOT_NOT_FOUND/);
  assert.equal(second.state.headReads,0);assert.equal(second.views.selectedSnapshot(),null);
  assert.deepEqual(storage.value().snapshot,snapshot('a'));
  second.state.denied=null;await second.commands.get('rentgen.resetWorkbench')();
  assert.deepEqual(second.views.selectedSnapshot(),snapshot('b'));assert.equal(second.state.headReads,1);
});
test('dirty document survives restoring selection without buffer save, close or focus change',async()=>{
  const storage=memory(),first=fixture(storage);await first.views.initialize();await first.views.openDraft(receipt(3));first.dispose();
  const second=fixture(storage),document={isDirty:true,getText:()=> 'unsaved local change',save:()=>{throw new Error('UNEXPECTED_SAVE');}};
  second.vscode.window.activeTextEditor={document};await second.views.initialize();
  assert.deepEqual(second.shown,[]);assert.deepEqual(second.comparisons,[]);
  assert.equal(second.vscode.window.activeTextEditor.document,document);assert.equal(document.getText(),'unsaved local change');
  assert.equal(second.views.workbenchSnapshot().selection.revision,3);
});
test('reload reauthorizes the other selection without publishing, replacing a dirty editor or using HEAD',async()=>{
  const storage=memory(), first=fixture(storage);
  await first.views.initialize();
  const second=fixture(storage);
  await second.views.initialize();
  await first.views.selectSnapshot(snapshot('d'));
  await first.views.search('Остатки');
  await first.views.openDraft(receipt(3));
  const saved=storage.value(), dirty={isDirty:true,getText:()=>'local changes'};
  second.vscode.window.activeTextEditor={document:dirty};
  const reload=second.commands.get('rentgen.reloadWorkbench');
  assert.deepEqual(await reload(),snapshot('d'));
  assert.deepEqual(second.state.sourceReads.at(-1),snapshot('d'));
  assert.deepEqual(second.state.draftReads.at(-1),[receipt(3).draft_id,3]);
  assert.deepEqual(second.views.workbenchSnapshot(),{snapshot:snapshot('d'),query:'Остатки',
    selection:{kind:'draft',draft_id:receipt(3).draft_id,revision:3}});
  assert.equal(second.vscode.window.activeTextEditor.document,dirty);
  assert.equal(second.shown.length,0);
  assert.equal(second.state.headReads,0);
  assert.equal(storage.value(),saved);
  second.vscode.window.activeTextEditor=null;
  await reload();
  assert.equal(storage.value(),saved);
  assert.ok(second.comparisons.some(([name])=>name==='vscode.diff'));
  second.state.denied=new Error('PROJECT_FORBIDDEN');
  await assert.rejects(reload(),/PROJECT_FORBIDDEN/);
  assert.equal(second.views.selectedSnapshot(),null);
  assert.equal(second.state.headReads,0);
  assert.equal(storage.value(),saved);
});
test('reload blocks overlapping writes and leaves a reset marker unchanged',async()=>{
  const storage=memory(), f=fixture(storage);
  await f.views.initialize();
  await f.views.search('старый фильтр');
  await f.workbench.clear();
  const reload=f.commands.get('rentgen.reloadWorkbench');
  const pending=reload();
  await assert.rejects(reload(),/WORKBENCH_RELOAD_IN_PROGRESS/);
  await pending;
  assert.equal(storage.value(),undefined);
  assert.equal(f.views.workbenchSnapshot().query,'');
  f.trust(false);
  await assert.rejects(reload(),/TRUST_REQUIRED/);
});
test('a displayed source retains its binding when the save reports a conflict',async()=>{
  const storage=memory(), f=fixture(storage), messages=[];
  await f.views.initialize();
  const saved=storage.value();
  storage.update=async()=>{throw new Error('WORKBENCH_STATE_CONFLICT');};
  f.vscode.window.showErrorMessage=message=>messages.push(message);
  const item=(await f.views.sources())[0];
  await assert.rejects(f.commands.get('rentgen.openSelection')(item.token),/WORKBENCH_STATE_CONFLICT/);
  assert.match(messages.at(-1),/перечитать сохранённый рабочий контекст/);
  assert.deepEqual(f.views.revisionBinding(f.shown[0].uri).ref,ref(snapshot('a')));
  assert.equal(storage.value(),saved);
});
test('corrupt persisted state performs no Core read and cannot be overwritten by selecting a pin',async()=>{
  const storage=memory();await storage.update('',{schema:999});const f=fixture(storage);
  await assert.rejects(f.views.initialize(),/WORKBENCH_STATE_INVALID/);assert.equal(f.state.headReads,0);assert.deepEqual(f.state.sourceReads,[]);
  await assert.rejects(f.views.selectSnapshot(snapshot('a')),/WORKBENCH_STATE_INVALID/);
  assert.deepEqual(storage.value(),{schema:999});await f.commands.get('rentgen.resetWorkbench')();
  assert.equal(storage.value().schema,1);assert.deepEqual(storage.value().snapshot,snapshot('a'));
});
test('late restored snapshot cannot override a subsequent explicit refresh',async()=>{
  const storage=memory(),first=fixture(storage);await first.views.initialize();first.dispose();
  const second=fixture(storage);let resolve,began;
  const started=new Promise(done=>{began=done;});
  second.client.sources=()=>{began();return new Promise(done=>{resolve=done;});};
  const pending=second.views.initialize();await started;
  second.state.head=snapshot('b');await second.views.refreshSources();resolve({entries:[],next_cursor:null});await pending;
  assert.deepEqual(second.views.selectedSnapshot(),snapshot('b'));assert.deepEqual(storage.value().snapshot,snapshot('b'));
});
test('untrusted or disposed workbench never starts additional Core reads',async()=>{
  const f=fixture();await f.views.initialize();const count=f.state.headReads;
  f.trust(false);await assert.rejects(f.views.refreshSources(),/TRUST_REQUIRED/);await assert.rejects(f.views.initialize(),/TRUST_REQUIRED/);
  f.trust(true);f.dispose();await assert.rejects(f.views.initialize(),/TRUST_REQUIRED/);assert.equal(f.state.headReads,count);
});
test('a newer saved revision replaces persistent selection only after a real read/diff',async()=>{
  const f=fixture();await f.views.initialize();await f.views.openDraft(receipt(3));
  assert.equal(f.views.workbenchSnapshot().selection.revision,3);
  assert.equal(await f.views.openDraft(receipt(4),()=>false),null);assert.equal(f.storage.value().selection.revision,3);
  await f.views.openDraft(receipt(4));assert.equal(f.storage.value().selection.revision,4);
  assert.ok(f.state.draftReads.some(([,revision])=>revision===4));
});
test('opening a historical draft keeps its own source snapshot distinct from the pinned tree across restart',async()=>{
  const storage=memory(),first=fixture(storage);await first.views.initialize();await first.views.selectSnapshot(snapshot('b'));
  await first.views.openDraft(receipt(3));
  assert.deepEqual(first.views.selectedSnapshot(),snapshot('b'));
  assert.match(first.comparisons[0][3],/aaaaaaaaaaaa/);
  assert.match(first.panels.get('rentgen.drafts').message,/исходник aaaaaaaaaaaa\. Дерево: bbbbbbbbbbbb/);
  assert.deepEqual(storage.value().snapshot,snapshot('b'));first.dispose();
  const second=fixture(storage);second.state.head=snapshot('c');await second.views.initialize();
  assert.deepEqual(second.state.sourceReads,[snapshot('b')]);assert.equal(second.state.headReads,0);
  assert.deepEqual(second.views.workbenchSnapshot().selection,{kind:'draft',draft_id:receipt(3).draft_id,revision:3});
  assert.match(second.comparisons[0][3],/aaaaaaaaaaaa/);
});
test('workbench projections cannot mutate the pinned snapshot or selected source without a command',async()=>{
  const f=fixture();await f.views.initialize();const source=(await f.views.sources())[0];
  await f.commands.get('rentgen.openSelection')(source.token);
  const state=f.views.workbenchSnapshot(),stored=JSON.stringify(f.storage.value());
  assert.throws(()=>{state.snapshot.snapshot_id='b'.repeat(64);},TypeError);
  assert.throws(()=>{state.selection.ref.snapshot.snapshot_id='b'.repeat(64);},TypeError);
  assert.throws(()=>{state.selection.ref.relative_path='forged.bsl';},TypeError);
  assert.throws(()=>{state.selection={kind:'draft'};},TypeError);
  assert.throws(()=>{f.views.selectedSnapshot().project_id='forged';},TypeError);
  assert.deepEqual(f.views.selectedSnapshot(),snapshot('a'));assert.equal(JSON.stringify(f.storage.value()),stored);
  await f.views.openDraft(receipt(3));const draft=f.views.workbenchSnapshot();
  assert.throws(()=>{draft.selection.revision=999;},TypeError);assert.equal(f.views.workbenchSnapshot().selection.revision,3);
});
test('a source read completing after a new pin cannot steal focus or replace selection',async()=>{
  const f=fixture();await f.views.initialize();const source=(await f.views.sources())[0];let began,finish;
  const started=new Promise(resolve=>{began=resolve;});f.client.source=async()=>{began();return new Promise(resolve=>{finish=resolve;});};
  const pending=f.commands.get('rentgen.openSelection')(source.token);await started;
  await f.views.selectSnapshot(snapshot('b'));finish('old snapshot');assert.equal(await pending,null);
  assert.deepEqual(f.shown,[]);assert.deepEqual(f.storage.value().snapshot,snapshot('b'));assert.equal(f.storage.value().selection,null);
});
test('an older module click completing late cannot replace a newer selection in the same snapshot',async()=>{
  const f=fixture();await f.views.initialize();let began,finish;
  const old=f.views.registerSource({...ref(snapshot('a')),relative_path:'CommonModules/Old/Ext/Module.bsl'});
  const next=f.views.registerSource({...ref(snapshot('a')),relative_path:'CommonModules/New/Ext/Module.bsl'});
  const started=new Promise(resolve=>{began=resolve;});f.client.source=async value=>{
    if(value.relative_path.includes('/Old/')){began();return new Promise(resolve=>{finish=resolve;});}return 'new selection';};
  const pending=f.commands.get('rentgen.openSelection')(old.token);await started;
  await f.commands.get('rentgen.openSelection')(next.token);finish('late old selection');assert.equal(await pending,null);
  assert.deepEqual(f.shown.map(document=>document.text),['new selection']);assert.equal(f.storage.value().selection.ref.relative_path,next.ref.relative_path);
});
test('a draft read completing after explicit refresh never submits the stale diff',async()=>{
  const f=fixture();await f.views.initialize();let began,finish;
  const started=new Promise(resolve=>{began=resolve;});f.client.draft=async()=>{began();return new Promise(resolve=>{finish=resolve;});};
  const pending=f.views.openDraft(receipt(3));await started;f.state.head=snapshot('b');await f.views.refreshSources();
  finish({receipt:receipt(3),text:'old saved draft'});assert.equal(await pending,null);
  assert.deepEqual(f.comparisons,[]);assert.deepEqual(f.storage.value().snapshot,snapshot('b'));assert.equal(f.storage.value().selection,null);
});
test('saved revision reuses one immutable document URI until the actual document closes',async()=>{
  const f=fixture();await f.views.initialize();const first=await f.views.draftDocument(receipt(3));
  const [,shown]=await f.views.openDraft(receipt(3));const again=await f.views.draftDocument(receipt(3));
  assert.equal(first.uri,shown);assert.equal(again.uri,shown);assert.equal(await f.read(shown),'saved 3');
  f.close(shown);await assert.rejects(f.read(shown),/UNKNOWN_VIEW_HANDLE/);
  const reopened=await f.views.draftDocument(receipt(3));assert.notEqual(reopened.uri.authority,shown.authority);
});
test('a failed comparison never revokes an already retained saved revision URI',async()=>{
  const f=fixture();await f.views.initialize();const first=await f.views.draftDocument(receipt(3));
  f.client.source=async()=>{throw new Error('SOURCE_READ_FAILED');};
  await assert.rejects(f.views.openDraft(receipt(3)),/SOURCE_READ_FAILED/);
  assert.equal(await f.read(first.uri),'saved 3');assert.equal((await f.views.draftDocument(receipt(3))).uri,first.uri);
});
test('a real edit presenter retains a commit but never displays or selects it after the user pins a different snapshot',async()=>{
  const f=fixture();await f.views.initialize();let began,finish;
  const started=new Promise(resolve=>{began=resolve;});
  const document={getText:()=> 'selected text',uri:{scheme:'file',fsPath:'C:\\profile\\manual.bsl'},version:1,isDirty:false,isClosed:false};
  f.vscode.window.activeTextEditor={document};
  const service={running:false,dispose(){},forFile:async()=>({id:'manual-session'}),
    save:async()=>{began();return new Promise(resolve=>{finish=resolve;});}};
  createEditUI(f.vscode,service,f.views,f.context,true);
  const pending=f.commands.get('rentgen.saveDraftEdit')();await started;await f.views.selectSnapshot(snapshot('b'));
  finish({status:'saved',receipt:receipt(3)});const saved=await pending;
  assert.equal(saved.status,'saved');assert.equal(saved.receipt.revision,3);assert.deepEqual(f.comparisons,[]);
  assert.deepEqual(f.views.selectedSnapshot(),snapshot('b'));assert.equal(f.storage.value().selection,null);
});
test('mutating a pending pin argument cannot substitute a snapshot that Core did not verify',async()=>{
  const f=fixture();await f.views.initialize();let began,finish,verified;
  const started=new Promise(resolve=>{began=resolve;});f.client.sources=async selected=>{
    verified=selected;began();return new Promise(resolve=>{finish=resolve;});};
  const requested=snapshot('b'),pending=f.views.selectSnapshot(requested);await started;
  Object.assign(requested,snapshot('c'));finish({entries:[],next_cursor:null});await pending;
  assert.deepEqual(verified,snapshot('b'));assert.deepEqual(f.views.selectedSnapshot(),snapshot('b'));
  assert.deepEqual(f.storage.value().snapshot,snapshot('b'));
});

test('verified form event selects its exact declaration and rechecks read access', async () => {
  const f = fixture();
  await f.views.initialize();
  f.vscode.Range = class {constructor(line) {this.line = line;}};
  let line = null;
  f.vscode.window.showTextDocument = async (_, opts) => {line = opts.selection.line;};
  f.vscode.workspace.openTextDocument = async uri => {
    const text = await f.read(uri);
    return {uri, getText: () => text};
  };
  f.client.source = async () => '// Процедура Открыть()\r\n&НаКлиенте\r\nПроцедура Открыть()';
  const row = f.views.registerSource(ref(snapshot('a')), 'Открыть');
  await f.commands.get('rentgen.openSelection')(row.token);
  assert.equal(line, 2);
  f.client.source = async () => {throw new Error('PROJECT_FORBIDDEN');};
  await assert.rejects(f.commands.get('rentgen.openSelection')(row.token), /PROJECT_FORBIDDEN/);
});

test('incremental declarations match full rebuild across edits, layers and renamed modules', () => {
  const {ModuleIndex, declarations} = require('../lib/module-index.cjs');
  const {createHash} = require('node:crypto');
  const index = new ModuleIndex();
  function check(text, layer='base', path='A.bsl') {
    const source = {...ref(snapshot('a')),layer_id:layer,relative_path:path,
      raw_sha256:createHash('sha256').update(text).digest('hex')};
    const full = declarations(text);
    for (const handler of ['Probe', 'Changed']) {
      const line = full.get(handler.toLowerCase());
      if (Number.isInteger(line)) assert.equal(index.locate(source,text,handler),line);
      else assert.throws(()=>index.locate(source,text,handler), line === null ? /AMBIGUOUS/ : /NOT_FOUND/);
    }
  }
  check('Procedure Probe() Export');
  check('Function Changed()','addon');
  check('// edit\nProcedure Probe()');
  check('Procedure Changed()', 'base', 'B.bsl');
  check('Procedure Probe()\nProcedure PROBE()');
  check('');
});
