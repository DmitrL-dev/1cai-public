'use strict';
// The installed Rust module resolves and binds every row. The editor only
// displays its pages and reopens a verified, immutable source at that pin.
const {sourceRef} = require('./core.cjs');

// VS Code gives UTF-16 offsets. Only the selected identifier reaches Core.
// Resolution, case folding, and the choice of layer belong to the snapshot index.
function selectedName(doc, selection) {
  const {start, end} = selection;
  if (start.line === end.line && end.character > start.character && end.character - start.character <= 1024) {
    const text = doc.lineAt(start.line).text;
    const name = text.slice(start.character, end.character);
    if (start.character >= 0 && end.character <= text.length && Buffer.byteLength(name) <= 1024 &&
        /^[\p{Alphabetic}_][\p{Alphabetic}\p{N}_]*$/u.test(name) &&
        !/[\p{Alphabetic}\p{N}_]$/u.test(text.slice(0, start.character)) &&
        !/^[\p{Alphabetic}\p{N}_]/u.test(text.slice(end.character))) return name;
  }
  throw new Error('Выделите целиком одно имя процедуры или функции без имени модуля.');
}

function semanticView(vscode, client, current, open) {
  const locations = new WeakMap();
  const issues = new WeakMap();
  const pin = () => {
    const {snapshot, generation} = current();
    if (!snapshot) throw new Error('SNAPSHOT_REQUIRED');
    return {snapshot, generation};
  };
  const same = value => {
    if (pin().generation !== value.generation) throw new Error('STALE_SEMANTIC_PAGE');
    value.ensureOrigin?.();
  };
  async function semanticPage(query, options) {
    const ticket = pin();
    const result = await client.semantic(ticket.snapshot, query, options);
    same(ticket);
    for (const row of result.rows) {
      if (query === 'unlinked') {
        issues.set(row,ticket);
        continue;
      }
      if (!row.line || row.ambiguous || row.unresolved) continue;
      const handler = row.kind === 'handler';
      const path = handler ? row.module : row.path;
      const raw_sha256 = handler ? row.module_sha256 : row.sha256;
      const literal = query === 'text' && row.kind === 'text';
      if (literal && typeof options?.name !== 'string') throw new Error('INVALID_CORE_RESPONSE');
      if (typeof path !== 'string' || !/^[a-z][a-z0-9_-]{0,63}\/.+\.(bsl|os|bsp)$/iu.test(path) ||
          (!literal && !/\.bsl$/iu.test(path)) ||
          typeof raw_sha256 !== 'string') throw new Error('INVALID_CORE_RESPONSE');
      const [layer_id, ...parts] = path.split('/');
      const ref = sourceRef({snapshot:ticket.snapshot, layer_id, relative_path:parts.join('/'), raw_sha256},
        ticket.snapshot.project_id);
      locations.set(row, {ticket, ref, line:row.line, column:row.column ?? 1,
        literal:literal ? options.name : undefined});
    }
    return result;
  }
  function openSemantic(row, ensureOrigin) {
    const value = locations.get(row);
    if (!value) throw new Error('SEMANTIC_LOCATION_UNAVAILABLE');
    same(value.ticket);
    return open(value.ref, value, ensureOrigin);
  }

  const labels = {definition:'Объявление', site:'Вызов', hypothesis:'Гипотеза', handler:'Обработчик', text:'Текст'};
  const reasons = {
    COMMENTED_DECLARATION:'Объявление закомментировано',
    NAME_ABSENT:'Имя в модуле формы не встречается',
    NAME_FRAGMENT:'Имя встречается только как часть другого слова',
    NAME_MENTION:'Имя упоминается в тексте модуля',
    AMBIGUOUS_FORM_HANDLER:'Несколько одноимённых объявлений',
    OWNER_NOT_FOUND:'В снимке нет описания владельца формы',
    MODULE_NOT_FOUND:'В снимке нет модуля формы',
  };
  function openUnlinked(row, target) {
    const ticket = issues.get(row);
    if (!ticket || !(target === 'form' || (target === 'hint' && row.hint_line !== null)))
      throw new Error('SEMANTIC_LOCATION_UNAVAILABLE');
    same(ticket);
    const hint = target === 'hint';
    const [layer_id,...parts] = (hint ? row.module : row.path).split('/');
    const raw_sha256 = hint ? row.module_sha256 : row.sha256;
    const ref = sourceRef({snapshot:ticket.snapshot,layer_id,relative_path:parts.join('/'),raw_sha256},
      ticket.snapshot.project_id);
    return open(ref,{line:hint ? row.hint_line : row.form_line,column:1});
  }
  async function inspectEvent(row) {
    const event = {label:'Открыть событие в форме · строка ' + row.form_line, target:'form'};
    let choice = event;
    if (row.hint_line !== null) {
      const hint = {label:'Открыть подсказку в модуле · строка ' + row.hint_line, target:'hint'};
      choice = await vscode.window.showQuickPick([event,hint], {title:reasons[row.evidence]});
      if (choice !== event && choice !== hint) return;
    }
    return openUnlinked(row,choice.target);
  }
  const plain = value => String(value).replace(/[\p{Cc}\p{Cf}\p{Cs}]/gu, ' ').replaceAll('$(', '\\$(').slice(0, 320);
  async function choose(ticket, title, query, args) {
    const offsets = [0];
    for (;;) {
      same(ticket);
      const page = await semanticPage(query, {...args, offset:offsets.at(-1)});
      same(ticket);
      const unlinked = query === 'unlinked';
      const options = page.rows.map(row => unlinked ? ({
        label:'Событие · ' + plain(row.name),
        description:plain(row.path) + ' · строка ' + row.form_line,
        detail:reasons[row.evidence] + (row.hint_line ? ' · строка модуля ' + row.hint_line : ''),
        row,
      }) : ({
        label:labels[row.kind] + ' · ' + plain(row.kind === 'text' ? args.name : row.name || row.dispatch || 'без имени'),
        description:plain(row.path) + (row.line ? ' · ' + row.line : '') + (row.column ? ':' + row.column : ''),
        detail:locations.has(row) ? undefined : 'Переход недоступен · ' + plain(row.unresolved || 'неоднозначное объявление'),
        row,
      }));
      if (offsets.length > 1) options.unshift({label:'$(arrow-left) Предыдущая страница', back:true});
      if (page.next_offset !== null) options.push({label:'$(arrow-right) Следующая страница', more:true});
      if (!options.length) {
        await vscode.window.showInformationMessage(unlinked && page.counts.truncated_forms ?
          'Среди прочитанных событий совпадений нет. Неполных форм ' + page.counts.truncated_forms + '.' :
          'В выбранном снимке совпадений нет.');
        return;
      }
      const heading = unlinked ? title + ' · ' + (page.counts.handlers-page.counts.linked) +
        ' · неполных форм ' + page.counts.truncated_forms :
        query === 'text' ? title + ' · найдено ' + page.total_matches + ' · прочитано модулей ' +
        page.read_modules + '/' + page.modules : title;
      const item = await vscode.window.showQuickPick(options, {title:heading, matchOnDescription:true});
      if (!item) return;
      same(ticket);
      if (item.more) offsets.push(page.next_offset);
      else if (item.back) offsets.pop();
      else if (unlinked && page.rows.includes(item.row)) return item.row;
      else if (page.rows.includes(item.row) && locations.has(item.row)) return item.row;
      else await vscode.window.showInformationMessage(item.detail);
    }
  }
  async function search(origin) {
    const ticket = {...pin(), ensureOrigin:origin?.ensureOrigin};
    const selected = current().source;
    const name = origin && selectedName(origin.doc, origin.range);
    const action = origin ? {label:'Вызовы и обработчики · ' + name, query:'references'} :
      await vscode.window.showQuickPick([
      {label:'Найти объявление', query:'definitions'},
      {label:'Найти места вызова', query:'references'},
      ...(client.textSearchAvailable ? [{label:'Найти текст в модулях с учётом регистра', query:'text'}] : []),
      ...(selected ? [{label:'Символы выбранного модуля', query:'module'}] : []),
      {label:'Обработчики событий форм', query:'handlers'},
      {label:'События форм без однозначной привязки', query:'unlinked'},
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
    if (action.query === 'text') {
      const input = await vscode.window.showInputBox({title:'Точное совпадение с учётом регистра',
        prompt:'Одна строка до 256 байт UTF-8. Включая комментарии и строки кода.'});
      if (!input?.trim()) return;
      args.name = input;
    }
    if (['definitions','references'].includes(action.query)) {
      const input = name ?? await vscode.window.showInputBox({title:'Имя процедуры или функции', prompt:'Точное имя без префикса модуля'});
      if (!input?.trim()) return;
      args.name = input.trim();
    }
    if (action.query === 'references') {
      const declaration = await choose(ticket, origin ? 'Выберите объявление · ' + name : 'Выберите объявление', 'definitions', args);
      if (!declaration) return;
      args.path = declaration.path;
    } else if (action.query === 'module') {
      args.path = selected.layer_id + '/' + selected.relative_path;
    }
    const row = await choose(ticket, action.label, action.query, args);
    if (row && action.query === 'unlinked') return inspectEvent(row);
    if (row) {
      same(ticket);
      return openSemantic(row, origin?.ensureOrigin);
    }
  }
  return Object.freeze({semanticPage, openSemantic:row => openSemantic(row), openUnlinked, search});
}

module.exports = {semanticView};
