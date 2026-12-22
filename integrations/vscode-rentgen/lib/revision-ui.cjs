'use strict';
// Bind only minted view URIs or the editor's own edit journal. The trusted
// Rust module compares receipts. This command never launches a backend.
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
  const scope = result.receipt_binding === 'matched' ? 'ID входа модуля совпал с квитанцией сборки.' :
    result.receipt_binding === 'legacy' ? 'Старая квитанция не содержит ID входа модуля.' : '';
  return [saved,descriptor,owner,identity,input,editor[result.editor],scope,build[result.build]+artifact,applied[result.database],
    ...result.reasons.map(reason => reasons[reason]),'Текущее состояние базы и исполнение в 1С не проверялись.']
    .filter(Boolean).join('\n');
}

// VS Code can remove a BOM and normalize line endings for display. Build
// identity always uses the hash over exact bytes verified by Core.
function sameDisplay(text, document) {
  const visible = s => s.replace(/\r\n?/g,'\n');
  const actual = visible(document.getText()), expected = visible(text);
  return actual === expected || (expected.startsWith('\ufeff') && actual === expected.slice(1));
}

async function readModule(config, client, ref, check, selected) {
  let row;
  if (config.semantic?.module_source) {
    row = await client.moduleSource(ref, selected);
    check();
  } else {
    const source = selected === undefined ? {ref,text:await client.source(ref)} :
      await client.sourceAtSnapshot(ref,selected);
    check();
    if (!config.semantic?.module_identity) return source;
    let snapshot_input_id;
    const identity = await client.moduleIdentity(source.ref,id=>{snapshot_input_id=id;});
    check();
    row = {...source,identity,snapshot_input_id};
  }
  if (!row?.identity) throw new Error('SOURCE_REF_MISMATCH');
  return row;
}

function createRevisionUI(vscode, context, {config, views, edit, client, rustIndex}) {
  async function inspect() {
    if (!vscode.workspace.isTrusted) throw new Error('TRUST_REQUIRED');
    if (!rustIndex?.compareRevision) throw new Error('WORKBENCH_RUNTIME_REQUIRED');
    const doc = vscode.window.activeTextEditor?.document;
    if (!doc || !['file','rentgen-view'].includes(doc.uri.scheme)) throw new Error('UNKNOWN_EDIT_DOCUMENT');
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
    const source = await readModule(config,client,ref,check);
    check();
    let saved = source.text;
    const selection = {source_ref:ref,expected_database_id:config.workbench_database_id};
    if (source.identity) selection.identity = source.identity;
    if (source.snapshot_input_id) selection.snapshot_input_id = source.snapshot_input_id;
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
    if (bound.working) {
      const latest = await edit.revision(doc.uri.fsPath);
      check();
      if (!isDeepStrictEqual(latest,bound)) throw new Error('EDIT_BUFFER_CHANGED');
      if (!isDirty && !sameDisplay(bound.text, doc)) throw new Error('EDIT_BUFFER_CHANGED');
      selection.working = {...bound.working,dirty:isDirty};
    } else if (isDirty || !sameDisplay(saved,doc)) throw new Error('EDIT_BUFFER_CHANGED');
    check();
    return rustIndex.compareRevision(selection);
  }
  context.subscriptions.push(vscode.commands.registerCommand('rentgen.inspectRevision', async () => {
    try {
      const result = await inspect();
      void vscode.window.showInformationMessage('Версия, сборка и база', {modal:true,detail:detail(result)});
      return result;
    } catch (error) {
      const message = ({UNKNOWN_EDIT_DOCUMENT:'Откройте исходник снимка, версию черновика или его рабочую копию.',
        EDIT_BUFFER_CHANGED:'Документ изменился во время сверки. Повторите команду.',
        SEMANTIC_INVALID_SOURCE:'Не удалось однозначно связать модуль с описанием в снимке.',
        SEMANTIC_MODULE_UNAVAILABLE:'Для сверки описаний нужен совместимый модуль Core.',
        SOURCE_REF_MISMATCH:'Ссылка на исходник или описание не соответствует выбранной версии.',
        WORKBENCH_BINDING_MISMATCH:'Квитанция не соответствует своим входным данным.',
        WORKBENCH_RUNTIME_OUTDATED:'Обновите модуль WASM для сверки сборки с конкретной ревизией черновика.',
        WORKBENCH_STATE_INVALID:'Проверьте формат данных и квитанций рабочего места.'})[error.message];
      void vscode.window.showErrorMessage(message || 'Не удалось проверить версии рабочего места.');
      throw error;
    }
  }));
  return inspect;
}
module.exports = {createRevisionUI,sameDisplay,readModule};
