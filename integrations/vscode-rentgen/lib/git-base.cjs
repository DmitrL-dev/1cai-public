'use strict';
// Git and repository paths come exclusively from the local profile. Every
// request asks Core for fresh evidence and correlates it in the pinned WASM.
const {isDeepStrictEqual} = require('node:util');
const {gitCommits} = require('./core.cjs');
const gitMessages = {
  GIT_BASE_INVALID:'Укажите разные полные хеши коммитов Git одного формата в нижнем регистре.',
  GIT_MERGE_BASE_MISMATCH:'У коммитов черновика и текущего снимка нет единственного лучшего общего предка с указанным хешем.',
  GIT_BASE_SAME:'Выберите сохранённый исходный снимок, отличный от текущего.',
  GIT_BASE_BUSY:'Проверка истории Git уже идёт.',
  GIT_BASE_MISMATCH:'Ответ Core не совпадает с выбранными коммитами, снимками или версией проекта.',
  GIT_HISTORY_REWRITE:'Выбранный исходный коммит не является предком текущего.',
  GIT_HEAD_CHANGED:'Текущий коммит Git не совпадает с указанным. Проверьте HEAD.',
  GIT_TREE_MISMATCH:'Проверьте пути, слои и содержимое снимков. При сверке трёх коммитов допускается только одна замена из черновика.',
  GIT_BASE_HISTORY_UNAVAILABLE:'Для сверки нужна полная локальная история обычного рабочего дерева Git.',
  GIT_EXECUTABLE_MISMATCH:'Файл Git отличается от закреплённой версии в профиле.',
  HEAD_CONFLICT:'Текущий снимок или контекст изменился во время проверки. Повторите проверку.',
};

function createGitBase(vscode, context, {config,client,views,rustIndex}) {
  const git=config.semantic?.git_base;
  if (!git || !rustIndex?.correlateGitBase) return null;
  let disposed=false, active=false;
  const trust=()=>{
    if (disposed || !vscode.workspace.isTrusted) throw new Error('TRUST_REQUIRED');
  };
  async function select(supplied, check, allowDraft=false) {
    trust(); check();
    if (supplied!==undefined) return gitCommits(supplied,allowDraft);
    const ask=prompt=>vscode.window.showInputBox({title:'Рентген · сверка снимков с Git',
      prompt,placeHolder:'Полный хеш коммита, 40 или 64 символа',ignoreFocusOut:true});
    const base_commit=await ask('Коммит исходного снимка');
    trust(); check();
    if (base_commit===undefined) return null;
    const tip_commit=await ask('Коммит текущего снимка (HEAD)');
    trust(); check();
    if (tip_commit===undefined) return null;
    if (allowDraft) {
      const draft_commit=await ask('Коммит сохранённого черновика. Оставьте пустым для проверки только двух снимков.');
      trust(); check();
      if (draft_commit===undefined) return null;
      if (draft_commit!=='') return gitCommits({base_commit,tip_commit,draft_commit},true);
    }
    return gitCommits({base_commit,tip_commit});
  }
  async function probe(base,head,pins,check,plan) {
    trust(); check();
    if (!base || !head.snapshot || base.snapshot_id===head.snapshot.snapshot_id) throw new Error('GIT_BASE_SAME');
    const git_base=await client.gitBase(base,head.snapshot,pins,pins.draft_commit ? plan?.inputs?.draft : undefined);
    trust(); check();
    const correlation=rustIndex.correlateGitBase({project_id:config.project_id,base_snapshot:base.snapshot_id,
      snapshot:head.snapshot.snapshot_id,git_sha256:git.sha256,head,...pins,plan_id:plan?.plan_id},git_base,plan);
    const latest=await client.head();
    trust(); check();
    if (!isDeepStrictEqual(head,latest)) throw new Error('HEAD_CONFLICT');
    return Object.freeze({git_base,correlation:Object.freeze(correlation)});
  }
  function summary({git_base:{base,current,upstream}}) {
    const counts=row=>row.files+' файлов сверено, '+row.git_metadata_files+' файлов Git пропущено, '+
      (row.tree_entries_outside_layers+row.tree_entries_outside_snapshot)+' записей вне выборки';
    if (current) return 'Общий предок '+base.commit.slice(0,12)+' · черновик v'+current.draft.revision+
      ' в '+current.commit.slice(0,12)+' · входящая версия '+upstream.commit.slice(0,12)+
      '. Сверены все отслеживаемые файлы. Поставщик и запуск в 1С не проверялись.';
    return 'Git подтверждает предка '+base.commit.slice(0,12)+' ('+counts(base)+') → '+
      upstream.commit.slice(0,12)+' ('+counts(upstream)+'). Поставщик и запуск в 1С не проверялись.';
  }
  async function verify(supplied) {
    if (active) throw new Error('GIT_BASE_BUSY');
    active=true;
    try {
      trust();
      const generation=views.contextVersion(), base=views.selectedSnapshot();
      if (!base) throw new Error('GIT_BASE_SAME');
      const check=()=>{
        trust();
        if (views.contextVersion()!==generation) throw new Error('HEAD_CONFLICT');
      };
      const pins=await select(supplied,check);
      check();
      if (!pins) return undefined;
      const head=await client.head();
      const result=await probe(base,head,pins,check);
      check();
      void vscode.window.showInformationMessage(summary(result));
      return result;
    } catch (error) {
      if (!disposed) void vscode.window.showErrorMessage(gitMessages[error.message] || 'Не удалось проверить снимки по истории Git.');
      throw error;
    } finally { active=false; }
  }
  context.subscriptions.push({dispose(){disposed=true;}},
    vscode.commands.registerCommand('rentgen.verifyGitBase',verify));
  return Object.freeze({select,probe,summary});
}
module.exports={createGitBase,gitMessages};
