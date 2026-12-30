'use strict';
// Unit contracts for the private transport and editor state. The installed
// VSCodium check uses real retained Core reads and Zword's own two responses.
const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs/promises');
const path=require('node:path');
const os=require('node:os');
const net=require('node:net');
const {once,EventEmitter}=require('node:events');
const {createRequire}=require('node:module');
const {compileFunction}=require('node:vm');
const {createHash}=require('node:crypto');
const {activateOwnedReview}=require('../lib/owned-review.cjs');
const linux=process.platform==='linux' && process.arch==='x64';
const wasm=process.env.RENTGEN_TEST_WORKBENCH_WASM;
const options={skip:!linux || !wasm,timeout:30000};
const hash=bytes=>createHash('sha256').update(bytes).digest('hex');
const hidden='Документ недоступен. После восстановления доступа откройте его заново.';
const available='rentgen.ownedReviewAvailable';
const call='openOwnedSource', compare='compareOwnedComponent', back='returnToOwnedCall', reopen='reopenOwnedReview';

class Emitter {
  listeners=new Set();
  event=listener=>{this.listeners.add(listener);return {dispose:()=>this.listeners.delete(listener)};};
  fire(value) { for (const fn of this.listeners) fn(value); }
  dispose() { this.listeners.clear(); }
}
class Selection {
  constructor(a,b,c,d) {this.anchor={line:a,character:b};this.active={line:c,character:d};}
}
function surface(t) {
  const context={subscriptions:[]}, providers=new Map(), commands=new Map(), flags=new Map();
  const active=new Emitter(), selected=new Emitter(), changed=new Emitter(), opened=new Emitter(), closed=new Emitter();
  const folders=new Emitter();
  const read=uri=>providers.get(uri.scheme).provideTextDocumentContent(uri);
  const workspace={
    isTrusted:true,textDocuments:[],onDidOpenTextDocument:opened.event,onDidChangeTextDocument:changed.event,
    onDidCloseTextDocument:closed.event,onDidChangeWorkspaceFolders:folders.event,
    registerTextDocumentContentProvider(scheme,provider) {
      providers.set(scheme,provider);
      return provider.onDidChange(uri=>{
        const doc=workspace.textDocuments.find(item=>item.uri===uri);
        assert.ok(doc && !doc.isDirty && !doc.isClosed);
        doc.text=read(uri);doc.version++;changed.fire({document:doc});
      });
    },
    async openTextDocument(uri) {
      const doc={uri,version:1,isDirty:false,isClosed:false,text:read(uri),getText(){return this.text;},
        lineAt(n){return {text:this.text.split('\n')[n]};}};
      this.textDocuments.push(doc);opened.fire(doc);
      return doc;
    }
  };
  const window={
    visibleTextEditors:[],onDidChangeActiveTextEditor:active.event,onDidChangeTextEditorSelection:selected.event,
    onDidChangeWindowState:new Emitter().event,
    async showTextDocument(doc,{viewColumn}) {
      let editor=this.visibleTextEditors.find(e=>e.document===doc);
      if (!editor) {
        editor={document:doc,viewColumn,selections:[new Selection(0,0,0,0)],revealRange(){},
          get selection(){return this.selections[0];},
          set selection(s){this.selections=[s];selected.fire({textEditor:this,selections:this.selections});}};
        this.visibleTextEditors.push(editor);
      }
      this.activeTextEditor=editor;active.fire(editor);
      return editor;
    }
  };
  const api={registerCommand(id,fn){commands.set(id,fn);return {dispose:()=>commands.delete(id)};},
    async executeCommand(id,key,value){assert.equal(id,'setContext');flags.set(key,value);}};
  const vscode={commands:api,workspace,window,ViewColumn:{One:1,Two:2},Selection,EventEmitter:Emitter,
    Uri:{from:value=>({...value,toString:()=>value.scheme+'://'+value.authority+value.path})}};
  t.after(()=>context.subscriptions.slice().reverse().forEach(item=>item.dispose()));
  return {vscode,context,flags,read,changed,opened,closed,active,folders,window,run:(id,...args)=>commands.get('rentgen.'+id)(...args)};
}

test('only a trusted, private profile with an existing Core socket can activate',async t=>{
  const {vscode,context,flags}=surface(t);
  const open=root=>activateOwnedReview(vscode,context,{root,wasmSha256:'a'.repeat(64)});
  vscode.workspace.isTrusted=false;
  assert.deepEqual(await open('relative'),{ready:false,error:'TRUST_REQUIRED'});
  vscode.workspace.isTrusted=true;
  assert.deepEqual(await open('relative'),{ready:false,error:'INVALID_OWNED_PROFILE'});
  if (linux) {
    const root=await fs.mkdtemp(path.join(os.tmpdir(),'rg-owned-'));
    t.after(()=>fs.rm(root,{recursive:true,force:true}));
    vscode.workspace.workspaceFolders=[{}];
    assert.deepEqual(await open(root),{ready:false,error:'INVALID_OWNED_PROFILE'});
    vscode.workspace.workspaceFolders=[];
    vscode.workspace.workspaceFile={scheme:'file'};
    assert.deepEqual(await open(root),{ready:false,error:'INVALID_OWNED_PROFILE'});
    vscode.workspace.workspaceFile=undefined;
    assert.deepEqual(await open(root),{ready:false,error:'OWNED_CORE_UNAVAILABLE'});
    await fs.writeFile(path.join(root,'core.sock'),'not a socket',{flag:'wx'});
    assert.deepEqual(await open(root),{ready:false,error:'INVALID_OWNED_PROFILE'});
    await fs.chmod(root,0o755);
    assert.deepEqual(await open(root),{ready:false,error:'INVALID_OWNED_PROFILE'});
  }
  assert.equal(context.subscriptions.length,0);
  assert.ok(!flags.has(available));
});

// These minimal synthetic frames test the UI against the actual pinned WASM.
// They are never used in the installed acceptance or as an analysis result.
async function frames(project_id='11111111-1111-4111-8111-111111111111') {
  const bytes=await fs.readFile(path.join(__dirname,'../../../rust/platform-research/fixtures/attached.bsl'));
  const lines=bytes.toString().split('\n');
  const previous_snapshot='a'.repeat(64), snapshot_id='b'.repeat(64), review_id='c'.repeat(64);
  const ref={snapshot:{project_id,snapshot_id,manifest_hash:snapshot_id},layer_id:'base',
    relative_path:'CommonModules/Shipping/Ext/Module.bsl',raw_sha256:hash(bytes)};
  const source={ref,encoding:'base64',raw_sha256:ref.raw_sha256,size_bytes:bytes.length,data:bytes.toString('base64')};
  const report={schema:1,project_id,review_id,profile:'owned-delivery-review-linux-x86_64',
    old:{snapshot:previous_snapshot},new:{snapshot:snapshot_id},archive_source:'base/CommonTemplates/Delivery/Ext/Template.bin',
    template_declaration:{source:'base/CommonTemplates/Delivery.xml',payload_verified:true},
    runtime_observed:false,call_to_export_confirmed:false,analyzer_started:false,
    callsite:{source:'base/'+ref.relative_path,raw_sha256:ref.raw_sha256,line:9,column:14,
      method:'РассчитатьСрок',receiver:'Доставка',confirmed:null,
      attachment:{template:'Delivery',alias:'Route',line:2,column:5},
      candidates:[4,6].map(line=>({line,name:lines[line-1].split('"')[1],column:lines[line-1].indexOf('"')+1}))},
    comparison:['changed','identical'].map((view,n)=>({view,diff_id:'d'.repeat(64),partial_codes:['old','new'],
      partial_causes:2,inferred:[n?'rentgen_delivery_fee':'rentgen_delivery_days']})),
    explanation:{schema:1,partial:true,location:'Строка 9',unconfirmed:'Связь не подтверждена.',
      changed:'Изменения по данным Zword — rentgen_delivery_days.',
      identical:'Совпадения по данным Zword — rentgen_delivery_fee.',limitations:['Старая версия.','Новая версия.']}};
  const sorted=value=>Array.isArray(value)?value.map(sorted):value && typeof value==='object'
    ? Object.fromEntries(Object.keys(value).sort().map(key=>[key,sorted(value[key])])):value;
  const pins={previous_snapshot,review_id,report_sha256:hash(JSON.stringify(sorted(report)))};
  return {source:{source,ref,pins},compare:{source,report},return:{source},
    reopen:{source:'PROJECT_FORBIDDEN',review:'PROJECT_FORBIDDEN'}};
}

async function prepared(t,override={}) {
  const f=surface(t), requests=[], replies=await frames();
  const root=await fs.mkdtemp(path.join(os.tmpdir(),'rg-owned-'));
  const bytes=await fs.readFile(wasm);
  await fs.writeFile(path.join(root,'workbench.wasm'),bytes,{flag:'wx'});
  const server=net.createServer();
  let peer;
  t.after(async()=>{
    peer?.destroy();
    await new Promise(resolve=>server.close(resolve));
    await fs.rm(root,{recursive:true,force:true});
  });
  server.on('connection',socket=>{
    assert.equal(peer,undefined);
    peer=socket;
    let input='';
    socket.setEncoding('utf8');
    socket.on('data',chunk=>{
      input+=chunk;
      if (!input.includes('\n')) return;
      const operation=input.slice(0,-1);
      input='';
      requests.push(operation);
      if (override[operation]) return override[operation](socket,replies[operation]);
      const bytes=Buffer.from(JSON.stringify(replies[operation])+'\n');
      socket.write(bytes.subarray(0,3));
      socket.write(bytes.subarray(3));
    });
  });
  server.listen(path.join(root,'core.sock'));
  await once(server,'listening');
  return {...f,requests,replies,activate:()=>activateOwnedReview(f.vscode,f.context,{root,wasmSha256:hash(bytes)})};
}

async function fixture(t,override) {
  const f=await prepared(t,override);
  assert.deepEqual(await f.activate(),{ready:false,ownedReview:true});
  assert.equal(f.flags.get(available),true);
  return f;
}

test('a transient folder change during profile checks cannot activate a now-empty window',options,async t=>{
  const f=await prepared(t);
  f.vscode.workspace.workspaceFolders=[];
  const activation=f.activate();
  f.folders.fire({added:[],removed:[{}]});
  assert.deepEqual(await activation,{ready:false,error:'INVALID_OWNED_PROFILE'});
  assert.equal(f.context.subscriptions.length,0);
  assert.equal(f.folders.listeners.size,0);
  assert.notEqual(f.flags.get(available),true);
  assert.deepEqual(f.requests,[]);
});

test('late context enable cannot race the workspace reset or permit an early open',options,async t=>{
  const f=await prepared(t), commands=f.vscode.commands;
  const set=commands.executeCommand, writes=[];
  commands.executeCommand=async (id,key,value)=>{
    if (value) {
      await assert.rejects(f.run(call),/OWNED_REVIEW_ORDER/);
      f.vscode.workspace.workspaceFolders=[{}];
      f.folders.fire({added:[{}],removed:[]});
      await Promise.resolve();
    }
    writes.push(value);
    return set(id,key,value);
  };
  assert.deepEqual(await f.activate(),{ready:false,error:'INVALID_OWNED_PROFILE'});
  assert.deepEqual(writes,[true,false]);
  assert.equal(f.flags.get(available),false);
  assert.equal(f.context.subscriptions.length,0);
  assert.deepEqual(f.requests,[]);
});

test('a workspace file appearing without a folders event fails the final activation check',options,async t=>{
  const f=await prepared(t), commands=f.vscode.commands;
  const set=commands.executeCommand;
  commands.executeCommand=async (id,key,value)=>{
    await set(id,key,value);
    if (value) f.vscode.workspace.workspaceFile={scheme:'untitled'};
  };
  assert.deepEqual(await f.activate(),{ready:false,error:'INVALID_OWNED_PROFILE'});
  assert.equal(f.flags.get(available),false);
  assert.deepEqual(f.requests,[]);
});

test('a folder event before show redacts the in-flight model and delayed deliveries',options,async t=>{
  const f=await fixture(t), workspace=f.vscode.workspace;
  const open=workspace.openTextDocument.bind(workspace);
  let late;
  workspace.openTextDocument=async uri=>{
    const doc=await open(uri);
    late=doc.text;
    workspace.workspaceFolders=[];
    f.folders.fire({added:[],removed:[{}]});
    return doc;
  };
  await assert.rejects(f.run(call),/INVALID_OWNED_PROFILE/);
  assert.equal(f.window.visibleTextEditors.length,0);
  assert.equal(f.flags.get(available),false);
  const [doc]=workspace.textDocuments;
  assert.equal(doc.text,hidden);
  doc.text=late;
  f.opened.fire(doc);
  assert.equal(doc.text,hidden);
  await assert.rejects(f.run(call),/INVALID_OWNED_PROFILE/);
  assert.deepEqual(f.requests,['source']);
});

test('a folder event hides only clean models, even after an empty-array start',options,async t=>{
  const f=await prepared(t), workspace=f.vscode.workspace;
  workspace.workspaceFolders=[];
  assert.deepEqual(await f.activate(),{ready:false,ownedReview:true});
  await f.run(call);
  const editor=f.window.activeTextEditor;
  editor.selection=new Selection(8,27,8,17);
  await f.run(compare);
  const source=editor.document, report=f.window.activeTextEditor.document;
  source.isDirty=true;
  source.text='Локальная правка';
  workspace.workspaceFolders=[{}];
  f.folders.fire({added:[{}],removed:[]});
  assert.equal(f.flags.get(available),false);
  assert.equal(source.text,'Локальная правка');
  assert.equal(report.text,hidden);
  assert.equal(f.read(source.uri),hidden);
  workspace.workspaceFolders=[];
  await assert.rejects(f.run(back),/INVALID_OWNED_PROFILE/);
  assert.deepEqual(f.requests,['source','compare']);
  source.isDirty=false;
  f.changed.fire({document:source});
  assert.equal(source.text,hidden);
});

for (const [change,code] of [
  [{isTrusted:false},'TRUST_REQUIRED'],
  [{workspaceFolders:[{}]},'INVALID_OWNED_PROFILE'],
  [{workspaceFolders:[],workspaceFile:{scheme:'file'}},'INVALID_OWNED_PROFILE']
]) test('the next command rechecks '+Object.keys(change).join(', ')+' without an event',options,async t=>{
  const f=await fixture(t);
  await f.run(call);
  Object.assign(f.vscode.workspace,change);
  await assert.rejects(f.run(compare),{message:code});
  assert.equal(f.flags.get(available),false);
  assert.equal(f.window.activeTextEditor.document.text,hidden);
  assert.deepEqual(f.requests,['source']);
});

async function reviewSequence(f) {
  await assert.rejects(f.run(compare),/OWNED_REVIEW_ORDER/);
  await assert.rejects(f.run(call,{path:'/other'}),/OWNED_REVIEW_ORDER/);
  const pending=f.run(call);
  await assert.rejects(f.run(call),/OWNED_REVIEW_ORDER/);
  await pending;
  const editor=f.window.activeTextEditor;
  assert.equal(editor.document.uri.scheme,'rentgen-owned-source');
  assert.equal(editor.viewColumn,1);
  assert.throws(()=>f.read({...editor.document.uri,query:'other'}),/UNKNOWN_VIEW_HANDLE/);
  await assert.rejects(f.run(compare),/OWNED_REVIEW_SELECTION/);
  assert.deepEqual(f.requests,['source']);
  const original=new Selection(8,27,8,17);
  editor.selection=original;
  await f.run(compare);
  assert.deepEqual(editor.selection,new Selection(1,4,1,4+'ПодключитьВнешнююКомпоненту'.length));
  const right=f.window.activeTextEditor;
  assert.equal(right.viewColumn,2);
  assert.equal(right.document.uri.scheme,'rentgen-owned-review');
  const info=f.replies.compare.report.explanation;
  assert.deepEqual(right.document.text.split('\n'),['Сравнение Zword. Данные частичные.',info.location,info.changed,
    info.identical,info.unconfirmed,...info.limitations,'Исполнение на платформе не проверялось.']);
  await f.run(back);
  assert.equal(f.window.activeTextEditor,editor);
  assert.deepEqual(editor.selection,original);
  assert.equal(await f.run(reopen),'PROJECT_FORBIDDEN');
  assert.equal(f.flags.get(available),false);
  await assert.rejects(f.run(call),/PROJECT_FORBIDDEN/);
  assert.deepEqual(f.requests,['source','compare','return','reopen']);
  for (const item of [editor,right]) {
    assert.equal(item.document.text,hidden);
    assert.equal(f.read(item.document.uri),hidden);
  }
}

test('one channel, selected call, checked explanation, reverse return and irrevocable refusal',options,async t=>{
  await reviewSequence(await fixture(t));
});

// Run the Windows branch on either CI host, with the real pinned WASM and
// synthetic file metadata and pipe. No native listener or process is opened.
const windowsOptions={skip:!wasm,timeout:30000};
async function preparedWindows(t) {
  const f=surface(t), root='D:\\private', extensionPath='D:\\installed';
  Object.assign(f.vscode,{env:{uiKind:1},UIKind:{Desktop:1},ExtensionMode:{Production:1}});
  Object.assign(f.context,{extensionMode:1,extension:{id:'rentgen.project-companion'},extensionPath,
    extensionUri:{scheme:'file',authority:'',fsPath:'d:\\installed'}});
  const project='ad811f60-986b-4776-87a5-30e048e42ce5', replies=await frames(project);
  const windows={root,project,wasmSha256:hash(await fs.readFile(wasm)),pipe:'f'.repeat(64),
    reportSha256:replies.source.pins.report_sha256};
  const file=root+'\\workbench.wasm', files={names:['workbench.wasm'],links:1n,reads:0};
  const requests=[], connections=[];
  const mocks={
    'node:path':path.win32,
    'node:fs/promises':{
      async lstat(name) {
        files.reads++;
        assert.ok(name===root || name===file);
        return {isDirectory:()=>name===root,isFile:()=>name===file,nlink:files.links,dev:1n,ino:name===root?2n:3n};
      },
      async realpath(name){return name;},
      async opendir(){const names=files.names.slice();return {read:async()=>names.length?{name:names.shift()}:null,close:async()=>{}};},
      async open(name,mode){assert.equal(name,file);assert.equal(mode,'r');return fs.open(wasm,mode);}
    },
    'node:net':{createConnection({path}) {
      connections.push(path);
      const pipe=new EventEmitter();
      pipe.write=line=>{
        const op=line.slice(0,-1);
        requests.push(op);
        const bytes=Buffer.from(JSON.stringify(replies[op])+'\n');
        queueMicrotask(()=>{pipe.emit('data',bytes.subarray(0,3));pipe.emit('data',bytes.subarray(3));});
      };
      pipe.destroy=()=>pipe.emit('close');
      queueMicrotask(()=>pipe.emit('connect'));
      return pipe;
    }}
  };
  async function load(name) {
    const filename=path.join(__dirname,'../lib',name), local=createRequire(filename), module={exports:{}};
    const init=compileFunction(await fs.readFile(filename,'utf8'),['require','module','process','__dirname'],{filename});
    init(id=>mocks[id] ?? local(id),module,{platform:'win32',arch:'x64'},extensionPath+'\\lib');
    return module.exports;
  }
  const index=mocks['./rust-index.cjs']=await load('rust-index.cjs');
  const api=await load('owned-review.cjs');
  return {...f,files,connections,requests,replies,index,windows,activate:overrides=>
    api.activateOwnedReview(f.vscode,f.context,{windows:{...windows,...overrides}})};
}

test('only the isolated Windows profile receives the review API and uses one local pipe',windowsOptions,async t=>{
  const f=await preparedWindows(t);
  const {root,wasmSha256,pipe}=f.windows;
  assert.equal((await f.index.loadIndex(root,wasmSha256)).ownedReview,undefined);
  await assert.rejects(f.index.loadIndex(root,wasmSha256,'a'.repeat(64),undefined,{ownedWindows:true}),
    /INVALID_WORKBENCH_RUNTIME/);
  assert.deepEqual(await f.activate(),{ready:false,ownedReview:true});
  await reviewSequence(f);
  assert.deepEqual(f.connections,['\\\\.\\pipe\\rentgen-owned-'+pipe]);
});

test('Windows refuses invalid pins and nonlocal or mixed profile contents before connecting',windowsOptions,async t=>{
  const f=await preparedWindows(t), invalid={ready:false,error:'INVALID_OWNED_PROFILE'};
  for (const change of [
    {root:'\\\\host\\share'},{root:'D:relative'},{root:'D:\\private\\..\\other'},{root:'D:\\private:stream'},
    {pipe:'\\\\.\\pipe\\other'},{pipe:'a'.repeat(63)},{pipe:'A'.repeat(64)},{reportSha256:undefined},
    {wasmSha256:'wrong'},{project:'11111111-1111-4111-8111-111111111111'},
    {project:f.windows.project.toUpperCase()},{project:f.windows.project.replace('-4','-3')},
    {project:f.windows.project.replace('-8','-7')}
  ]) assert.deepEqual(await f.activate(change),invalid);
  f.vscode.env.remoteName='remote';
  assert.deepEqual(await f.activate(),invalid);
  delete f.vscode.env.remoteName;
  assert.equal(f.files.reads,0);
  f.files.names.push('profile.json');
  assert.deepEqual(await f.activate(),invalid);
  f.files.names.pop();
  f.files.links=2n;
  assert.deepEqual(await f.activate(),invalid);
  f.files.links=1n;
  assert.deepEqual(await f.activate({wasmSha256:'0'.repeat(64)}),{ready:false,error:'WORKBENCH_HASH_MISMATCH'});
  assert.deepEqual(f.connections,[]);
  assert.equal(f.context.subscriptions.length,0);
});

test('a foreign Windows project or mismatched owner report pin refuses even the first view',windowsOptions,async t=>{
  for (const change of [{project:'f5d60e03-523c-44c3-837d-2766ce52db33'},{reportSha256:'0'.repeat(64)}]) {
    const f=await preparedWindows(t);
    assert.deepEqual(await f.activate(change),{ready:false,ownedReview:true});
    await assert.rejects(f.run(call),/INVALID_OWNED_RESPONSE/);
    assert.deepEqual(f.requests,['source']);
    assert.equal(f.window.visibleTextEditors.length,0);
    assert.equal(f.flags.get(available),false);
  }
});

for (const [profile,settings,prepare] of [
  ['Linux',options,prepared],['Windows',windowsOptions,preparedWindows]
]) test(profile+' refuses a return from another project with identical snapshot, path and bytes',settings,async t=>{
  const f=await prepare(t);
  assert.deepEqual(await f.activate(),{ready:false,ownedReview:true});
  await f.run(call);
  const left=f.window.activeTextEditor;
  left.selection=new Selection(8,27,8,17);
  await f.run(compare);
  const right=f.window.activeTextEditor;
  const docs=[left.document,right.document], uris=docs.map(doc=>doc.uri);
  assert.deepEqual(uris.map(uri=>uri.scheme),['rentgen-owned-source','rentgen-owned-review']);
  assert.equal(hash(left.document.getText()),f.replies.source.ref.raw_sha256);
  assert.ok(right.document.getText().includes(f.replies.compare.report.explanation.changed));
  const highlight=new Selection(1,4,1,4+'ПодключитьВнешнююКомпоненту'.length);
  assert.deepEqual(left.selection,highlight);
  assert.equal(f.flags.get(available),true);

  // The original three replies share a source object. Replace only the return frame.
  const other='f5d60e03-523c-44c3-837d-2766ce52db33';
  const expected=structuredClone(f.replies.return);
  assert.deepEqual(expected,{source:f.replies.source.source});
  assert.notEqual(expected.source.ref.snapshot.project_id,other);
  expected.source.ref.snapshot.project_id=other;
  f.replies.return=(await frames(other)).return;
  assert.deepEqual(f.replies.return,expected);

  const failure={message:'INVALID_OWNED_RESPONSE'};
  await assert.rejects(f.run(back),failure);
  assert.equal(f.flags.get(available),false);
  assert.equal(f.window.activeTextEditor,right);
  assert.deepEqual(left.selection,highlight);
  assert.deepEqual(docs.map(doc=>doc.getText()),[hidden,hidden]);
  assert.deepEqual(uris.map(f.read),[hidden,hidden]);
  const versions=docs.map(doc=>doc.version);
  for (const command of [back,call]) await assert.rejects(f.run(command),failure);
  assert.deepEqual(f.requests,['source','compare','return']);
  assert.deepEqual(docs.map(doc=>doc.version),versions);
  assert.deepEqual(docs.map(doc=>doc.getText()),[hidden,hidden]);
});

for (const [reason,write,code] of [
  ['bad UTF-8',peer=>peer.write(Buffer.from([0xff,10])),'INVALID_OWNED_RESPONSE'],
  ['second frame',peer=>peer.write('{}\n{}\n'),'INVALID_OWNED_RESPONSE'],
  ['oversized reply',peer=>peer.write(Buffer.alloc(65537,32)),'INVALID_OWNED_RESPONSE'],
  ['unexpected EOF',peer=>peer.end('{'),'OWNED_CORE_UNAVAILABLE']
]) test('reject '+reason,options,async t=>{
  const f=await fixture(t,{source:write});
  await assert.rejects(f.run(call),{message:code});
  assert.equal(f.flags.get(available),false);
  assert.equal(f.window.visibleTextEditors.length,0);
});

test('a changed report cannot replace the initial pin',options,async t=>{
  const f=await fixture(t);
  await f.run(call);
  const editor=f.window.activeTextEditor;
  editor.selection=new Selection(8,27,8,17);
  f.replies.compare.report.explanation.location='Другая строка.';
  await assert.rejects(f.run(compare),/INVALID_OWNED_RESPONSE/);
  assert.equal(editor.document.text,hidden);
  assert.equal(f.window.visibleTextEditors.length,1);
});

test('a displaced connection cannot authorize a return, even with the correct source',options,async t=>{
  const f=await fixture(t);
  await f.run(call);
  const left=f.window.activeTextEditor;
  left.selection=new Selection(8,27,8,17);
  await f.run(compare);
  left.selection=new Selection(1,4,1,5);
  await assert.rejects(f.run(back),/OWNED_VIEW_CHANGED/);
  assert.deepEqual(f.requests,['source','compare']);
  assert.equal(f.window.activeTextEditor.document.text,hidden);
  assert.equal(left.document.text,hidden);
});

test('closing the bound model invalidates its URI before another command',options,async t=>{
  const f=await fixture(t);
  await f.run(call);
  const {document}=f.window.activeTextEditor;
  document.isClosed=true;
  f.closed.fire(document);
  await assert.rejects(f.run(compare),/OWNED_VIEW_CHANGED/);
  assert.deepEqual(f.requests,['source']);
  assert.equal(f.read(document.uri),hidden);
});

test('changing focus during the read cancels presentation and preserves a dirty buffer',options,async t=>{
  const f=await fixture(t,{compare:()=>{
    editor.document.isDirty=true;
    f.active.fire(undefined);
    f.active.fire(editor);
  }});
  await f.run(call);
  const editor=f.window.activeTextEditor;
  const text=editor.document.text;
  editor.selection=new Selection(8,27,8,17);
  await assert.rejects(f.run(compare),/OWNED_VIEW_CHANGED/);
  assert.equal(editor.document.text,text);
  assert.equal(f.read(editor.document.uri),hidden);
  editor.document.isDirty=false;
  f.changed.fire({document:editor.document});
  assert.equal(editor.document.text,hidden);
});
