'use strict';
const {draftTitle}=require('./core.cjs');
const {isDeepStrictEqual}=require('node:util');
function createEditUI(vscode,service,views,context,enabled,discardPlan){
 let busy=false,choosingRestore=false;
 function check(){if(!vscode.workspace.isTrusted)throw new Error('TRUST_REQUIRED');if(!enabled)throw new Error('EDIT_REQUIRES_DEV7_OR_DEV8');}
 async function openFile(session,current=()=>true){
  check();if(!current())return session;
  const document=await vscode.workspace.openTextDocument(vscode.Uri.file(session.file));check();
  if(current())await vscode.window.showTextDocument(document,{preview:false});return session;
 }
 async function show(result,current=()=>true,notificationCurrent=current,contextCurrent=()=>true){
  check();
  if(result.status==='saved'){
   // Capture before our own list invalidation. A later commit stays retained,
   // but must not replace a workbench context selected while Core was saving.
   const selectedContext=contextCurrent();
   views.refreshDrafts();if(!selectedContext||!current())return result;
   const opened=await views.openDraft(result.receipt,current);check();
   if(opened!==null&&notificationCurrent(opened))void vscode.window.showInformationMessage(`Рентген: сохранена версия ${result.receipt.revision} черновика. Запустите проверки этой версии; конфигурация не изменялась.`);
  }else if(!current())return result;
  else if(result.status==='unchanged')void vscode.window.showInformationMessage('Рентген: сохранённые байты не изменились; новая версия не создана.');
  else if(result.status==='unresolved')void vscode.window.showInformationMessage('Рентген: результат сохранения не подтверждён. '+(result.error||'')+' Рабочая копия сохранена. Повторной отправки нет; получите результат операции или откройте новую сессию из актуальной версии.');
  else await openFile(result);
  return result;
 }
 async function open(selection){
  check();const token=typeof selection==='string'?selection:selection?.token,receipt=views.selectedDraft(token);
  const document=vscode.window.activeTextEditor?.document,version=document?.version,contextVersion=views.contextVersion?.();
  const current=()=>{
   if(!vscode.workspace.isTrusted||document?.isClosed||vscode.window.activeTextEditor?.document!==document||document?.version!==version)return false;
   if(contextVersion!==undefined&&views.contextVersion()!==contextVersion)return false;
   try{return isDeepStrictEqual(views.selectedDraft(token),receipt);}
   catch(error){if(error.message==='UNKNOWN_VIEW_HANDLE')return false;throw error;}
  };
  return openFile(await service.open(receipt),current);
 }
 async function start(selection, options){
  check();if(busy||service.running)throw new Error('EDIT_RUNNING');
  const token=typeof selection==='string'?selection:selection?.token,ref=views.selectedSource(token);
  const document=vscode.window.activeTextEditor?.document,version=document?.version;
  const current=()=>{
   if(!vscode.workspace.isTrusted||document?.isClosed||vscode.window.activeTextEditor?.document!==document||document?.version!==version)return false;
   try{return views.selectedSource(token)===ref;}catch(error){if(error.message==='UNKNOWN_VIEW_HANDLE')return false;throw error;}
  };busy=true;
  try{
   if(options!==undefined&&(!options||typeof options!=='object'||Array.isArray(options)||Object.keys(options).join(',')!=='title'))throw new Error('INVALID_DRAFT_TITLE');
   const title=options===undefined?await vscode.window.showInputBox({title:'Новый ручной черновик',value:[...ref.relative_path.split('/').at(-1)].slice(0,240).join(''),
    prompt:'Откроется рабочая копия модуля. Первая версия появится после команды «Сохранить версию черновика».',
    validateInput:value=>{try{draftTitle(value);}catch{return 'Введите название до 240 символов без управляющих знаков';}}}):options.title;
   if(title===undefined)return null;check();draftTitle(title);if(!current())return null;
   return await openFile(await service.start(ref,title),current);
  }finally{busy=false;}
 }
 async function save(){
  check();if(busy||service.running)throw new Error('EDIT_RUNNING');busy=true;
  try{
   const document=vscode.window.activeTextEditor?.document;
   if(document?.uri.scheme!=='file')throw new Error('UNKNOWN_EDIT_DOCUMENT');
   const file=document.uri.fsPath,initialVersion=document.version;
   const contextVersion=views.contextVersion?.();
   const contextCurrent=()=>contextVersion===undefined||views.contextVersion()===contextVersion;
   const sameDocument=()=>!document.isClosed&&document.uri.scheme==='file'&&document.uri.fsPath===file;
   const selected=await service.forFile(file);check();
   if(!sameDocument()||document.version!==initialVersion)throw new Error('EDIT_BUFFER_CHANGED');
   if(document.isDirty&&!await document.save())throw new Error('EDIT_BUFFER_NOT_SAVED');
   check();if(!sameDocument()||document.isDirty)throw new Error('EDIT_BUFFER_NOT_SAVED');
   // Format-on-save may produce a new clean version. Later edits, including an
   // autosave back to clean, must not present this completion as the current buffer.
   const version=document.version;
   const bufferCurrent=()=>sameDocument()&&document.version===version&&!document.isDirty;
   const current=opened=>{
    const active=vscode.window.activeTextEditor?.document;
    return vscode.workspace.isTrusted&&bufferCurrent()&&(active===document||(Array.isArray(opened)&&opened.some(uri=>uri.toString()===active?.uri?.toString())));
   };
   const notificationCurrent=opened=>{
    const active=vscode.window.activeTextEditor?.document;
    return bufferCurrent()&&(active===document||(Array.isArray(opened)&&opened.some(uri=>uri.toString()===active?.uri?.toString())));
   };
   const expectedText=document.getText();
   return await show(await service.save(selected.id,expectedText),current,notificationCurrent,contextCurrent);
  }finally{busy=false;}
 }
 function restoreError(error){
  return ({
   UNKNOWN_EDIT_DOCUMENT:'Откройте рабочую копию ручного черновика.',
   EDIT_BUFFER_CLEAN:'В рабочей копии нет несохранённых правок.',
   EDIT_BUFFER_CHANGED:'Редактор или версия изменились. Проверьте ввод и повторите команду.',
   EDIT_SAVE_UNRESOLVED:'Сначала получите результат предыдущего сохранения черновика.',
   EDIT_DISK_CHANGED:'Файл отличается от подтверждённой версии. Текущий ввод сохранён в редакторе.',
   WORKBENCH_BINDING_MISMATCH:'Проверьте версию, кодировку и окончания строк. Текст оставлен без изменений.',
   PROJECT_FORBIDDEN:'Доступ к проекту отозван. Замена отменена.',
   WORKBENCH_RUNTIME_OUTDATED:'Для возврата текста нужна новая версия модуля редактора.'
  })[error.message]||error.message;
 }
 async function restore(...args){
  check();
  if(args.length)throw new Error('UNKNOWN_EDIT_DOCUMENT');
  if(!discardPlan)throw new Error('WORKBENCH_RUNTIME_OUTDATED');
  if(busy||service.running)throw new Error('EDIT_RUNNING');
  const editor=vscode.window.activeTextEditor,doc=editor?.document;
  if(doc?.uri.scheme!=='file')throw new Error('UNKNOWN_EDIT_DOCUMENT');
  if(!doc.isDirty)throw new Error('EDIT_BUFFER_CLEAN');
  const {version,encoding,eol}=doc,contextVersion=views.contextVersion(),listeners=[];
  let stale=false;
  function current(){
   check();
   if(stale||service.running||vscode.window.activeTextEditor!==editor||editor.document!==doc||
      doc.isClosed||!doc.isDirty||doc.version!==version||doc.encoding!==encoding||doc.eol!==eol||
      views.contextVersion()!==contextVersion)throw new Error('EDIT_BUFFER_CHANGED');
  }
  busy=true;
  try{
   listeners.push(vscode.window.onDidChangeActiveTextEditor(active=>{if(active!==editor)stale=true;}));
   listeners.push(vscode.workspace.onDidCloseTextDocument(closed=>{if(closed===doc)stale=true;}));
   listeners.push(vscode.workspace.onDidChangeTextDocument(event=>{if(event.document===doc)stale=true;}));
   const {plan}=await discardPlan();
   current();
   const from=plan.revision?'из черновика v'+plan.revision:'из снимка';
   const replace={label:'Вернуть текст '+from,detail:'Изменится только текст в редакторе. Вернуть ввод можно командой «Отменить».'};
   const choice= vscode.window.showQuickPick([{label:'Отмена',detail:'Оставить текущий ввод'},replace],
    {title:'Заменить несохранённый текст рабочей копии?',ignoreFocusOut:false});
   choosingRestore=true;
   let selected;
   try{selected=await choice;}finally{choosingRestore=false;}
   if(selected!==replace)return null;
   current();
   const confirmed=await discardPlan(plan.plan_id);
   current();
   if(confirmed.plan.plan_id!==plan.plan_id||confirmed.plan.confirmed!==true||typeof confirmed.text!=='string')
    throw new Error('EDIT_BUFFER_CHANGED');
   const target=confirmed.text,previous=doc.getText();
   if(target===previous)return null;
   const range=new vscode.Range(doc.positionAt(0),doc.positionAt(previous.length));
   const applied=await editor.edit(builder=>builder.replace(range,target),{undoStopBefore:true,undoStopAfter:true});
   if(!applied)throw new Error('EDIT_BUFFER_CHANGED');
   return {status:'restored',revision:plan.revision};
  }finally{
   busy=false;
   for(const listener of listeners)listener.dispose();
  }
 }
 async function inspect(id){
  check();if(busy||service.running)throw new Error('EDIT_RUNNING');
  if(!id){const selected=await vscode.window.showQuickPick((await service.list()).map(s=>({label:s.receipt?`v${s.receipt.revision} · ${s.receipt.source_ref.relative_path}`:`Из модуля · ${s.source_ref.relative_path}`,description:s.created_at,detail:s.id,id:s.id})),{title:'Редактирование: продолжить или получить результат'});if(!selected)return null;id=selected.id;}
  const result=await show(await service.inspect(id));
  if(result.status!=='editing')await openFile(result);
  return result;
 }
 for(const [name,fn]of [['rentgen.editSource',start],['rentgen.editDraft',open],['rentgen.saveDraftEdit',save],['rentgen.restoreEditBuffer',restore],['rentgen.editResult',inspect]])context.subscriptions.push(vscode.commands.registerCommand(name,async(...args)=>{
  try{return await fn(...args);}catch(error){void vscode.window.showErrorMessage('Рентген: '+(fn===restore?restoreError(error):error.message));throw error;}
 }));
 context.subscriptions.push(service);return Object.freeze({sessions:()=>service.list(),choosingRestore:()=>choosingRestore});
}
module.exports={createEditUI};
