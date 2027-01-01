'use strict';
const test=require('node:test'),assert=require('node:assert/strict');
const {createEditUI}=require('../lib/edit-ui.cjs');
function fixture(discardPlan){
 const commands=new Map(),calls=[],session={id:'session',file:'C:\\profile\\module.bsl',receipt:{revision:2}};
 const service={running:false,dispose(){},open:async()=>session,list:async()=>[session],inspect:async()=>({status:'editing',...session}),
  forFile:async file=>{if(file!==session.file)throw new Error('UNKNOWN_EDIT_DOCUMENT');return session;},
  save:async()=>{calls.push('publish');return {id:session.id,status:'saved',receipt:{revision:3}};}};
 const document={getText:()=> 'selected text',uri:{scheme:'file',fsPath:session.file},version:1,isClosed:false,isDirty:true,save:async()=>{calls.push('save-buffer');document.isDirty=false;return true;}};
 const vscode={workspace:{isTrusted:true,openTextDocument:async uri=>({uri})},Uri:{file:fsPath=>({scheme:'file',fsPath})},
  commands:{registerCommand:(n,f)=>{commands.set(n,f);return {dispose(){}};}},window:{activeTextEditor:{document},
   showTextDocument:async()=>calls.push('open'),showInformationMessage:m=>calls.push(m),showErrorMessage:m=>calls.push(m),showQuickPick:async rows=>rows[0]}};
 const views={selectedDraft:token=>{if(token!=='minted')throw new Error('UNKNOWN_VIEW_HANDLE');return session.receipt;},refreshDrafts(){calls.push('refresh-drafts');},openDraft:async(_,current=()=>true)=>{if(!current())return null;calls.push('diff');return ['original','candidate'];}};
 createEditUI(vscode,service,views,{subscriptions:[]},true,discardPlan);return {commands,calls,document,service,vscode,views};
}
test('foreign documents and cancelled buffer save never publish',async()=>{
 const f=fixture();await assert.rejects(f.commands.get('rentgen.editDraft')('forged'),/UNKNOWN_VIEW_HANDLE/);
 f.document.uri.fsPath='C:\\user-file.bsl';await assert.rejects(f.commands.get('rentgen.saveDraftEdit')(),/UNKNOWN_EDIT_DOCUMENT/);
 assert.equal(f.calls.includes('save-buffer'),false);assert.equal(f.calls.includes('publish'),false);
 f.document.uri.fsPath='C:\\profile\\module.bsl';f.document.save=async()=>false;
 await assert.rejects(f.commands.get('rentgen.saveDraftEdit')(),/EDIT_BUFFER_NOT_SAVED/);assert.equal(f.calls.includes('publish'),false);
});
test('publish follows buffer save; inspecting a session never publishes',async()=>{
 const f=fixture();await f.commands.get('rentgen.editDraft')('minted');
 await f.commands.get('rentgen.saveDraftEdit')();assert.ok(f.calls.indexOf('save-buffer')<f.calls.indexOf('publish'));
 await f.commands.get('rentgen.editResult')('session');assert.equal(f.calls.filter(c=>c==='publish').length,1);
});

test('a selected source opens a manual working copy without a model or draft mutation',async()=>{
 const f=fixture(),ref={relative_path:'Catalogs/Товары/Ext/ObjectModule.bsl'};let seen;
 f.views.selectedSource=token=>{assert.equal(token,'source-token');return ref;};
 f.vscode.window.showInputBox=async options=>{assert.equal(options.value,'ObjectModule.bsl');assert.equal(options.validateInput('Title'),undefined);return 'Ручная правка';};
 f.service.start=async(...args)=>{seen=args;return {id:'new-session',file:'C:\\profile\\new.bsl',kind:'source',source_ref:ref};};
 const value=await f.commands.get('rentgen.editSource')({token:'source-token'});
 assert.deepEqual(seen,[ref,'Ручная правка']);assert.equal(value.id,'new-session');assert.equal(value.receipt,undefined);
 assert.equal(f.calls.filter(c=>c==='open').length,1);assert.equal(f.calls.includes('publish'),false);assert.equal(f.calls.includes('diff'),false);
});

test('cancelled manual-source dialog and revoked trust do not create a session',async()=>{
 const f=fixture();let starts=0;f.views.selectedSource=()=>({relative_path:'Module.bsl'});f.service.start=async()=>{starts++;};
 f.vscode.window.showInputBox=async()=>undefined;assert.equal(await f.commands.get('rentgen.editSource')('source'),null);
 f.vscode.window.showInputBox=async()=>{f.vscode.workspace.isTrusted=false;return 'Title';};
 await assert.rejects(f.commands.get('rentgen.editSource')('source'),/TRUST_REQUIRED/);assert.equal(starts,0);
});

test('a new unsaved source session is discoverable through existing edit recovery',async()=>{
 const f=fixture(),session={id:'new-session',file:'C:\\profile\\new.bsl',kind:'source',source_ref:{relative_path:'Module.bsl'},created_at:'now'};
 f.service.list=async()=>[session];f.service.inspect=async id=>{assert.equal(id,session.id);return {...session,status:'editing'};};
 f.vscode.window.showQuickPick=async rows=>{assert.match(rows[0].label,/Из модуля.*Module.bsl/);return rows[0];};
 assert.equal((await f.commands.get('rentgen.editResult')()).id,session.id);
 assert.equal(f.calls.filter(c=>c==='open').length,1);assert.equal(f.calls.includes('publish'),false);
});

test('manual source command is contributed to the source tree without requiring a model',()=>{
 const manifest=require('../package.json'),command=manifest.contributes.commands.find(c=>c.command==='rentgen.editSource');
 assert.ok(command);assert.equal(command.enablement,'rentgen.ready && rentgen.editAvailable');
 for(const view of ['rentgen.sources','rentgen.metadata']){
  const menu=manifest.contributes.menus['view/item/context'].find(c=>c.command==='rentgen.editSource'&&c.when.includes('view == '+view+' '));
  assert.ok(menu);assert.match(menu.when,/viewItem == rentgen.source/);
  assert.equal(menu.when.includes('repair'),false);
 }
});

test('explicit manual title uses the same minted source and validation without replacing the interactive path',async()=>{
 const f=fixture(),ref={relative_path:'CommonModules/Module.bsl'};let starts=0,dialogs=0;
 f.views.selectedSource=token=>{if(token!=='minted-source')throw new Error('UNKNOWN_VIEW_HANDLE');return ref;};
 f.vscode.window.showInputBox=async()=>{dialogs++;throw new Error('UNEXPECTED_DIALOG');};
 f.service.start=async(source,title)=>{assert.equal(source,ref);assert.equal(title,'First manual');starts++;return {id:'new',file:'C:\\owned\\module.bsl'};};
 assert.equal((await f.commands.get('rentgen.editSource')('minted-source',{title:'First manual'})).id,'new');
 for(const options of [{title:'\n'},{title:'First manual',python:'C:\\other.exe'},null,[]]){
  await assert.rejects(f.commands.get('rentgen.editSource')('minted-source',options),/INVALID_DRAFT_TITLE/);
 }
 await assert.rejects(f.commands.get('rentgen.editSource')('forged',{title:'First manual'}),/UNKNOWN_VIEW_HANDLE/);
 assert.equal(starts,1);assert.equal(dialogs,0);assert.equal(f.calls.includes('publish'),false);
});

test('a source handle invalidated during the title dialog cancels before reading a module',async()=>{
 const f=fixture(),ref={relative_path:'Module.bsl'};let valid=true,starts=0;
 f.views.selectedSource=()=>{if(!valid)throw new Error('UNKNOWN_VIEW_HANDLE');return ref;};
 f.vscode.window.showInputBox=async()=>{valid=false;return 'Title';};f.service.start=async()=>{starts++;};
 assert.equal(await f.commands.get('rentgen.editSource')('source'),null);assert.equal(starts,0);assert.equal(f.calls.includes('open'),false);
});

for(const boundary of ['source-read','document-open'])test(`late manual source preparation preserves the session without changing editor after ${boundary}`,async()=>{
 const f=fixture(),ref={relative_path:'Module.bsl'},gate=deferred(),began=deferred();
 const session={id:'new-session',file:'C:\\profile\\new.bsl',kind:'source',source_ref:ref};
 f.views.selectedSource=()=>ref;f.vscode.window.showInputBox=async()=> 'Title';
 f.service.start=async()=>{if(boundary==='source-read'){began.resolve();await gate.promise;}return session;};
 f.vscode.workspace.openTextDocument=async uri=>{if(boundary==='document-open'){began.resolve();await gate.promise;}return {uri};};
 const pending=f.commands.get('rentgen.editSource')('source');await began.promise;
 f.vscode.window.activeTextEditor={document:{uri:{scheme:'file',fsPath:'C:\\other.bsl'},version:1}};gate.resolve();
 assert.equal((await pending).id,session.id);assert.equal(f.calls.includes('open'),false);assert.equal(f.calls.includes('publish'),false);
});

for(const alteration of ['new pin','typing','navigation'])test(`preparing an existing draft preserves local work after ${alteration}`,async()=>{
 const f=fixture(),gate=deferred(),began=deferred(),session=await f.service.open();let contextVersion=0;
 f.views.contextVersion=()=>contextVersion;
 f.service.open=async()=>{began.resolve();await gate.promise;return session;};
 const pending=f.commands.get('rentgen.editDraft')('minted');await began.promise;
 if(alteration==='new pin')contextVersion++;
 if(alteration==='typing')changed(f);
 if(alteration==='navigation')f.vscode.window.activeTextEditor={document:{uri:{scheme:'file',fsPath:'C:\\other.bsl'},version:1}};
 gate.resolve();assert.equal((await pending).id,session.id);
 assert.equal(f.calls.includes('open'),false);assert.equal(f.calls.includes('publish'),false);
});

for(const status of ['saved','unresolved'])test(`recovering a ${status} session reopens the editable working copy without publishing`,async()=>{
 const f=fixture(),session=await f.service.open();
 f.service.inspect=async()=>({...session,status});
 const shown=[];
 f.vscode.window.showTextDocument=async document=>shown.push(document.uri.fsPath);
 const result=await f.commands.get('rentgen.editResult')(session.id);
 assert.equal(result.status,status);
 assert.deepEqual(shown,[session.file]);
 assert.equal(f.calls.includes('publish'),false);
 assert.equal(f.calls.includes('save-buffer'),false);
});

function deferred(){let resolve;const promise=new Promise(r=>{resolve=r;});return {promise,resolve};}
function changed(f,{dirty=true}={}){f.document.version++;f.document.isDirty=dirty;}
function infos(f){return f.calls.filter(c=>typeof c==='string'&&c.startsWith('Рентген: сохранена'));}

test('buffer changed during session lookup refuses submission and preserves the edit',async()=>{
 const f=fixture(),gate=deferred(),began=deferred(),lookup=f.service.forFile;
 f.service.forFile=async file=>{began.resolve();await gate.promise;return lookup(file);};
 const pending=f.commands.get('rentgen.saveDraftEdit')();await began.promise;changed(f);gate.resolve();
 await assert.rejects(pending,/EDIT_BUFFER_CHANGED/);
 assert.equal(f.calls.includes('publish'),false);assert.equal(f.calls.includes('save-buffer'),false);assert.equal(f.document.isDirty,true);
});

test('successful buffer save that leaves newer dirty edits must not submit old disk bytes',async()=>{
 const f=fixture(),gate=deferred(),began=deferred();
 f.document.save=async()=>{began.resolve();await gate.promise;return true;};
 const pending=f.commands.get('rentgen.saveDraftEdit')();await began.promise;changed(f);gate.resolve();
 await assert.rejects(pending,/EDIT_BUFFER_NOT_SAVED/);
 assert.equal(f.calls.includes('publish'),false);assert.equal(f.document.isDirty,true);
});

test('format-on-save may change version when the saved buffer is clean',async()=>{
 const f=fixture();f.document.save=async()=>{f.document.version++;f.document.isDirty=false;return true;};
 const result=await f.commands.get('rentgen.saveDraftEdit')();
 assert.equal(result.receipt.revision,3);assert.equal(f.calls.filter(c=>c==='publish').length,1);assert.equal(infos(f).length,1);
});

for(const alteration of ['typing','autosave','navigation','closed'])test(`${alteration} while Core saves preserves receipt without stealing focus or replay`,async()=>{
 const f=fixture(),gate=deferred(),began=deferred(),save=f.service.save;
 f.service.save=async()=>{began.resolve();await gate.promise;return save();};
 const pending=f.commands.get('rentgen.saveDraftEdit')();await began.promise;
 if(alteration==='typing')changed(f);
 if(alteration==='autosave')changed(f,{dirty:false});
 if(alteration==='navigation')f.vscode.window.activeTextEditor={document:{uri:{scheme:'file',fsPath:'other.bsl'}}};
 if(alteration==='closed')f.document.isClosed=true;
 gate.resolve();const result=await pending;
 assert.equal(result.status,'saved');assert.equal(result.receipt.revision,3);
 assert.equal(f.calls.filter(c=>c==='publish').length,1);assert.equal(f.calls.includes('refresh-drafts'),true);
 assert.equal(f.calls.includes('diff'),false);assert.equal(infos(f).length,0);
});

test('save command stays busy through deferred diff and passes the document guard',async()=>{
 const f=fixture(),gate=deferred(),began=deferred();
 f.views.openDraft=async(_,current=()=>true)=>{began.resolve();await gate.promise;if(!current())return null;f.calls.push('diff');return ['original','candidate'];};
 const pending=f.commands.get('rentgen.saveDraftEdit')();await began.promise;
 const blocked=assert.rejects(f.commands.get('rentgen.saveDraftEdit')(),/EDIT_RUNNING/);
 changed(f,{dirty:false});gate.resolve();await blocked;assert.equal((await pending).receipt.revision,3);
 assert.equal(f.calls.filter(c=>c==='publish').length,1);assert.equal(f.calls.includes('diff'),false);assert.equal(infos(f).length,0);
});

test('the requested diff may take focus and still report the exact stable saved revision',async()=>{
 const f=fixture();f.views.openDraft=async(_,current=()=>true)=>{
  assert.equal(current(),true);f.calls.push('diff');
  const candidate={toString:()=> 'rentgen-view://candidate/module.bsl'};
  f.vscode.window.activeTextEditor={document:{uri:candidate}};
  assert.equal(current(),false);assert.equal(current([candidate]),true);
  assert.equal(current([{toString:()=> 'rentgen-view://other/module.bsl'}]),false);
  return ['original',candidate];
 };
 assert.equal((await f.commands.get('rentgen.saveDraftEdit')()).receipt.revision,3);
 assert.equal(infos(f).length,1);
});

test('navigation after diff submission suppresses only the late toast, preserving committed receipt',async()=>{
 const f=fixture(),gate=deferred(),began=deferred();
 const candidate={toString:()=> 'rentgen-view://candidate/module.bsl'};
 f.views.openDraft=async(_,current)=>{assert.equal(current(),true);f.calls.push('diff');began.resolve();await gate.promise;return ['original',candidate];};
 const pending=f.commands.get('rentgen.saveDraftEdit')();await began.promise;
 f.vscode.window.activeTextEditor={document:{uri:{toString:()=> 'file:///other.bsl'}}};gate.resolve();
 const result=await pending;assert.equal(result.status,'saved');assert.equal(result.receipt.revision,3);
 assert.equal(f.calls.filter(c=>c==='publish').length,1);assert.equal(f.calls.filter(c=>c==='diff').length,1);assert.equal(infos(f).length,0);
});

test('the service receives exactly the clean text after format on save',async()=>{
 const f=fixture(), seen=[];
 f.document.save=async()=>{
  f.document.version++; f.document.isDirty=false; f.document.getText=()=> 'formatted\r\n';
  return true;
 };
 f.service.save=async(id,expected)=>{seen.push([id,expected]);return {status:'unchanged'};};
 await f.commands.get('rentgen.saveDraftEdit')();
 assert.deepEqual(seen,[['session','formatted\r\n']]);
});

function restoreFixture(){
 const f=fixture(expected=>f.read(expected));
 const {vscode,document,views,commands}=f,editor=vscode.window.activeTextEditor;
 f.events=new Map();
 const listen=key=>fn=>{
  assert.ok(!f.events.has(key));
  f.events.set(key,fn);
  return {dispose(){assert.ok(f.events.delete(key));}};
 };
 vscode.workspace.onDidChangeTextDocument=listen('change');
 vscode.workspace.onDidCloseTextDocument=listen('close');
 vscode.window.onDidChangeActiveTextEditor=listen('editor');
 f.epoch=1;views.contextVersion=()=>f.epoch;
 vscode.Range=class Range{constructor(start,end){this.start=start;this.end=end;}};
 document.encoding='utf8';document.eol=1;
 document.getText=()=>'// 😀 local\n';
 document.positionAt=offset=>({offset});
 f.reads=[];f.writes=[];
 f.read=async expected=>{
  f.reads.push(expected);
  const confirmed=expected!==undefined;
  return {plan:{revision:2,plan_id:'b'.repeat(64),confirmed},text:confirmed?'Текст\n':undefined};
 };
 editor.edit=async(builder,options)=>{
  builder({replace:(range,text)=>f.writes.push({start:range.start.offset,end:range.end.offset,text,options})});
  return true;
 };
 f.restore=commands.get('rentgen.restoreEditBuffer');
 f.accept=()=>{vscode.window.showQuickPick=async rows=>rows[1];};
 return f;
}

test('only a fresh explicit choice restores the entire buffer in one undo step',async()=>{
 const f=restoreFixture();
 await assert.rejects(f.restore({confirmed:true}),/UNKNOWN_EDIT_DOCUMENT/);
 f.vscode.window.showQuickPick=async rows=>{
  assert.equal(rows[0].label,'Отмена');assert.match(rows[1].label,/v2/);return rows[0];
 };
 assert.equal(await f.restore(),null);
 assert.equal(f.events.size,0);
 assert.deepEqual(f.reads,[undefined]);assert.deepEqual(f.writes,[]);
 f.accept();
 assert.deepEqual(await f.restore(),{status:'restored',revision:2});
 assert.deepEqual(f.reads,[undefined,undefined,'b'.repeat(64)]);
 assert.deepEqual(f.writes,[{start:0,end:f.document.getText().length,text:'Текст\n',
  options:{undoStopBefore:true,undoStopAfter:true}}]);
 assert.equal(f.events.size,0);
 assert.equal(f.calls.includes('publish')||f.calls.includes('save-buffer'),false);
});

test('a late read, focus round trip, access loss or replacement cannot overwrite newer typing',async()=>{
 const interrupts=[
  f=>{f.document.version++;},f=>{f.document.isDirty=false;},f=>{f.document.isClosed=true;},
  f=>{f.vscode.workspace.isTrusted=false;},f=>{f.epoch++;},f=>{f.document.encoding='utf8bom';},
  f=>{f.document.eol=2;},f=>{f.events.get('change')({document:f.document});},
  f=>{f.events.get('close')(f.document);},f=>{f.events.get('editor')({});f.events.get('editor')(f.vscode.window.activeTextEditor);},
  f=>{f.vscode.window.activeTextEditor={document:f.document};},f=>{f.service.running=true;}
 ];
 for(const interrupt of interrupts)for(const phase of ['first','confirm','second']){
  const f=restoreFixture(),read=f.read;
  f.read=async expected=>{
   const result=await read(expected);
   if(phase===(expected?'second':'first'))interrupt(f);
   return result;
  };
  f.vscode.window.showQuickPick=async rows=>{
   if(phase==='confirm')interrupt(f);
   return rows[1];
  };
  await assert.rejects(f.restore(),/EDIT_BUFFER_CHANGED|TRUST_REQUIRED/);
  assert.deepEqual(f.writes,[]);assert.equal(f.events.size,0);
  assert.equal(f.reads.length,phase==='second'?2:1);
 }
});

test('a refused read, different plan or a version conflict leaves the working copy alone',async()=>{
 for(const failure of ['denied','changed','refused','unconfirmed','empty']){
  const f=restoreFixture(),read=f.read;
  f.accept();
  f.read=async expected=>{
   const result=await read(expected);
   if(!expected)return result;
   if(failure==='denied')throw new Error('PROJECT_FORBIDDEN');
   if(failure==='changed')result.plan.plan_id='d'.repeat(64);
   if(failure==='unconfirmed')result.plan.confirmed=false;
   if(failure==='empty')delete result.text;
   return result;
  };
  if(failure==='refused')f.vscode.window.activeTextEditor.edit=async()=>false;
  await assert.rejects(f.restore(),/EDIT_BUFFER_CHANGED|PROJECT_FORBIDDEN/);
  assert.equal(f.events.size,0);assert.deepEqual(f.writes,[]);
  assert.equal(f.calls.includes('publish')||f.calls.includes('save-buffer'),false);
 }
});

test('restore and publish cannot overlap while the confirmation is open',async()=>{
 const f=restoreFixture();
 f.vscode.window.showQuickPick=async()=>{
  await assert.rejects(f.commands.get('rentgen.saveDraftEdit')(),/EDIT_RUNNING/);
  await assert.rejects(f.restore(),/EDIT_RUNNING/);
  return undefined;
 };
 assert.equal(await f.restore(),null);
 assert.equal(f.events.size,0);assert.deepEqual(f.writes,[]);
 f.document.isDirty=false;
 await assert.rejects(f.restore(),/EDIT_BUFFER_CLEAN/);
});
