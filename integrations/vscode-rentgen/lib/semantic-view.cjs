'use strict';
// The installed Rust module resolves and binds every row. The editor only
// displays its pages and reopens a verified, immutable source at that pin.
const {sourceRef} = require('./core.cjs');

function semanticView(vscode, client, current, open) {
  const locations = new WeakMap();
  const pin = () => {
    const {snapshot, generation} = current();
    if (!snapshot) throw new Error('SNAPSHOT_REQUIRED');
    return {snapshot, generation};
  };
  const same = value => {
    if (pin().generation !== value.generation) throw new Error('STALE_SEMANTIC_PAGE');
  };
  async function semanticPage(query, options) {
    const ticket = pin();
    const result = await client.semantic(ticket.snapshot, query, options);
    same(ticket);
    for (const row of result.rows) {
      if (!row.line || row.ambiguous || row.unresolved) continue;
      const handler = row.kind === 'handler';
      const path = handler ? row.module : row.path;
      const raw_sha256 = handler ? row.module_sha256 : row.sha256;
      if (typeof path !== 'string' || !/^[a-z][a-z0-9_-]{0,63}\/.+\.bsl$/iu.test(path) ||
          typeof raw_sha256 !== 'string') throw new Error('INVALID_CORE_RESPONSE');
      const [layer_id, ...parts] = path.split('/');
      const ref = sourceRef({snapshot:ticket.snapshot, layer_id, relative_path:parts.join('/'), raw_sha256},
        ticket.snapshot.project_id);
      locations.set(row, {ticket, ref, line:row.line, column:row.column ?? 1});
    }
    return result;
  }
  function openSemantic(row) {
    const value = locations.get(row);
    if (!value) throw new Error('SEMANTIC_LOCATION_UNAVAILABLE');
    same(value.ticket);
    return open(value.ref, value);
  }

  const labels = {definition:'Объявление', site:'Вызов', hypothesis:'Гипотеза', handler:'Обработчик'};
  const plain = value => String(value).replace(/[\p{Cc}\p{Cf}\p{Cs}]/gu, ' ').replaceAll('$(', '\\$(').slice(0, 320);
  async function choose(ticket, title, query, args) {
    const offsets = [0];
    for (;;) {
      same(ticket);
      const page = await semanticPage(query, {...args, offset:offsets.at(-1)});
      const options = page.rows.map(row => ({
        label:labels[row.kind] + ' · ' + plain(row.name || row.dispatch || 'без имени'),
        description:plain(row.path) + (row.line ? ' · ' + row.line : ''),
        detail:locations.has(row) ? undefined : 'Переход недоступен · ' + plain(row.unresolved || 'неоднозначное объявление'),
        row,
      }));
      if (offsets.length > 1) options.unshift({label:'$(arrow-left) Предыдущая страница', back:true});
      if (page.next_offset !== null) options.push({label:'$(arrow-right) Следующая страница', more:true});
      if (!options.length) {
        await vscode.window.showInformationMessage('В выбранном снимке совпадений нет.');
        return;
      }
      const item = await vscode.window.showQuickPick(options, {title, matchOnDescription:true});
      if (!item) return;
      same(ticket);
      if (item.more) offsets.push(page.next_offset);
      else if (item.back) offsets.pop();
      else if (locations.has(item.row)) return item.row;
      else await vscode.window.showInformationMessage(item.detail);
    }
  }
  async function search() {
    const ticket = pin();
    const selected = current().source;
    const action = await vscode.window.showQuickPick([
      {label:'Найти объявление', query:'definitions'},
      {label:'Найти места вызова', query:'references'},
      ...(selected ? [{label:'Символы выбранного модуля', query:'module'}] : []),
      {label:'Обработчики событий форм', query:'handlers'},
      {label:'Динамические вызовы и гипотезы', query:'dynamic'},
      {label:'Сводка по снимку', query:'summary'},
    ], {title:'Индекс BSL · ' + ticket.snapshot.snapshot_id.slice(0, 12)});
    if (!action) return;
    same(ticket);
    if (action.query === 'summary') {
      const {counts:c, scanned, reused} = await semanticPage('summary');
      return vscode.window.showInformationMessage('Модулей ' + c.modules + ', объявлений ' + c.definitions +
        ', связано вызовов ' + c.resolved + '/' + c.sites + ', динамических выражений ' + c.dynamic +
        ', обработчиков ' + c.linked + '/' + c.handlers + '. Разобрано ' + scanned + ', из кеша ' + reused +
        '. Пропущено модулей ' + c.unsupported + ', неполных форм ' + c.truncated_forms + '.');
    }
    const args = {};
    if (['definitions','references'].includes(action.query)) {
      const input = await vscode.window.showInputBox({title:'Имя процедуры или функции', prompt:'Точное имя без префикса модуля'});
      if (!input?.trim()) return;
      args.name = input.trim();
    }
    if (action.query === 'references') {
      const declaration = await choose(ticket, 'Выберите объявление', 'definitions', args);
      if (!declaration) return;
      args.path = declaration.path;
    } else if (action.query === 'module') {
      args.path = selected.layer_id + '/' + selected.relative_path;
    }
    const row = await choose(ticket, action.label, action.query, args);
    if (row) return openSemantic(row);
  }
  return Object.freeze({semanticPage, openSemantic, search});
}

module.exports = {semanticView};
