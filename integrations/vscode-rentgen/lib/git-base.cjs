'use strict';
// Git and repository paths come exclusively from the local profile. Every
// request asks Core for fresh evidence and correlates it in the pinned WASM.
const {isDeepStrictEqual} = require('node:util');
const {gitCommits,gitFilePins,gitModuleSelection} = require('./core.cjs');
const gitMessages = {
  GIT_BASE_INVALID:'Укажите разные полные хеши коммитов Git одного формата в нижнем регистре.',
  GIT_MERGE_BASE_MISMATCH:'У выбранных коммитов нет единственного лучшего общего предка с указанным хешем.',
  GIT_PLAN_CURSOR_INVALID:'План изменился. Откройте сравнение заново.',
  GIT_PLAN_SELECTION_MISMATCH:'Выбранного файла нет на этой странице плана. Откройте сравнение заново.',
  GIT_PLAN_RETURN_EMPTY:'Сначала откройте модуль или описание в сравнении трёх снимков Git.',
  GIT_MODULE_IDENTITY_UNAVAILABLE:'Не удалось однозначно связать модуль с описаниями объектов конфигурации в снимках.',
  GIT_LAYER_TARGET_UNAVAILABLE:'Не удалось подтвердить перенос в выбранный слой. Сверьте объект и владельца в плане Git.',
  GIT_DESCRIPTOR_LIMIT:'Превышен лимит проверки описания. Допускается до 32 разных путей модулей на три снимка. Проверьте отдельную форму или модуль.',
  GIT_PLAN_PATH_COLLISION:'В снимках пересекаются имена файлов или каталогов. Проверьте регистр и написание путей.',
  GIT_PLAN_LIMIT:'Список файлов трёх снимков превышает допустимый размер.',
  GIT_BASE_SAME:'Выберите сохранённый исходный снимок, отличный от текущего.',
  GIT_BASE_BUSY:'Проверка истории Git уже идёт.',
  GIT_BASE_MISMATCH:'Ответ Core не совпадает с выбранными коммитами, снимками или версией проекта.',
  GIT_HISTORY_REWRITE:'Выбранный исходный коммит не является предком текущего.',
  GIT_HEAD_CHANGED:'Текущий коммит Git не совпадает с указанным. Проверьте HEAD.',
  GIT_TREE_MISMATCH:'Проверьте пути, слои и содержимое снимков. Для черновика допускается одна замена. Для группы файлов выберите сравнение трёх снимков.',
  GIT_BASE_HISTORY_UNAVAILABLE:'Для сверки нужна полная локальная история обычного рабочего дерева Git.',
  GIT_EXECUTABLE_MISMATCH:'Файл Git отличается от закреплённой версии в профиле.',
  HEAD_CONFLICT:'Текущий снимок или контекст изменился во время проверки. Повторите проверку.',
};

function createGitBase(vscode, context, {config,client,views,rustIndex}) {
  const git=config.semantic?.git_base;
  if (!git || !rustIndex?.correlateGitBase) return null;
  let disposed=false, active=false, bookmark, returning;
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
      '. Сверены все отслеживаемые файлы. Поставщик и запуск на платформе не проверялись.';
    return 'Git подтверждает предка '+base.commit.slice(0,12)+' ('+counts(base)+') → '+
      upstream.commit.slice(0,12)+' ('+counts(upstream)+'). Поставщик и запуск на платформе не проверялись.';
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
  // The retained summary supplies labels. Only the subsequent Rust check
  // can confirm a module in a different layer of the same file plan.
  async function targetLayers(review,local,incoming,check) {
    const origin=review.base.identity.path.split('/')[0];
    const targets={};
    let offered=false;
    for (const [role,snapshot,title] of [['current',local,'Своя версия'],['upstream',incoming,'Входящая версия']]) {
      if (review[role]!==null) continue;
      const summary=await client.metadataSummary(snapshot);
      check();
      const items=[{label:origin,description:'Оставить исходный слой'}];
      for (const {layer_id} of summary.layers) {
        if (layer_id!==origin && /^[a-z][a-z0-9_-]{0,63}$/.test(layer_id)) items.push({label:layer_id});
      }
      if (items.length===1) continue;
      offered=true;
      const pick=await vscode.window.showQuickPick(items,{title:title+' · слой назначения',
        placeHolder:'Выберите слой для проверки по UUID. Только просмотр.'});
      check();
      if (!pick) return;
      if (!items.includes(pick)) throw new Error('GIT_PLAN_SELECTION_MISMATCH');
      if (pick!==items[0]) targets[role+'_layer']=pick.label;
    }
    if (!offered) throw new Error('GIT_LAYER_TARGET_UNAVAILABLE');
    return targets;
  }

  // showQuickPick cannot position the keyboard on an arbitrary checked row.
  async function pickAt(items,options,index) {
    const picker=vscode.window.createQuickPick();
    returning=picker;
    try {
      Object.assign(picker,options);
      picker.items=items;
      picker.activeItems=[items[index]];
      const result=new Promise(resolve=>{
        let active=picker.activeItems[0];
        picker.onDidChangeActive(rows=>{ if (rows.length) active=rows[0]; });
        picker.onDidAccept(()=>{
          const picked=picker.activeItems[0];
          if (picked) resolve({picked});
        });
        picker.onDidHide(()=>resolve({cancelled:true,index:items.indexOf(active)}));
      });
      picker.show();
      return await result;
    } finally {
      returning=undefined;
      picker.dispose();
    }
  }

  async function review(supplied, requested, resume=false) {
    if (active) throw new Error('GIT_BASE_BUSY');
    active=true;
    try {
      trust();
      const generation=views.contextVersion(), local=views.selectedSnapshot();
      if (!local) throw new Error('GIT_BASE_SAME');
      let returningTo;
      if (resume) {
        if (!bookmark) throw new Error('GIT_PLAN_RETURN_EMPTY');
        if (bookmark.generation!==generation) throw new Error('HEAD_CONFLICT');
        supplied=bookmark.pins;
        returningTo=bookmark.token;
      }
      const editor=resume && vscode.window.activeTextEditor;
      const version=editor?.document?.version;
      const check=()=>{
        trust();
        if (views.contextVersion()!==generation) throw new Error('HEAD_CONFLICT');
        if (editor && (vscode.window.activeTextEditor!==editor || editor.document.isClosed ||
            editor.document.version!==version)) throw new Error('HEAD_CONFLICT');
      };
      const head=await client.head();
      check();
      if (!head.snapshot) throw new Error('HEAD_CONFLICT');
      const interactive=resume || supplied===undefined;
      let module, cursor=resume ? bookmark.cursor : undefined;
      if (requested!==undefined) {
        if (interactive || !requested || typeof requested!=='object' || Array.isArray(requested))
          throw new Error('GIT_PLAN_SELECTION_MISMATCH');
        const {cursor:page,...choice}=requested;
        module=gitModuleSelection(choice);
        cursor=page;
      }
      if (interactive && !resume) {
        supplied={};
        for (const [key,prompt] of [
          ['base_snapshot','Идентификатор сохранённого снимка общего предка'],
          ['base_commit','Коммит общего предка'],
          ['current_commit','Коммит вашей версии · выбранный снимок '+local.snapshot_id.slice(0,12)],
          ['tip_commit','Входящий коммит HEAD · снимок '+head.snapshot.snapshot_id.slice(0,12)],
        ]) {
          const value=await vscode.window.showInputBox({title:'Рентген · три снимка Git',prompt,
            placeHolder:key==='base_snapshot'?'Идентификатор снимка, 64 символа':'Полный хеш коммита, 40 или 64 символа',
            ignoreFocusOut:true});
          check();
          if (value===undefined) return undefined;
          supplied[key]=value;
        }
      }
      const pins=gitFilePins(supplied);
      const {base_snapshot,base_commit,tip_commit,current_commit}=pins;
      const selection={project_id:config.project_id,base_snapshot,base_commit,tip_commit,
        snapshot:head.snapshot.snapshot_id,git_sha256:git.sha256,head};
      for (;;) {
        const observed=await client.gitFiles(local,head.snapshot,pins,cursor,module);
        check();
        const query={selection,current_commit,current_snapshot:local.snapshot_id,cursor,module};
        const navigation=(module || returningTo) && rustIndex.navigateGitFiles?.(query,observed,returningTo);
        if (returningTo && !navigation) throw new Error('GIT_PLAN_SELECTION_MISMATCH');
        const correlation=navigation ? navigation.correlation : rustIndex.correlateGitFiles(query,observed);
        const latest=await client.head();
        check();
        if (!isDeepStrictEqual(head,latest)) throw new Error('HEAD_CONFLICT');
        if (module) {
          if (!correlation.module_review || !correlation.module_display) throw new Error('GIT_BASE_MISMATCH');
          // No editor, source buffer, report, path or Git output survives the command.
          if (navigation) bookmark={generation,pins,cursor,token:navigation.token};
          if (!interactive) return Object.freeze({git_base:observed.git_base,correlation});
          const {message,detail}=correlation.module_display;
          const review=correlation.module_review;
          if (module.descriptor && correlation.module_display.modules?.length>1) {
            const items=correlation.module_display.modules;
            const picked=await vscode.window.showQuickPick(items,{title:message,matchOnDescription:true,
              placeHolder:'Выберите модуль для сверки объекта и владельца. Только просмотр.'});
            check();
            if (!picked) return;
            if (!items.includes(picked)) throw new Error('GIT_PLAN_SELECTION_MISMATCH');
            const current=await client.head();
            check();
            if (!isDeepStrictEqual(head,current)) throw new Error('HEAD_CONFLICT');
            await vscode.window.showInformationMessage(message,{modal:true,detail:picked.body});
            return;
          }
          if (!module.follow_moves && review.state==='presence_changed' && review.base) {
            const follow='Найти по UUID', cross='Сравнить другой слой';
            const choice=await vscode.window.showInformationMessage(message,{modal:true,detail},follow,cross);
            check();
            if (choice!==follow && choice!==cross) return;
            const targets=choice===cross?await targetLayers(review,local,head.snapshot,check):{};
            if (!targets) return;
            module={...module,follow_moves:true,...targets};
            continue;
          }
          await vscode.window.showInformationMessage(message,{modal:true,detail});
          return;
        }
        const git_base=observed;
        if (!interactive) return Object.freeze({git_base,correlation});
        if (!correlation.items.length) {
          void vscode.window.showInformationMessage('Все отслеживаемые файлы в трёх снимках совпадают.');
          return;
        }
        const next={label:'$(arrow-right) Следующая страница'};
        const items=correlation.next_cursor?[...correlation.items,next]:correlation.items;
        const options={title:correlation.title,matchOnDescription:true,
          placeHolder:'Выберите модуль BSL или описание объекта XML/MDO. Только просмотр.'};
        const pick=returningTo ? await pickAt(items,options,navigation.index)
          : {picked:await vscode.window.showQuickPick(items,options)};
        check();
        if (pick.cancelled) return {...pick,plan_id:correlation.plan_id};
        const {picked}=pick;
        if (!picked) return;
        returningTo=undefined;
        if (picked===next && correlation.next_cursor) {
          cursor=correlation.next_cursor;
          continue;
        }
        const index=correlation.items.indexOf(picked);
        if (index<0) throw new Error('GIT_PLAN_SELECTION_MISMATCH');
        // Labels may be escaped by WASM. Only the checked raw row is a path.
        const path=git_base.plan.items[index].path;
        if (path.endsWith('.bsl')) module={path,plan_id:correlation.plan_id};
        else if (/\.(xml|mdo)$/.test(path)) module={path,plan_id:correlation.plan_id,descriptor:true};
        else return;
      }
    } catch(error) {
      if (!disposed) void vscode.window.showErrorMessage(gitMessages[error.message] || 'Не удалось сравнить три снимка Git.');
      throw error;
    } finally { active=false; }
  }
  if (rustIndex.correlateGitFiles) context.subscriptions.push(
    vscode.commands.registerCommand('rentgen.reviewGitPlan',(pins,row)=>review(pins,row)));
  if (rustIndex.correlateGitFiles && rustIndex.navigateGitFiles) context.subscriptions.push(
    vscode.commands.registerCommand('rentgen.returnToGitPlan',()=>review(undefined,undefined,true)));
  context.subscriptions.push({dispose(){disposed=true;bookmark=undefined;returning?.hide();}},
    vscode.commands.registerCommand('rentgen.verifyGitBase',verify));
  return Object.freeze({select,probe,summary});
}
module.exports={createGitBase,gitMessages};
