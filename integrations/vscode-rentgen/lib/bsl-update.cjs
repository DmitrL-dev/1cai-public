'use strict';
// The only inputs are a minted, saved draft and the same location in the
// current retained head. The pinned Rust engine owns all block decisions.
const {randomUUID} = require('node:crypto');
const {isDeepStrictEqual} = require('node:util');
const {sourceRef,draftText} = require('./core.cjs');
const {sameDisplay,readModule} = require('./revision-ui.cjs');
const scheme = 'rentgen-bsl-update';
const messages = {
  BSL_UPDATE_DRAFT:'Откройте сохранённую версию черновика BSL только для чтения.',
  BSL_UPDATE_SAME:'Текущий снимок совпадает с исходным снимком черновика.',
  BSL_UPDATE_HEAD:'Во время сравнения сменился текущий снимок. Запустите сравнение заново.',
  BSL_UPDATE_LAYOUT:'Границы процедур или функций неоднозначны, изменены заголовки или код за пределами тел.',
  BSL_UPDATE_FORMAT:'Проверьте UTF-8, BOM и окончания строк модуля.',
  BSL_UPDATE_LIMIT:'Превышен предел размера модуля, числа блоков или изменений.',
  BSL_UPDATE_IDENTITY_CHANGED:'Описание объекта, владелец, путь или формат модуля изменились.',
  BSL_UPDATE_MISMATCH:'Версии исходника, снимка или черновика не согласованы.',
  WORKBENCH_RUNTIME_OUTDATED:'Обновите WASM для сверки идентификаторов входных модулей.',
  SEMANTIC_INVALID_SOURCE:'Не удалось однозначно подтвердить владельца модуля.',
  EDIT_BUFFER_CHANGED:'Документ или контекст изменился во время сравнения.',
  BSL_UPDATE_BUSY:'Сравнение уже выполняется.',
};

function createBslUpdate(vscode, context, {config,views,client,rustIndex}) {
  if (!config.semantic?.module_identity || !rustIndex?.previewBslUpdate) return false;
  let active = false, disposed = false, pending;
  const checkTrust = () => {
    if (disposed || !vscode.workspace.isTrusted) throw new Error('TRUST_REQUIRED');
  };
  context.subscriptions.push({dispose() { disposed=true; pending=undefined; }},
    vscode.workspace.registerTextDocumentContentProvider(scheme,{
      provideTextDocumentContent(uri) {
        checkTrust();
        const item=pending;
        if (!item || uri.scheme!==scheme || item.uri.authority!==uri.authority ||
            item.uri.path!==uri.path || uri.query || uri.fragment) throw new Error('UNKNOWN_VIEW_HANDLE');
        item.check();
        pending=undefined;
        return item.text;
      },
    }));

  async function compare() {
    checkTrust();
    const doc=vscode.window.activeTextEditor?.document;
    if (doc?.uri.scheme!=='rentgen-view' || doc.isDirty) throw new Error('BSL_UPDATE_DRAFT');
    const version=doc.version, generation=views.contextVersion();
    const check=() => {
      checkTrust();
      if (doc.isClosed || doc.version!==version || doc.isDirty ||
          vscode.window.activeTextEditor?.document!==doc || views.contextVersion()!==generation)
        throw new Error('EDIT_BUFFER_CHANGED');
    };
    const {receipt,ref:original}=views.revisionBinding(doc.uri);
    if (!receipt) throw new Error('BSL_UPDATE_DRAFT');
    const ref=sourceRef(original,config.project_id);
    const head=await client.head(); check();
    if (!head.snapshot) throw new Error('SNAPSHOT_REQUIRED');
    if (head.snapshot.snapshot_id===ref.snapshot.snapshot_id) throw new Error('BSL_UPDATE_SAME');
    const first=await readModule(config,client,ref,check); check();
    const next=await readModule(config,client,ref,check,head.snapshot); check();
    const {draft_id,revision,operation_id,proposal_content_id}=receipt;
    const saved=await client.proposal(draft_id,revision); check();
    if (!isDeepStrictEqual(receipt,saved.receipt) || !isDeepStrictEqual(sourceRef(receipt.source_ref,config.project_id),ref))
      throw new Error('DRAFT_REVISION_MISMATCH');
    const current=draftText(saved,config.project_id,draft_id,revision);
    if (!sameDisplay(current,doc)) throw new Error('EDIT_BUFFER_CHANGED');
    const draft={draft_id,revision,operation_id,sha256:saved.proposal.replacement.raw_sha256};
    const {plan,candidate,module_inputs}=rustIndex.previewBslUpdate({base:first.identity,upstream:next.identity,head,draft,
      source_ref:ref,upstream_ref:next.ref,proposal_content_id},first.text,current,next.text);
    for (const [row,side] of [[first,'base'],[next,'upstream']]) {
      if (row.snapshot_input_id===undefined) continue;
      if (!module_inputs) throw new Error('WORKBENCH_RUNTIME_OUTDATED');
      if (module_inputs[side]!==row.snapshot_input_id) throw new Error('BSL_UPDATE_MISMATCH');
    }
    const latest=await client.head(); check();
    if (!isDeepStrictEqual(head,latest)) throw new Error('BSL_UPDATE_HEAD');
    const conflict=plan.status==='conflict';
    const label=conflict?'Текущий снимок':'Предпросмотр';
    const uri=vscode.Uri.from({scheme,authority:randomUUID(),path:'/'+label+'.bsl'});
    const text=conflict?next.text:candidate;
    // One synchronous delivery. The command never returns a source payload,
    // and the host cannot reload these bytes under the old URI.
    pending={uri,text,check};
    const right=await vscode.workspace.openTextDocument(uri);
    check();
    if (pending || right.isClosed || right.isDirty || !sameDisplay(text,right)) throw new Error('EDIT_BUFFER_CHANGED');
    const title='Черновик v'+revision+' ↔ '+label+' · '+ref.snapshot.snapshot_id.slice(0,10)+' → '+head.snapshot.snapshot_id.slice(0,10);
    await vscode.commands.executeCommand('vscode.diff',doc.uri,uri,title,{preview:false});
    checkTrust();
    if (conflict) {
      const names=plan.conflicts.slice(0,4).map(row=>row.name+' (стр. '+row.current.lines[0]+')').join(', ');
      void vscode.window.showWarningMessage('Конфликтов в блоках BSL — '+plan.conflicts.length+'. '+names+
        '. Открыты версии черновика и снимка. Результат не собран.');
    } else {
      void vscode.window.showInformationMessage('Предпросмотр BSL. Изменений к черновику — '+plan.expected_diff.current.length+
        ', к снимку — '+plan.expected_diff.upstream.length+'. Проверка в 1С и запись не выполнялись.');
    }
    return plan;
  }
  context.subscriptions.push(vscode.commands.registerCommand('rentgen.previewBslUpdate',async()=>{
    if (active) throw new Error('BSL_UPDATE_BUSY');
    active=true;
    try { return await compare(); }
    catch (error) {
      if (!disposed) void vscode.window.showErrorMessage(messages[error.message] || 'Не удалось сравнить версии модуля BSL.');
      throw error;
    } finally { pending=undefined; active=false; }
  }));
  return true;
}
module.exports={createBslUpdate};
