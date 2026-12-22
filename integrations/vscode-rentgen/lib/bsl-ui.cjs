'use strict';
const {interruptionMessage}=require('./run-lifecycle.cjs');
const {isDeepStrictEqual}=require('node:util');
function createBslUI(vscode,service,views,context,enabled,{problems=null}={}){
 let busy=false;
 const check=()=>{if(!vscode.workspace.isTrusted)throw new Error('TRUST_REQUIRED');if(!enabled)throw new Error('BSL_REQUIRES_DEV8');};
 async function show(result,current=()=>true){
  check();if(!current())return result;
  if(problems){
   const presented=await problems.present(result,{isCurrent:current});
   check();if(!current()||['stale','untrusted','disposed'].includes(presented.status))return result;
   if(['published','clean'].includes(presented.status)){
    await vscode.window.showTextDocument(presented.uri,{preview:false});
    check();if(!current())return result;
    // Some Extension Hosts implement DiagnosticCollection without the
    // VS Code panel command. Keep the verified diagnostics on their URI.
    if(presented.status==='published'){
     const command='workbench.actions.view.problems';
     const available=!vscode.commands.getCommands||(await vscode.commands.getCommands()).includes(command);
     check();if(!current())return result;
     if(available)await vscode.commands.executeCommand(command);
    }
    check();if(!current())return result;
    void vscode.window.showInformationMessage(`Рентген: BSL версии ${result.receipt.revision}: ${presented.count} замечаний. Проверены сохранённые байты; функциональные тесты не запускались.`);
    return result;
   }
   if(presented.status==='unsupported_coordinates'){
    void vscode.window.showInformationMessage('Рентген: координаты этого текста не поддерживаются панелью Problems. Результат BSL сохранён; чистота кода не подтверждается этим отображением.');
   }
  }
  const status=result.report?.diagnostic?.diagnostics_status;
  const message=result.status!=='completed'?interruptionMessage(result)??'Результат не сохранён. Завершение проверки не подтверждено; автоматического повторения нет.':
   status==='clean'?'BSL: замечаний в выбранной версии не найдено.':
   status==='diagnostics_present'?'BSL: в выбранной версии есть замечания.':
   status==='unsupported'?'BSL: этот модуль не поддерживается профилем проверки.':'BSL: анализ завершился технической ошибкой.';
  const document=await vscode.workspace.openTextDocument({language:'json',content:JSON.stringify(result,null,2)});
  check();if(!current())return result;
  await vscode.window.showTextDocument(document,{preview:false});
  check();if(!current())return result;
  void vscode.window.showInformationMessage(`Рентген: ${message} Функциональные тесты не запускались.`);return result;
 }
 async function start(selection){
  check();if(busy||service.running)throw new Error('BSL_RUNNING');
  const token=typeof selection==='string'?selection:selection?.token;
  const receipt=views.selectedDraft(token);busy=true;
  const contextVersion=views.contextVersion?.();
  // Refresh/new-save invalidation only controls automatic presentation. The
  // exact historical check remains stored and may be opened explicitly.
  const current=()=>{
   if(contextVersion!==undefined&&views.contextVersion()!==contextVersion)return false;
   try{return isDeepStrictEqual(views.selectedDraft(token),receipt);}
   catch(error){if(error?.message==='UNKNOWN_VIEW_HANDLE')return false;throw error;}
  };
  try{
   await vscode.commands.executeCommand('setContext','rentgen.bslRunning',true);
   const result=await vscode.window.withProgress({location:vscode.ProgressLocation.Notification,title:`Рентген: BSL-проверка версии ${receipt.revision}`,cancellable:true},async(_,token)=>{
    if(token.isCancellationRequested)throw new Error('BSL_CANCELLED');
    const subscription=token.onCancellationRequested(()=>service.cancel());
    try{return await service.start(receipt);}finally{subscription.dispose();}
   });return await show(result,current);
  }finally{busy=false;await vscode.commands.executeCommand('setContext','rentgen.bslRunning',false);}
 }
 async function inspect(id){
  check();if(busy||service.running)throw new Error('BSL_RUNNING');
  if(!id){
   const rows=await service.list();
   const selected=await vscode.window.showQuickPick(rows.map(row=>({label:`v${row.receipt.revision} · ${row.receipt.source_ref.relative_path}`,description:row.created_at,detail:row.id,id:row.id})),{title:'Сохранённые BSL-проверки'});
   if(!selected)return null;id=selected.id;
  }return show(await service.inspect(id));
 }
 for(const [name,fn]of [['rentgen.bslCheck',start],['rentgen.bslResult',inspect]])context.subscriptions.push(vscode.commands.registerCommand(name,async(...args)=>{
  try{return await fn(...args);}catch(error){problems?.clear('failed');void vscode.window.showErrorMessage('Рентген: '+error.message);throw error;}
 }));
 context.subscriptions.push(vscode.commands.registerCommand('rentgen.cancelBslCheck',expected=>{
  check();
  if(!busy||!service.running||expected!==undefined&&expected!==service.activeRun())return false;
  service.cancel();
  return true;
 }));
 context.subscriptions.push(service);return Object.freeze({runs:()=>service.list(),activeRun:()=>service.activeRun(),
  status(id){check();if(busy||service.running)throw new Error('BSL_RUNNING');return service.inspect(id);}});
}
module.exports={createBslUI};
