'use strict';
// The only inputs are a minted, saved draft and the same location in the
// current retained head. The pinned Rust engine owns all block decisions.
const {randomUUID} = require('node:crypto');
const {isDeepStrictEqual} = require('node:util');
const {sourceRef,draftText} = require('./core.cjs');
const {sameDisplay,readModule} = require('./revision-ui.cjs');
const {gitMessages} = require('./git-base.cjs');
const {registerView} = require('./view-revocation.cjs');
const scheme = 'rentgen-bsl-update';
const messages = {
  ...gitMessages,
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
  BSL_UPDATE_DECISION:'Укажите по одному решению для каждого конфликта в порядке исходного плана.',
  BSL_UPDATE_STALE_DECISION:'Сравнение изменилось. Откройте конфликт заново, прежний выбор не применён.',
  BSL_UPDATE_NO_CONFLICT:'Конфликтов нет. Используйте команду сравнения черновика BSL.',
};

// The engine reports ordered, one-based, half-open body ranges. Walk each
// document once for display. No whole-file line array, no snippets in plans.
function pickerText(text) {
  let start=0, line=1;
  return ([from,to],prefix) => {
    const wanted=from+prefix;
    if (!Number.isSafeInteger(prefix) || prefix<0 || wanted>to || wanted<line)
      throw new Error('INVALID_WORKBENCH_REPLY');
    if (wanted===to) return 'Конец тела';
    while (line<wanted) {
      const end=text.indexOf('\n',start);
      if (end<0) throw new Error('INVALID_WORKBENCH_REPLY');
      start=end+1;
      line++;
    }
    const end=text.indexOf('\n',start);
    if (end<0) throw new Error('INVALID_WORKBENCH_REPLY');
    const raw=text.slice(start,end).replace(/\r$/,'').trimStart();
    // QuickPick detail can render codicons. Keep source a single plain line.
    const chars=Array.from(raw.slice(0,192));
    const short=chars.slice(0,88).join('').replace(/\$\(/g,'＄(').replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu,'�');
    return 'Стр. '+line+' · '+(short || 'Пустая строка')+(chars.length>88?'…':'');
  };
}

function createBslUpdate(vscode, context, {config,views,client,rustIndex,gitBase}) {
  if (!config.semantic?.module_identity || !rustIndex?.previewBslUpdate) return false;
  let active = false, disposed = false, pending, picker;
  const checkTrust = () => {
    if (disposed || !vscode.workspace.isTrusted) throw new Error('TRUST_REQUIRED');
  };
  function invalidate() {
    pending=undefined;
    picker?.cancel();
  }
  context.subscriptions.push({dispose() { disposed=true; invalidate(); }});
  const readGeneration=registerView(vscode,context,{
    scheme,client,rustIndex,onRefusal:invalidate,
    read(uri,publish) {
      checkTrust();
      const item=pending;
      if (!item || uri.scheme!==scheme || item.uri.authority!==uri.authority ||
          item.uri.path!==uri.path || uri.query || uri.fragment) throw new Error('UNKNOWN_VIEW_HANDLE');
      item.check();
      pending=undefined;
      return publish(item.text);
    },
  });

  async function read(doc,check,resolution,forPicker=false) {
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
    const operation=resolution===undefined?rustIndex.previewBslUpdate:rustIndex.resolveBslUpdate;
    const {plan,candidate,module_inputs,common_prefix_lines}=operation({base:first.identity,upstream:next.identity,head,draft,
      source_ref:ref,upstream_ref:next.ref,proposal_content_id},first.text,current,next.text,resolution);
    for (const [row,side] of [[first,'base'],[next,'upstream']]) {
      if (row.snapshot_input_id===undefined) continue;
      if (!module_inputs) throw new Error('WORKBENCH_RUNTIME_OUTDATED');
      if (module_inputs[side]!==row.snapshot_input_id) throw new Error('BSL_UPDATE_MISMATCH');
    }
    const latest=await client.head(); check();
    if (!isDeepStrictEqual(head,latest)) throw new Error('BSL_UPDATE_HEAD');
    if (forPicker && plan.status==='conflict') {
      if (!Array.isArray(common_prefix_lines) || common_prefix_lines.length!==plan.conflicts.length)
        throw new Error('INVALID_WORKBENCH_REPLY');
      const a=pickerText(current), b=pickerText(next.text);
      const hints=plan.conflicts.map((row,i)=>({
        current:a(row.current.lines,common_prefix_lines[i]),upstream:b(row.upstream.lines,common_prefix_lines[i])}));
      return {plan,hints,ref,head};
    }
    return {plan,text:plan.status==='conflict'?next.text:candidate,ref,revision,head};
  }

  async function choose({plan,hints},check) {
    if (plan.status!=='conflict') throw new Error('BSL_UPDATE_NO_CONFLICT');
    const choices=[];
    for (const [index,row] of plan.conflicts.entries()) {
      const option=(side,label)=>({side,label,description:hints[index][side],
        detail:'Строк в теле — '+(row[side].lines[1]-row[side].lines[0])+' · SHA-256 '+row[side].sha256});
      const items=[{label:'Отменить разбор без результата'},
        option('current','Оставить тело из черновика v'+plan.inputs.draft.revision),
        option('upstream','Взять тело из снимка '+plan.inputs.upstream.snapshot.slice(0,12))];
      // Conflict hints contain source lines. Withdraw our own prompt too.
      let selected;
      picker=new vscode.CancellationTokenSource();
      try {
        selected=await vscode.window.showQuickPick(items,{
          title:row.name+' · конфликт '+(index+1)+' из '+plan.conflicts.length,
          placeHolder:'Показано первое отличие. Выберите тело целиком для просмотра без записи.',
          ignoreFocusOut:true},picker.token);
      } finally { picker.dispose(); picker=undefined; }
      check();
      if (!selected || selected===items[0]) return null;
      if (selected!==items[1] && selected!==items[2]) throw new Error('BSL_UPDATE_DECISION');
      choices.push({index,side:selected.side});
    }
    return {schema:1,conflict_plan_id:plan.plan_id,choices};
  }

  async function compare(resolving,supplied,git) {
    checkTrust();
    const doc=vscode.window.activeTextEditor?.document;
    if (doc?.uri.scheme!=='rentgen-view' || doc.isDirty) throw new Error('BSL_UPDATE_DRAFT');
    const version=doc.version, generation=views.contextVersion(), access=readGeneration();
    const checkAccess=() => {
      checkTrust();
      if (access!==readGeneration()) throw new Error('PROJECT_ACCESS_UNAVAILABLE');
    };
    const check=() => {
      checkAccess();
      if (doc.isClosed || doc.version!==version || doc.isDirty ||
          vscode.window.activeTextEditor?.document!==doc || views.contextVersion()!==generation)
        throw new Error('EDIT_BUFFER_CHANGED');
    };
    let resolution, pins, evidence;
    if (resolving && supplied!==undefined) resolution=structuredClone(supplied);
    if (git) {
      pins=await gitBase.select(git.pins,check,true);
      check();
      if (!pins) return undefined;
    }
    if (resolving && supplied===undefined) {
      const prompt=await read(doc,check,undefined,true);
      check();
      if (git && prompt.plan.status==='conflict') {
        const prior=await gitBase.probe(prompt.ref.snapshot,prompt.head,pins,check,prompt.plan);
        check();
        evidence=prior.correlation.evidence_id;
      }
      resolution=await choose(prompt,check);
      if (!resolution) return undefined;
    }
    // After a manual choice read all three versions again. The plan ID
    // binds the choices to the first complete conflict observation.
    const {plan,text,ref,revision,head}=await read(doc,check,resolution);
    check();
    const proof=git ? await gitBase.probe(ref.snapshot,head,pins,check,plan) : null;
    check();
    if (evidence && proof.correlation.evidence_id!==evidence) throw new Error('GIT_BASE_MISMATCH');
    const conflict=plan.status==='conflict';
    const label=conflict?'Текущий снимок':'Предпросмотр';
    const uri=vscode.Uri.from({scheme,authority:randomUUID(),path:'/'+label+'.bsl'});
    // One synchronous delivery. The command never returns a source payload,
    // and the host cannot reload these bytes under the old URI.
    pending={uri,text,check};
    const right=await vscode.workspace.openTextDocument(uri);
    check();
    if (pending || right.isClosed || right.isDirty || !sameDisplay(text,right)) throw new Error('EDIT_BUFFER_CHANGED');
    const title='Черновик v'+revision+' ↔ '+label+' · '+ref.snapshot.snapshot_id.slice(0,10)+' → '+head.snapshot.snapshot_id.slice(0,10)+
      (proof?' · Git '+(pins.draft_commit ? pins.draft_commit.slice(0,12)+' ← ' : '')+
        pins.base_commit.slice(0,12)+' → '+pins.tip_commit.slice(0,12):'');
    await vscode.commands.executeCommand('vscode.diff',doc.uri,uri,title,{preview:false});
    checkAccess();
    if (conflict) {
      const names=plan.conflicts.slice(0,4).map(row=>row.name+' (стр. '+row.current.lines[0]+')').join(', ');
      void vscode.window.showWarningMessage('Конфликтов в блоках BSL — '+plan.conflicts.length+'. '+names+
        '. Открыты версии черновика и снимка. Результат не собран.'+
        (rustIndex.resolveBslUpdate?' На вкладке черновика выберите «Рентген: разобрать конфликты BSL'+
          (proof?' с проверкой истории Git':'')+'».':''));
    } else {
      void vscode.window.showInformationMessage('Предпросмотр BSL. Изменений к черновику — '+plan.expected_diff.current.length+
        ', к снимку — '+plan.expected_diff.upstream.length+'. Проверка на платформе и запись не выполнялись.');
    }
    if (proof) {
      void vscode.window.showInformationMessage(gitBase.summary(proof));
      return Object.freeze({plan,...proof});
    }
    return plan;
  }
  async function run(resolving,supplied,git) {
    if (active) throw new Error('BSL_UPDATE_BUSY');
    active=true;
    try { return await compare(resolving,supplied,git); }
    catch (error) {
      if (!disposed) void vscode.window.showErrorMessage(messages[error.message] || 'Не удалось сравнить версии модуля BSL.');
      throw error;
    } finally { pending=undefined; active=false; }
  }
  context.subscriptions.push(vscode.commands.registerCommand('rentgen.previewBslUpdate',()=>run(false)));
  if (gitBase) context.subscriptions.push(
    vscode.commands.registerCommand('rentgen.previewBslWithGit',pins=>run(false,undefined,{pins})));
  if (gitBase && rustIndex.resolveBslUpdate) context.subscriptions.push(
    vscode.commands.registerCommand('rentgen.resolveBslWithGit',(pins,decisions)=>run(true,decisions,{pins})));
  if (rustIndex.resolveBslUpdate) context.subscriptions.push(
    vscode.commands.registerCommand('rentgen.resolveBslUpdate',decisions=>run(true,decisions)));
  return true;
}
module.exports={createBslUpdate};
