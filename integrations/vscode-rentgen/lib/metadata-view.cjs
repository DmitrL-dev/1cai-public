'use strict';
const {posix} = require('node:path');
const {isDeepStrictEqual} = require('node:util');
const {Handles} = require('./state.cjs');

function createMetadataView(vscode, client, views, context, {enabled = true, reason = '', trusted = () => true, rustIndex} = {}) {
  const handles = new Handles(2000), events = new vscode.EventEmitter(), childrenByGroup = new Map();
  let query = '', generation = 0, loaded = false, groups = [], loading = null, disposed = false, loadError = null;
  let offsets = [0], indexStats = null;
  const subscribe = value => {context.subscriptions.push(value); return value;};
  const check = () => {if (disposed || !trusted()) throw new Error('TRUST_REQUIRED');};
  function invalidate(pages = [0]) {generation++; handles.clear(); childrenByGroup.clear(); groups = []; loaded = false; loading = null; loadError = null; offsets = pages; indexStats = null;}
  function fail(error) {invalidate(); loadError = error; panel.message = 'Метаданные недоступны: ' + error.message; events.fire();}
  function current(selected, ticket) {return !disposed && trusted() && generation === ticket && isDeepStrictEqual(views.selectedSnapshot(), selected);}
  function row(kind, data) {const token = handles.add({kind, ...data}); return Object.freeze({kind, ...data, token});}
  function notice(result) {
    const incomplete = result.truncated || result.completeness !== 'supported_layer_inventory';
    panel.description = views.selectedSnapshot().snapshot_id.slice(0, 12) + (query ? ' · ' + query : '');
    if (indexStats) {
      const offset = offsets.at(-1);
      const range = result.returned ? (offset+1)+'–'+(offset+result.returned) : '0';
      const {partial,duplicateOwners,scanned,reused,elapsedMs} = indexStats;
      panel.message = 'Показано ' + range + ' из ' + result.total_matches + ' за ' + elapsedMs + ' мс. ' +
        'Разобрано описаний ' + scanned + ', повторно использовано ' + reused + '.' +
        (partial.length ? ' Результат неполный. Проверьте слои ' + partial.join(', ') + '.' : '') +
        (duplicateOwners ? ' Повторяющийся UUID у объектов внутри слоя. Затронуто ' + duplicateOwners + '.' : '');
      return;
    }
    panel.message = `Показано ${result.returned} из ${result.total_matches} совпадений.` +
      (incomplete ? ' Результат неполный: сузьте поиск и проверьте поддержанные слои.' : ' Проверены поддержанные слои снимка.') +
      ' Поиск по именам, синонимам, путям и реквизитам. Связи проверяйте в исходнике.';
  }
  async function roots() {
    check();
    if (loadError) return [];
    if (!enabled) {panel.message = 'Установленный Core не предоставляет проверенный контракт навигации метаданных.' + (reason ? ' ' + reason : ''); return [];}
    const selected = views.selectedSnapshot();
    if (!selected) {panel.message = 'Откройте сохранённый снимок проекта. ZIP-просмотр не заменяет снимок.'; return [];}
    if (loaded) return groups;
    if (loading) return loading;
    const ticket = generation, filter = query, offset = offsets.at(-1), started = performance.now();
    const pending = Promise.resolve().then(() => client.metadataSearch(selected, {query:filter, offset})).then(result => {
      check(); if (!current(selected, ticket)) return [];
      const byType = new Map();
      for (const object of result.objects) {
        if (!byType.has(object.type)) byType.set(object.type, []);
        byType.get(object.type).push(object);
      }
      const page = [...byType].sort(([a],[b]) => a.localeCompare(b)).map(([type, objects]) => row('metadata-type', {type, objects:Object.freeze(objects)}));
      if (result.index) {
        indexStats = Object.freeze({...result.index,offset,elapsedMs:Math.round(performance.now()-started)});
        if (offsets.length>1) page.unshift(row('metadata-page',{next:null}));
        if (result.next_offset !== null) page.push(row('metadata-page',{next:result.next_offset}));
      }
      groups = Object.freeze(page);
      loaded = true; notice(result); return groups;
    }).catch(error => {if (ticket === generation) fail(error); throw error;})
      .finally(() => {if (loading === pending) loading = null;});
    loading = pending; return pending;
  }
  async function children(token) {
    check();
    const selected = views.selectedSnapshot(), ticket = generation, record = handles.get(token);
    if (record.kind === 'metadata-type') {
      if (!childrenByGroup.has(token)) {
        const rows = Object.freeze(record.objects.map(object => row('metadata-object', {object})));
        // Handles freeze records, so materialized children live in this private map.
        childrenByGroup.set(token, rows);
      }
      return childrenByGroup.get(token);
    }
    if (record.kind === 'metadata-edt-form') {
      // Read only the expanded form, using a new Core authorization each time.
      const {owner,form,ref} = record;
      let result;
      try {
        await client.source(form, transfer => {
          if (current(selected,ticket)) result = rustIndex.edtHandlers(owner,form,ref,transfer);
        });
        check(); if (!current(selected,ticket)) return [];
        if (!result) throw new Error('INVALID_FORM_BINDING');
        if (result.truncated) panel.message = 'Показаны первые 200 обработчиков формы EDT.';
        const binding = Object.freeze({owner,form,events:result.events});
        return result.events.map(handler=>views.registerSource(ref,handler,binding));
      } catch (error) {
        if (current(selected,ticket)) panel.message = 'Обработчики формы EDT недоступны. ' + error.message;
        throw error;
      }
    }
    if (record.kind !== 'metadata-object') throw new Error('UNKNOWN_VIEW_HANDLE');
    try {
      const result = await client.metadataObject(selected, record.object.source_ref);
      check(); if (!current(selected, ticket)) return [];
      // Register the very same verified SourceRefs with the existing source and
      // edit commands; display names can never select an executable or object.
      const rows = result.object.modules.items.map(item => views.registerSource(item.source_ref));
      const modules = new Map(result.object.modules.items.map(item => [item.source_ref.relative_path, item.source_ref]));
      let remaining = 200;
      for (const form of result.object.form_documents?.items || []) {
        const path = form.source_ref.relative_path;
        if (rustIndex?.edtHandlers && path.endsWith('/Form.form') && result.object.source_ref.relative_path.endsWith('.mdo')) {
          const ref = modules.get(posix.dirname(path)+'/Module.bsl');
          if (ref && ref.layer_id === form.source_ref.layer_id) {
            rows.push(row('metadata-edt-form', {owner:result.object.source_ref, form:form.source_ref, ref}));
          }
          continue;
        }
        if (!path.endsWith('/Ext/Form.xml')) continue;
        const ref = modules.get(path.slice(0, -4) + '/Module.bsl');
        if (!ref || ref.layer_id !== form.source_ref.layer_id) continue;
        const binding = Object.freeze({owner:result.object.source_ref, form:form.source_ref,
          events:Object.freeze([...(form.events?.items || [])])});
        for (const handler of new Set(binding.events)) {
          if (!remaining) break;
          rows.push(views.registerSource(ref, handler, binding));
          remaining--;
        }
      }
      if (!remaining || result.truncated) panel.message = 'Список связей может быть неполным. Проверьте исходники формы.';
      if (result.object.modules.truncated) panel.message = 'Список модулей объекта неполный. Показаны первые ' + rows.length + ' из ' + result.object.modules.total + '.';
      return rows;
    } catch (error) {if (ticket === generation) fail(error); throw error;}
  }
  function treeItem(node) {
    check();
    if (node.kind === 'metadata-page') {
      const page = handles.get(node.token);
      if (page.kind !== 'metadata-page') throw new Error('UNKNOWN_VIEW_HANDLE');
      const title = page.next === null ? 'Предыдущая страница' : 'Следующая страница';
      const item = new vscode.TreeItem(title,vscode.TreeItemCollapsibleState.None);
      item.id = 'metadata-page:'+node.token;
      item.iconPath = new vscode.ThemeIcon(page.next === null ? 'arrow-left' : 'arrow-right');
      item.command = {command:'rentgen.metadataPage',title,arguments:[node.token]};
      item.accessibilityInformation = {label:title};
      return item;
    }
    const record = node.kind === 'source' ? {kind:'source', ref:views.selectedSource(node.token)} : handles.get(node.token);
    const expandable = record.kind !== 'source';
    const label = record.kind === 'metadata-edt-form' ? posix.basename(posix.dirname(record.form.relative_path)) :
      record.kind === 'metadata-type' ? record.type : record.kind === 'source' ?
      posix.basename(record.ref.relative_path) : record.object.name || posix.basename(record.object.source_ref.relative_path);
    const item = new vscode.TreeItem(label, expandable ? vscode.TreeItemCollapsibleState.Collapsed : vscode.TreeItemCollapsibleState.None);
    item.id = record.kind + ':' + node.token;
    item.contextValue = record.kind === 'source' ? 'rentgen.source' : record.kind;
    if (record.kind === 'source') {
      if (node.handler) item.label = 'Событие → ' + node.handler;
      item.description = record.ref.relative_path;
      item.tooltip = `Снимок ${record.ref.snapshot.snapshot_id}\nSHA256 ${record.ref.raw_sha256}`;
      item.command = {command:'rentgen.openSelection', title:'Открыть сохранённый модуль', arguments:[node.token]};
      item.iconPath = new vscode.ThemeIcon('file-code');
    } else if (record.kind === 'metadata-edt-form') {
      item.description = 'Обработчики формы EDT';
      item.tooltip = record.form.relative_path;
      item.iconPath = new vscode.ThemeIcon('symbol-event');
    } else if (record.kind === 'metadata-object') {
      const field = record.object.matched_field;
      item.description = [record.object.source_ref.layer_id, record.object.synonym,
        field && ('Реквизит · ' + [field.name, field.synonym].filter(Boolean).join(' / ')),
        record.object.matched_synonym].filter(Boolean).join(' · ');
      item.tooltip = record.object.source_ref.relative_path + (record.object.duplicate_uuid ?
        '\nUUID повторяется в этом слое. Объекты разделены по путям.' : '\nИдентификация по пути. UUID не подтверждён платформой.');
      item.iconPath = new vscode.ThemeIcon('symbol-class');
    } else {item.description = String(record.objects.length); item.iconPath = new vscode.ThemeIcon('symbol-namespace');}
    const identity = record.kind === 'metadata-object' ? record.object.source_ref :
      record.kind === 'metadata-edt-form' ? record.form : record.ref;
    const details = record.kind === 'source' ? [identity.layer_id, identity.relative_path] :
      record.kind === 'metadata-object' ? [record.object.type, item.description, identity.relative_path,
        record.object.duplicate_uuid && 'UUID повторяется в слое'] :
      record.kind === 'metadata-edt-form' ? [item.description, identity.layer_id, identity.relative_path] :
      ['Объектов ' + record.objects.length];
    item.accessibilityInformation = {label:[item.label, ...details].filter(Boolean).join(', ')};
    return item;
  }
  subscribe(events);
  const panel = subscribe(vscode.window.createTreeView('rentgen.metadata', {treeDataProvider:{
    onDidChangeTreeData:events.event, getTreeItem:treeItem,
    getChildren:node => !node ? roots() : ['source','metadata-page'].includes(node.kind) ? [] : children(node.token),
  }}));
  const refresh = async () => {check(); invalidate(); events.fire(); return roots();};
  // Multiple input boxes can resolve out of order, including after A -> B -> A.
  // Only a confirmed search in the original context may replace the tree.
  let request = 0;
  async function search(value, navigate = false) {
    check();
    const attempt = ++request, before = generation, selected = views.selectedSnapshot();
    if (navigate && !selected) throw new Error('SNAPSHOT_REQUIRED');
    if (navigate && !enabled) return roots();
    if (value === undefined) {
      value = await vscode.window.showInputBox({title:navigate ? 'Открыть модуль или событие' : 'Найти объект в выбранном снимке',
        prompt:'Имя, синоним, реквизит, тип или часть пути.', value:query});
      if (value === undefined) return null;
      check();
      if (attempt !== request || !current(selected,before)) return null;
    }
    if (typeof value !== 'string' || [...value].length > 256 || Buffer.byteLength(value, 'utf8') > 1024 || /[\p{Cc}\p{Cf}\p{Cs}]/u.test(value)) throw new Error('INVALID_SEARCH');
    query = value;
    const page = refresh();
    return navigate ? pick(selected, attempt, page) : page;
  }

  // Keep identity in the private handle table. Never resolve a path or a
  // command from text displayed by Quick Pick, even for equal object names.
  const plain = text => String(text).replace(/[\p{Cc}\p{Cf}\p{Cs}]/gu, ' ').replaceAll('$(', '\\$(');
  function option(node) {
    const item = treeItem(node);
    const choice = {label:plain(item.label)};
    if (item.description) choice.description = plain(item.description);
    if (node.kind === 'metadata-object') {
      choice.label = plain(node.object.type) + ' · ' + choice.label;
      choice.detail = plain(node.object.source_ref.relative_path);
    } else if (node.kind === 'metadata-edt-form') {
      choice.detail = plain(node.form.layer_id + '/' + node.form.relative_path);
    } else if (node.kind === 'source') {
      choice.description = plain(node.ref.layer_id + '/' + node.ref.relative_path);
    }
    return choice;
  }
  async function pick(selected, attempt, page) {
    let revision = generation;
    const active = () => attempt === request && current(selected,revision);
    const parents = [];
    for (;;) {
      const rows = await page;
      if (!active()) return null;
      const choices = new Map();
      for (const row of rows) {
        const matches = row.kind === 'metadata-type' ? await children(row.token) : [row];
        if (!active()) return null;
        for (const match of matches) choices.set(option(match), match);
      }
      const options = [...choices.keys()];
      const back = {label:'Назад', description:parents.at(-1)?.title};
      if (parents.length) options.push(back);
      const title = parents.at(-1)?.label || 'Объекты метаданных';
      if (!options.length) {
        await vscode.window.showInformationMessage(panel.message || 'Объектов не найдено.');
        return null;
      }
      const selectedItem = await vscode.window.showQuickPick(options, {title,
        placeHolder:choices.size ? 'Уточните выбор по имени, слою или пути' : 'Нет доступных модулей или событий',
        matchOnDescription:true, matchOnDetail:true});
      if (!selectedItem || !active()) return null;
      if (selectedItem === back) {
        page = parents.pop().rows;
        continue;
      }
      const node = choices.get(selectedItem);
      if (!node) return null;
      if (node.kind === 'source') return vscode.commands.executeCommand('rentgen.openSelection', node.token);
      if (node.kind === 'metadata-page') {
        page = move(node.token);
        revision = generation;
      } else {
        parents.push({rows,title,label:selectedItem.label});
        page = children(node.token);
      }
    }
  }
  async function move(token) {
    check();
    const page=handles.get(token);
    if (page.kind!=='metadata-page') throw new Error('UNKNOWN_VIEW_HANDLE');
    invalidate(page.next===null ? offsets.slice(0,-1) : [...offsets,page.next]);
    events.fire();
    return roots();
  }
  for (const [name, fn] of [['rentgen.refreshMetadata', refresh], ['rentgen.searchMetadata', value => search(value)],
    ['rentgen.pickMetadata', () => search(undefined,true)], ['rentgen.metadataPage',move]]) {
    subscribe(vscode.commands.registerCommand(name, async (...args) => {
      try {return await fn(...args);} catch (error) {void vscode.window.showErrorMessage('Рентген: ' + error.message); throw error;}
    }));
  }
  subscribe(views.onDidChangeContext(() => {invalidate(); events.fire();}));
  subscribe({dispose() {disposed = true; invalidate();}});
  return Object.freeze({roots, children, search, refresh, indexStats:()=>{check();return indexStats;}});
}
module.exports = {createMetadataView};
