'use strict';
// Bind only minted view URIs or the editor's own edit journal. The trusted
// Rust module compares receipts and saved inputs. No build or apply command.
const {isDeepStrictEqual} = require('node:util');
const {sourceRef, draftText} = require('./core.cjs');

const editor = {read_only:'Версия только для чтения', clean:'Рабочая копия совпадает с сохранённой версией',
  dirty:'В редакторе есть несохранённый текст', modified:'Рабочая копия отличается от сохранённой версии'};
const build = {unobserved:'Квитанции сборки нет', stale:'Сборка относится к другой версии или объекту',
  passed:'Проверка сборки пройдена', failed:'Проверка сборки завершилась ошибкой', not_run:'Сборку не проверяли'};
const applied = {unobserved:'Квитанции применения нет', stale:'Применение этой версии не подтверждено',
  receipt_matched:'Квитанция применения согласована с сохранённой версией'};
const reasons = {save_outcome_unknown:'Исход последнего сохранения неизвестен. Получите результат операции.',
  database_not_selected:'Целевая база не указана в профиле.', database_identity_differs:'Квитанция относится к другой базе.',
  readback_unconfirmed:'Нет подтверждения контрольного чтения.', running_revision_unconfirmed:'Исполняемая версия отличается.',
  applied_artifact_differs:'Применён другой артефакт.', applied_revision_differs:'Подтверждена другая версия исходника.',
  build_identity_differs:'Идентификатор объекта сборки отличается.',build_revision_differs:'Сборка использовала другие байты.',
  source_identity_differs:'Квитанции профиля относятся к другому объекту или снимку.',
  descriptor_identity_differs:'UUID или формат объекта в описании снимка отличается от профиля.',
  draft_binding_missing:'Квитанция не указывает ревизию и операцию сохранения черновика.',
  module_input_unverified:'Для сверки входа сборки нужны описание модуля и точные данные сохранённой версии.',
  module_input_differs:'Сборка относится к другому входу модуля, описанию или ревизии.',
  build_inputs_differ:'Набор исходников в квитанции сборки отличается от выбранной версии.',
  build_inputs_unverified:'Для сверки всего набора исходников откройте версию с текущим модулем Core.',
  build_check_not_passed:'Успешная проверка сборки не подтверждена.',
  source_revision_differs:'Сохранённый текст отличается от входа в профиле.'};

function detail(result) {
  const origin = result.origin === 'draft' ? 'Черновик v'+result.revision : 'Исходник снимка';
  const identity = result.object_uuid ? 'Объект из профиля · '+result.source_format+' · '+result.object_uuid : '';
  const observed = result.identity;
  const descriptor = observed ? 'Описание в снимке · '+observed.object.path+' · UUID '+observed.object.uuid : '';
  const owner = observed?.owner ? 'Владелец · '+observed.owner.path+' · UUID '+observed.owner.uuid : '';
  const saved = origin+' · SHA-256 '+result.saved_sha256;
  const artifact = result.backend ? ' · '+result.backend+' · '+result.artifact_id : '';
  const input = result.module_input_id ? 'Вход модуля · '+result.module_input_id : '';
  const set = result.source_set;
  const total = set ? 'Сохранённый набор исходников · слоёв '+set.layers+' · файлов '+set.files+
    '\nВходы сборки · '+result.build_inputs_id : '';
  const coverage = result.build_inputs_binding === 'matched' ? 'Набор исходников совпал с квитанцией.' :
    result.build_inputs_binding === 'not_recorded' ? 'Квитанция не охватывает остальные файлы снимка.' : '';
  const scope = result.receipt_binding === 'matched' ? 'ID входа модуля совпал с квитанцией сборки.' :
    result.receipt_binding === 'legacy' ? 'Старая квитанция не содержит ID входа модуля.' : '';
  return [saved,descriptor,owner,identity,input,total,editor[result.editor],scope,coverage,build[result.build]+artifact,applied[result.database],
    ...result.reasons.map(reason => reasons[reason]),'Текущее состояние базы и исполнение на платформе не проверялись.']
    .filter(Boolean).join('\n');
}

// VS Code can remove a BOM and normalize line endings for display. Build
// identity always uses the hash over exact bytes verified by Core.
function sameDisplay(text, document) {
  const visible = s => s.replace(/\r\n?/g,'\n');
  const actual = visible(document.getText()), expected = visible(text);
  return actual === expected || (expected.startsWith('\ufeff') && actual === expected.slice(1));
}

async function readModule(config, client, ref, check, selected, options) {
  let row;
  if (config.semantic?.module_source) {
    row = await client.moduleSource(ref, selected, options);
    check();
  } else {
    const source = selected === undefined ? {ref,text:await client.source(ref)} :
      await client.sourceAtSnapshot(ref,selected);
    check();
    if (!config.semantic?.module_identity) return source;
    let snapshot_input_id, source_set, verification;
    const identity = await client.moduleIdentity(source.ref,(id,set,proof)=>{
      snapshot_input_id=id; source_set=set; verification=proof;
    },options);
    check();
    row = {...source,identity,snapshot_input_id,source_set,...(verification?{verification}:{})};
  }
  if (!row?.identity) throw new Error('SOURCE_REF_MISMATCH');
  return row;
}

function inputsDetail(result) {
  const selected=result.origin==='draft' ? 'Черновик v'+result.revision : 'Сохранённый модуль';
  return [selected+' · '+result.selected_snapshot, 'Текущий снимок · '+result.head.snapshot.snapshot_id,
    editor[result.editor], result.save_unresolved && reasons.save_outcome_unknown,
    result.module_matches?'Байты модуля совпадают.':'Байты модуля отличаются.',
    !result.object_matches && 'Изменился UUID объекта или владельца.',
    result.descriptors_match?'Описания совпадают.':'Описания или формат отличаются.',
    (result.other_files_match?'Остальные файлы совпадают':'Остальные файлы отличаются')+
      ' · всего файлов '+result.selected_files+' → '+result.head_files,
    'Выбранные входы · '+result.selected_inputs_id,'Входы текущего снимка · '+result.head_inputs_id,
    'Сверены только сохранённые исходники Core. Буфер редактора, сборка и база в сравнение не входят.']
    .filter(Boolean).join('\n');
}

function verificationDetail(result) {
  const read=result.verification;
  return ['Снимок · '+result.selected_snapshot,
    'Проверено файлов · '+read.files+' · байт '+read.bytes,
    result.origin==='draft' && 'Сохранённый черновик v'+result.revision+' заменяет модуль в проверенном наборе.',
    'Байт с учётом сохранённой версии · '+result.saved_bytes,
    editor[result.editor],result.save_unresolved && reasons.save_outcome_unknown,
    'Сохранённый модуль · SHA-256 '+result.saved_sha256,'Входы сборки · '+result.build_inputs_id,
    'Проверены сохранённые данные Core. Буфер редактора, запуск сборки и состояние базы в проверку не входят.']
    .filter(Boolean).join('\n');
}

function breakpointDetail(result) {
  const why={session_changed:'Сменился сеанс',connection_changed:'Изменилось подключение',
    process_changed:'Сменился процесс',database_changed:'Выбрана другая база',
    revision_changed:'Изменилась версия или состав исходников',
    receipts_unconfirmed:'Версия, сборка или применение не подтверждены',
    deployment_changed:'Сменился артефакт или операция применения',
    execution_changed:'Ответ другого запуска',source_mapping_changed:'Ответ для другого модуля или текста',
    invalidated:'Отладчик снял привязку',no_executable_code:'Нет исполняемого кода',
    unsupported:'Операция не поддерживается',source_unavailable:'Исходник недоступен',
    adapter_refused:'Отладчик отказал'};
  const where=p=>'стр. '+p.line+', поз. '+p.column;
  const states={pending:'Нет подтверждения',bound:'Привязана',rejected:'Отклонена',stale:'Устарела'};
  const rows=result.points.map(p=>where(p.requested)+' · '+states[p.state]+
    (p.resolved?' → '+where(p.resolved):'')+(!result.mismatch && p.reason?' · '+why[p.reason]:''));
  return ['Сохранённый сеанс · '+result.observed_target.session_id,
    'Процесс · '+result.observed_target.process_instance_id,
    'Подключение · '+result.observed_target.connection_id,
    result.mismatch && why[result.mismatch],...result.reasons.map(k=>reasons[k]),...rows,
    'Сверена запись отладчика. Текущее исполнение на платформе не проверялось.'].filter(Boolean).join('\n');
}

function createRevisionUI(vscode, context, {config, views, edit, client, rustIndex}) {
  async function inspect(mode, expected) {
    const restoring=mode==='discard', component=mode==='component'||restoring;
    if (restoring && !rustIndex?.discardPlan) throw new Error('WORKBENCH_RUNTIME_OUTDATED');
    const compare=mode==='compare', debug=mode==='breakpoints', verify=mode==='verify'||debug;
    if (!vscode.workspace.isTrusted) throw new Error('TRUST_REQUIRED');
    if (!rustIndex?.compareRevision) throw new Error('WORKBENCH_RUNTIME_REQUIRED');
    if (debug && (!config.workbench_debug || !rustIndex.compareBreakpoints))
      throw new Error('BREAKPOINT_REPLAY_UNAVAILABLE');
    if (compare && !rustIndex.compareRetainedInputs) throw new Error('WORKBENCH_RUNTIME_OUTDATED');
    if (verify && !rustIndex.verifyRetainedInputs) throw new Error('WORKBENCH_RUNTIME_OUTDATED');
    if (verify && !config.semantic?.module_identity) throw new Error('RETAINED_INPUTS_UNAVAILABLE');
    const doc = vscode.window.activeTextEditor?.document;
    if (!doc || !['file','rentgen-view'].includes(doc.uri.scheme)) throw new Error('UNKNOWN_EDIT_DOCUMENT');
    if (component && doc.uri.scheme!=='file') throw new Error('UNKNOWN_EDIT_DOCUMENT');
    const {version, isDirty} = doc, generation = views.contextVersion();
    function check() {
      if (!vscode.workspace.isTrusted) throw new Error('TRUST_REQUIRED');
      if (doc.isClosed || doc.version !== version || doc.isDirty !== isDirty ||
          vscode.window.activeTextEditor?.document !== doc || views.contextVersion() !== generation)
        throw new Error('EDIT_BUFFER_CHANGED');
    }
    const bound = doc.uri.scheme === 'file' ? await edit.revision(doc.uri.fsPath) : views.revisionBinding(doc.uri);
    check();
    const ref = sourceRef(bound.ref,config.project_id);
    // Navigation and buffer restoration authorize the source without requiring build
    // metadata or sending any editor buffer bytes to the Core process.
    const source = component ? {ref,text:await client.source(ref)} :
      await readModule(config,client,ref,check,undefined,verify?{verifyInputs:true}:undefined);
    check();
    if (verify && (!source.source_set || !source.verification)) throw new Error('RETAINED_INPUTS_UNAVAILABLE');
    let saved = source.text;
    const selection = {source_ref:ref,expected_database_id:config.workbench_database_id};
    if (source.identity) selection.identity = source.identity;
    if (source.snapshot_input_id) selection.snapshot_input_id = source.snapshot_input_id;
    if (source.source_set) selection.source_set = source.source_set;
    if (bound.receipt) {
      const {draft_id,revision,operation_id} = bound.receipt;
      const exact = await client.proposal(draft_id, revision);
      check();
      if (!isDeepStrictEqual(exact.receipt,bound.receipt) ||
          !isDeepStrictEqual(sourceRef(exact.receipt.source_ref,config.project_id),ref)) throw new Error('DRAFT_REVISION_MISMATCH');
      saved = draftText(exact,config.project_id,draft_id,revision);
      selection.proposal_content_id = exact.receipt.proposal_content_id;
      selection.draft = {draft_id,revision,operation_id,sha256:exact.proposal.replacement.raw_sha256};
    }
    let target;
    if (compare) {
      if (!source.source_set) throw new Error('RETAINED_INPUTS_UNAVAILABLE');
      const head=await client.head();
      check();
      if (!head.snapshot) throw new Error('SNAPSHOT_REQUIRED');
      const row=isDeepStrictEqual(head.snapshot,ref.snapshot)?source:
        await readModule(config,client,ref,check,head.snapshot);
      check();
      if (!row.source_set) throw new Error('RETAINED_INPUTS_UNAVAILABLE');
      target={head,source_ref:row.ref,identity:row.identity,snapshot_input_id:row.snapshot_input_id,source_set:row.source_set};
      const latest=await client.head();
      check();
      if (!isDeepStrictEqual(head,latest)) throw new Error('WORKBENCH_HEAD_CHANGED');
    }
    if (bound.working) {
      const latest = await edit.revision(doc.uri.fsPath);
      check();
      if (!isDeepStrictEqual(latest,bound)) throw new Error('EDIT_BUFFER_CHANGED');
      if (!isDirty && !sameDisplay(bound.text, doc)) throw new Error('EDIT_BUFFER_CHANGED');
      selection.working = {...bound.working,dirty:isDirty};
    } else if (isDirty || !sameDisplay(saved,doc)) throw new Error('EDIT_BUFFER_CHANGED');
    check();
    if (component) {
      if (!selection.working) throw new Error('UNKNOWN_EDIT_DOCUMENT');
      if (restoring) {
        if (selection.working.save_unresolved) throw new Error('EDIT_SAVE_UNRESOLVED');
        if (bound.text!==saved) throw new Error('EDIT_DISK_CHANGED');
        const {source_ref,working,draft,proposal_content_id}=selection;
        const eol=doc.eol===vscode.EndOfLine.LF?'LF':doc.eol===vscode.EndOfLine.CRLF?'CRLF':null;
        const plan=rustIndex.discardPlan({selection:{source_ref,working,draft,proposal_content_id},
          version,encoding:doc.encoding,eol,expected},saved);
        check();
        if (!plan.confirmed) return {plan};
        return {plan,text:plan.bom?saved.slice(1):saved};
      }
      return {source_ref:ref,working:selection.working,draft:selection.draft,
        proposal_content_id:selection.proposal_content_id};
    }
    if (debug) return rustIndex.compareBreakpoints(selection,source.verification,source.text,saved);
    if (verify) return rustIndex.verifyRetainedInputs(selection,source.verification,source.text,saved);
    return compare ? rustIndex.compareRetainedInputs(selection,target) : rustIndex.compareRevision(selection);
  }
  const revisionStatus=()=>inspect('status'), compareRetainedInputs=()=>inspect('compare');
  const verifyRetainedInputs=()=>inspect('verify');
  const compareBreakpoints=()=>inspect('breakpoints');
  function register(name,read,title,describe) {
    context.subscriptions.push(vscode.commands.registerCommand(name, async () => {
      try {
        const result = await read();
        void vscode.window.showInformationMessage(title, {modal:true,detail:describe(result)});
        return result;
      } catch (error) {
        const message = ({UNKNOWN_EDIT_DOCUMENT:'Откройте исходник снимка, версию черновика или его рабочую копию.',
          EDIT_BUFFER_CHANGED:'Документ изменился во время сверки. Повторите команду.',
          SEMANTIC_INVALID_SOURCE:'Не удалось однозначно связать модуль с описанием в снимке.',
          SOURCE_NOT_FOUND:'Модуль по этому пути отсутствует в одном из снимков.',
          PROJECT_FORBIDDEN:'Для сверки нужен доступ к проекту. Обновите рабочее место после возврата прав.',
          SEMANTIC_MODULE_UNAVAILABLE:'Для сверки описаний нужен совместимый модуль Core.',
          SOURCE_REF_MISMATCH:'Ссылка на исходник или описание не соответствует выбранной версии.',
          SNAPSHOT_REQUIRED:'В проекте нет текущего снимка.',
          RETAINED_INPUTS_UNAVAILABLE:'Для проверки нужны сведения о наборе исходников из совместимого модуля Core.',
          SNAPSHOT_CORRUPT:'Снимок не прошёл проверку целостности. Проверьте сохранённую версию в Core.',
          OPERATION_INTERRUPTED:'Проверка прервана. Результат не подтверждён.',
          WORKBENCH_HEAD_CHANGED:'Текущая версия проекта изменилась. Повторите сверку.',
          WORKBENCH_BINDING_MISMATCH:'Квитанция не соответствует своим входным данным.',
          WORKBENCH_RUNTIME_OUTDATED:'Для этой сверки обновите модуль WASM рабочего места.',
          BREAKPOINT_REPLAY_UNAVAILABLE:'В профиле нет записи сеанса для сверки точек останова.',
          WORKBENCH_STATE_INVALID:'Проверьте формат данных и квитанций рабочего места.'})[error.message];
        void vscode.window.showErrorMessage(message || 'Не удалось проверить версии рабочего места.');
        throw error;
      }
    }));
  }
  register('rentgen.inspectRevision',revisionStatus,'Версия, сборка и база',detail);
  register('rentgen.compareRetainedInputs',compareRetainedInputs,'Сравнение с текущим снимком',inputsDetail);
  register('rentgen.verifyRetainedInputs',verifyRetainedInputs,'Проверка сохранённых исходников',verificationDetail);
  register('rentgen.compareBreakpoints',compareBreakpoints,'Точки останова в записанном сеансе',breakpointDetail);
  return {revisionStatus,compareRetainedInputs,verifyRetainedInputs,compareBreakpoints,
    editRevision:()=>inspect('component'),discardPlan:expected=>inspect('discard',expected)};
}
module.exports = {createRevisionUI,sameDisplay,readModule};
