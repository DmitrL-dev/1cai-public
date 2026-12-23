'use strict';
const test=require('node:test');
const assert=require('node:assert/strict');
const {createPlatformUI}=require('../lib/platform-ui.cjs');
const {Handles}=require('../lib/state.cjs');
function fixture() {
  const commands=new Map(), calls=[],context={subscriptions:[]};
  const service={running:false,dispose(){},cancel(){calls.push('cancel');},list:async()=>[],
    start:async()=>{calls.push('start');return {status:'completed',report:{analysis:{baseline:{status:'passed'},candidate:{status:'diagnostics_present'}}}};},
    inspect:async()=>{calls.push('inspect');return {status:'incomplete'};}};
  const vscode={workspace:{isTrusted:true,openTextDocument:async value=>{calls.push(value);return value;}},ProgressLocation:{Notification:15},
    commands:{registerCommand:(id,fn)=>{commands.set(id,fn);return {dispose(){}};},executeCommand:async()=>{}},
    window:{showOpenDialog:async()=>undefined,showInputBox:async()=>undefined,showQuickPick:async()=>undefined,
      showTextDocument:async()=>{},showInformationMessage:m=>calls.push(m),showErrorMessage:m=>calls.push(m),
      withProgress:async(_,fn)=>fn({}, {isCancellationRequested:false,onCancellationRequested:()=>({dispose(){}})})}};
  createPlatformUI(vscode,service,{selectedDraft:token=>{if(token!=='minted')throw new Error('UNKNOWN_VIEW_HANDLE');return {revision:2};}},context,true);
  return {commands,calls,service,vscode};
}
test('forged draft handle and cancelled executable picker launch nothing',async()=>{
  const f=fixture();await assert.rejects(f.commands.get('rentgen.platformCheck')('forged'),/UNKNOWN_VIEW_HANDLE/);
  assert.equal(await f.commands.get('rentgen.platformCheck')('minted'),null);
  assert.equal(f.calls.includes('start'),false);
});
test('diagnostics and incomplete recovery are not presented as successful tests',async()=>{
  const f=fixture();f.vscode.window.showOpenDialog=async()=>[{fsPath:'C:\\1cv8.exe'}];
  await f.commands.get('rentgen.platformCheck')('minted');
  assert.ok(f.calls.some(c=>typeof c==='string'&&c.includes('замечания')));
  await f.commands.get('rentgen.platformResult')('known-id');
  assert.equal(f.calls.filter(c=>c==='start').length,1);
  assert.equal(f.calls.filter(c=>c==='inspect').length,1);
  assert.ok(f.calls.some(c=>typeof c==='string'&&c.includes('не подтверждено')));
});

test('compare a historical draft without showing logs, restarting or implying a build',async()=>{
  const f=fixture(), seen=[];
  const item={id:'known',created_at:'then',receipt:{revision:4,source_ref:{relative_path:'Module.bsl'}}};
  f.service.list=async()=>[item];
  f.vscode.window.showQuickPick=async items=>items[0];
  f.vscode.window.showInformationMessage=(message,options)=>seen.push(options.detail);
  f.service.verifyInputs=async (id,original)=>{
    assert.equal(id,item.id);assert.equal(original,item);
    return {run_id:id,revision:4,baseline:'passed',candidate:'diagnostics_present',files:2,
      baseline_bytes:80,candidate_bytes:92,build_inputs_id:'hash',report_sha256:'digest',log:'secret text'};
  };
  const verify=f.commands.get('rentgen.verifyCompileInputs');
  assert.equal((await verify()).revision,4);
  assert.match(seen[0],/Черновик v4 · есть замечания/);
  assert.match(seen[0],/не различает эти сохранения/);
  assert.match(seen[0],/не подтверждены/);
  assert.doesNotMatch(seen[0],/secret/);
  assert.deepEqual(f.calls,[]);
  f.vscode.window.showQuickPick=async()=>undefined;
  assert.equal(await verify(),null);
  f.vscode.window.showQuickPick=async rows=>{f.vscode.workspace.isTrusted=false;return rows[0];};
  await assert.rejects(verify(),/TRUST_REQUIRED/);
  assert.equal(seen.length,1);
});

test('only a verified save shows its operation alongside the input comparison',async()=>{
  const f=fixture(), seen=[];
  f.vscode.window.showInformationMessage=(_,options)=>seen.push(options.detail);
  f.service.verifyInputs=async()=>({run_id:'known',revision:4,baseline:'passed',candidate:'passed',
    draft_binding:'saved_operation',operation_id:'original-operation',files:2,baseline_bytes:80,candidate_bytes:80});
  await f.commands.get('rentgen.verifyCompileInputs')('known');
  assert.match(seen[0],/Операция сохранения · original-operation/);
  assert.doesNotMatch(seen[0],/не различает/);
  assert.match(seen[0],/не подтверждены/);
});

test('explicit automation path uses the same minted selection and service',async()=>{
  const f=fixture();let selected;
  f.vscode.window.showOpenDialog=async()=>{throw new Error('Unexpected picker');};
  f.service.start=async(receipt,platform)=>{selected={receipt,platform};return {status:'incomplete'};};
  await assert.rejects(f.commands.get('rentgen.platformCheck')('forged','C:\\1cv8.exe'),/UNKNOWN_VIEW_HANDLE/);
  await f.commands.get('rentgen.platformCheck')('minted','C:\\1cv8.exe');
  assert.deepEqual(selected,{receipt:{revision:2},platform:'C:\\1cv8.exe'});
});

function deferred(){let resolve;const promise=new Promise(done=>{resolve=done;});return {promise,resolve};}
function pendingCheck(status='completed'){
  const commands=new Map(),messages=[],errors=[],opened=[],shown=[],handles=new Handles();
  const receipt={draft_id:'draft',revision:3,proposal_content_id:'a'.repeat(64)};
  const token=handles.add(receipt),started=deferred(),completed=deferred();
  const result={run_id:'run-v3',status,report:{analysis:{baseline:{status:'passed'},candidate:{status:'passed'}}}};
  let starts=0,reads=0,contextVersion=0;
  const vscode={workspace:{isTrusted:true,openTextDocument:async value=>{opened.push(value);return value;}},
    ProgressLocation:{Notification:15},commands:{registerCommand:(name,fn)=>{commands.set(name,fn);return {dispose(){}};},executeCommand:async()=>{}},
    window:{showTextDocument:async value=>shown.push(value),showInformationMessage:value=>messages.push(value),
      showErrorMessage:value=>errors.push(value),withProgress:async(_,fn)=>fn({}, {isCancellationRequested:false,onCancellationRequested:()=>({dispose(){}})})}};
  const service={running:false,dispose(){},cancel(){},start:async(selected,platform)=>{
    assert.deepEqual(selected,receipt);assert.equal(platform,'C:\\1cv8.exe');starts++;started.resolve();await completed.promise;return result;
  },inspect:async id=>{assert.equal(id,result.run_id);reads++;return result;}};
  createPlatformUI(vscode,service,{selectedDraft:selected=>handles.get(selected),contextVersion:()=>contextVersion},{subscriptions:[]},true);
  return {commands,vscode,handles,token,receipt,result,started,completed,messages,errors,opened,shown,
    changeContext:()=>{contextVersion++;},counts:()=>({starts,reads})};
}

for(const status of ['completed','incomplete','failed'])test(`an invalidated ${status} platform check stays recoverable without automatic presentation`,async()=>{
  const f=pendingCheck(status),pending=f.commands.get('rentgen.platformCheck')(f.token,'C:\\1cv8.exe');
  await f.started.promise;f.handles.clear();f.handles.add({...f.receipt,revision:4});
  f.completed.resolve();assert.equal(await pending,f.result);
  assert.deepEqual(f.opened,[]);assert.deepEqual(f.shown,[]);assert.deepEqual(f.messages,[]);assert.deepEqual(f.errors,[]);
  assert.equal(await f.commands.get('rentgen.platformResult')(f.result.run_id),f.result);
  assert.equal(f.shown.length,1);assert.equal(f.messages.length,1);assert.deepEqual(f.counts(),{starts:1,reads:1});
});

test('draft invalidation while the platform report loads suppresses automatic display',async()=>{
  const f=pendingCheck(),loading=deferred(),loaded=deferred();
  f.vscode.workspace.openTextDocument=async value=>{f.opened.push(value);loading.resolve();return loaded.promise;};
  const pending=f.commands.get('rentgen.platformCheck')({token:f.token},'C:\\1cv8.exe');
  await f.started.promise;f.completed.resolve();await loading.promise;f.handles.clear();loaded.resolve({language:'json'});
  assert.equal(await pending,f.result);assert.equal(f.opened.length,1);
  assert.deepEqual(f.shown,[]);assert.deepEqual(f.messages,[]);assert.deepEqual(f.errors,[]);
});

test('platform check compares the complete receipt rather than just its revision',async()=>{
  const f=pendingCheck(),pending=f.commands.get('rentgen.platformCheck')(f.token,'C:\\1cv8.exe');
  await f.started.promise;f.handles.records.set(f.token,{...f.receipt,proposal_content_id:'b'.repeat(64)});
  f.completed.resolve();assert.equal(await pending,f.result);
  assert.deepEqual(f.opened,[]);assert.deepEqual(f.shown,[]);assert.deepEqual(f.messages,[]);
});

test('a still-valid historical platform check is displayed even with a newer revision present',async()=>{
  const f=pendingCheck();f.handles.add({...f.receipt,revision:4});
  const pending=f.commands.get('rentgen.platformCheck')(f.token,'C:\\1cv8.exe');
  await f.started.promise;
  // Equivalent receipt objects remain valid; object identity alone is not the contract.
  f.handles.records.set(f.token,{...f.receipt});
  f.completed.resolve();assert.equal(await pending,f.result);
  assert.equal(f.shown.length,1);assert.equal(f.messages.length,1);assert.deepEqual(f.counts(),{starts:1,reads:0});
});

test('platform check remains busy through display and suppresses a stale late announcement',async()=>{
  const f=pendingCheck(),displaying=deferred(),displayed=deferred();
  f.vscode.window.showTextDocument=async value=>{f.shown.push(value);displaying.resolve();await displayed.promise;};
  const pending=f.commands.get('rentgen.platformCheck')(f.token,'C:\\1cv8.exe');
  await f.started.promise;f.completed.resolve();await displaying.promise;
  await assert.rejects(f.commands.get('rentgen.platformCheck')(f.token,'C:\\1cv8.exe'),/PLATFORM_RUNNING/);
  f.handles.clear();displayed.resolve();assert.equal(await pending,f.result);
  // An already submitted display cannot be recalled; only its late toast is suppressed.
  assert.equal(f.shown.length,1);assert.deepEqual(f.messages,[]);assert.deepEqual(f.counts(),{starts:1,reads:0});
  assert.equal(await f.commands.get('rentgen.platformResult')(f.result.run_id),f.result);
  assert.deepEqual(f.counts(),{starts:1,reads:1});
});
test('changing the workbench pin suppresses an automatic platform report while its historical receipt remains valid',async()=>{
  const f=pendingCheck(),pending=f.commands.get('rentgen.platformCheck')(f.token,'C:\\1cv8.exe');
  await f.started.promise;f.changeContext();f.completed.resolve();assert.equal(await pending,f.result);
  assert.deepEqual(f.opened,[]);assert.deepEqual(f.shown,[]);assert.deepEqual(f.messages,[]);
  assert.deepEqual(f.handles.get(f.token),f.receipt);
  assert.equal(await f.commands.get('rentgen.platformResult')(f.result.run_id),f.result);
  assert.deepEqual(f.counts(),{starts:1,reads:1});assert.equal(f.shown.length,1);
});
