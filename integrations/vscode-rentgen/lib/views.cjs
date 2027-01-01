'use strict';
const { posix } = require('node:path');
const {createHash} = require('node:crypto');
const {isDeepStrictEqual} = require('node:util');
const { Page, Handles } = require('./state.cjs');
const {sourceRef} = require('./core.cjs');
const {ModuleIndex} = require('./module-index.cjs');
const {semanticView} = require('./semantic-view.cjs');
const {registerView} = require('./view-revocation.cjs');

// The editor may acknowledge the open RPC before publishing the model or
// the active editor to the extension host. A state change may also arrive
// without an event. Check the original model again before timing out.
async function confirmRestore(subscribe, lookup, current, code, timeoutCode=code) {
  let subscription, timer;
  try {
    return await new Promise((resolve,reject)=>{
      const fail=()=>reject(new Error(code));
      const inspect=(expired=false)=>{
        try {
          if (!current()) return fail();
          const doc=lookup();
          if (doc?.isClosed || doc?.isDirty) return fail();
          if (doc) resolve(doc);
          else if (expired) reject(new Error(timeoutCode));
        } catch (error) { reject(error); }
      };
      timer=setTimeout(()=>inspect(true),2500);
      subscription=subscribe(()=>inspect());
      inspect();
    });
  } finally {
    clearTimeout(timer);
    subscription?.dispose();
  }
}

// The installed trial can replay these exact WASM inputs and answers.
// Tab groups may be unavailable even when text editors are observable.
function layoutRound(win,frame,wait_ms) {
  let tabs=null;
  try {
    const groups=win.tabGroups?.all;
    if (Array.isArray(groups) && groups.every(group=>Array.isArray(group.tabs)))
      tabs=groups.reduce((n,group)=>n+group.tabs.length,0);
  } catch { /* Optional host API. Its absence says nothing about the layout. */ }
  return Object.freeze({frame:Object.freeze(frame),wait_ms,visible:win.visibleTextEditors?.length ?? null,tabs});
}

function createViews(vscode, client, context, {workbench = null, rustIndex = null, trusted = () => true, projectId = null, editRevision = null, layoutTrial} = {}) {
  const modules = rustIndex || new ModuleIndex();
  const sources = new Page(), drafts = new Page(1000);
  const sourceHandles = new Handles(), draftHandles = new Handles();
  const documents = new Handles(128), histories = new Map(), draftDocuments = new Map();
  // No strong reference to a TextDocument or its contents after the editor closes it.
  const openedSources = new WeakMap();
  const sourceEvents = new vscode.EventEmitter(), draftEvents = new vscode.EventEmitter(), contextEvents = new vscode.EventEmitter();
  let selected = null, query = '', status = 'active', selectionGeneration = 0, contextGeneration = 0, selection = null, disposed = false;
  const check = () => {if (disposed || !trusted()) throw new Error('TRUST_REQUIRED');};
  const subscribe = item => { context.subscriptions.push(item); return item; };
  subscribe(sourceEvents); subscribe(draftEvents); subscribe(contextEvents);
  const conflictMessage = 'Сохранение рабочего контекста в другом окне. Проверьте его и выполните «Рентген: перечитать сохранённый рабочий контекст». Ваш выбор не записан.';
  let reloading = false;
  let readBlocked = false, contextError, lastSourceRestore, sourceAttempt, lastDraftRestore;
  function mutable() {
    check();
    if (reloading) throw new Error('WORKBENCH_RELOAD_IN_PROGRESS');
  }
  async function persist() {
    if (!workbench) return;
    try { await workbench.save({snapshot:selected, query, selection}); }
    catch (error) {
      if (error.message === 'WORKBENCH_STATE_CONFLICT') sourceView.message = conflictMessage;
      throw error;
    }
  }
  const sameSnapshot = (left, right) => isDeepStrictEqual(left, right);
  function changed() {contextGeneration++; contextEvents.fire();}
  function unavailable(error) {
    lastSourceRestore=undefined;
    lastDraftRestore=undefined;
    contextError = error.message;
    modules.clear();
    selected = null; selection = null; sourceHandles.clear(); draftHandles.clear();
    sources.reset(); drafts.reset(); histories.clear(); sourceDescription();
    sourceView.message = 'Рабочий контекст недоступен: ' + error.message + '. Повторите открытие или явно выберите последний снимок.';
    if (readBlocked) draftView.message = sourceView.message;
    sourceEvents.fire(); draftEvents.fire(); changed();
    ready(false);
  }
  function ready(value) {
    void Promise.resolve(vscode.commands.executeCommand('setContext','rentgen.ready',value)).catch(()=>{});
  }
  function refused(code) {
    // Drop all authority before notifying the host, including background tabs.
    selectionGeneration++;
    readBlocked = true;
    documents.clear(); draftDocuments.clear();
    unavailable(new Error(code));
  }
  function resumeReads() {
    if (contextError === undefined && !readBlocked) return;
    contextError = undefined;
    readBlocked = false;
    draftEvents.fire();
    if (!reloading) ready(true);
  }
  function row(kind, data, handles) {
    const token = handles.add({kind, ...data});
    return Object.freeze({kind, ...data, token});
  }
  function sourceRows() {
    const rows = sources.items.slice();
    if (sources.next !== null) rows.push({kind: 'moreSources', label: 'Ещё модули…'});
    return rows;
  }
  async function loadSources(more = false) {
    check();
    if (!selected) return [];
    const snap = selected, filter = query, generation = sources.generation;
    await sources.load(async cursor => {
      const result = await client.sources(snap, {query: filter, cursor});
      // Handles from obsolete replies must not outlive the corresponding page.
      if (generation !== sources.generation) return {items: [], next: null};
      return {items: result.entries.map(entry => row('source', {ref: entry.ref}, sourceHandles)), next: result.next_cursor};
    }, more);
    return sourceRows();
  }
  async function loadDrafts(more = false) {
    check();
    // A tree invalidation asks for children synchronously on some hosts.
    // Do not cause a denial/refresh loop while waiting for an explicit reopen.
    if (readBlocked) return [];
    const filter = status, generation = drafts.generation;
    await drafts.load(async after => {
      const result = await client.drafts({status: filter, after});
      if (generation !== drafts.generation) return {items: [], next: null};
      return {items: result.items.map(receipt => row('draft', {receipt}, draftHandles)), next: result.next_after};
    }, more);
    const rows = drafts.items.slice();
    if (drafts.next !== null) rows.push({kind: 'moreDrafts', label: 'Ещё черновики…'});
    return rows;
  }
  async function loadHistory(token, more = false) {
    check();
    const root = draftHandles.get(token);
    if (root.kind !== 'draft') throw new Error('UNKNOWN_VIEW_HANDLE');
    let page = histories.get(token);
    if (!page) { page = new Page(1000); histories.set(token, page); }
    const generation = drafts.generation;
    await page.load(async before => {
      const result = await client.history(root.receipt.draft_id, {before});
      if (generation !== drafts.generation) return {items: [], next: null};
      return {items: result.items.map(receipt => row('version', {receipt}, draftHandles)), next: result.next_before};
    }, more);
    if (generation !== drafts.generation) return [];
    const rows = page.items.slice();
    if (page.next !== null) rows.push({kind: 'moreHistory', token, label: 'Ещё версии…'});
    return rows;
  }
  function getTreeItem(node) {
    const expanded = node.kind === 'draft' ? vscode.TreeItemCollapsibleState.Collapsed : vscode.TreeItemCollapsibleState.None;
    let label = node.label, description, tooltip, command;
    if (node.kind === 'source') {
      label = posix.basename(node.ref.relative_path);
      description = node.ref.layer_id + ' · ' + node.ref.relative_path;
      tooltip = `${node.ref.layer_id}/${node.ref.relative_path}\nСнимок ${node.ref.snapshot.snapshot_id}\nSHA256 ${node.ref.raw_sha256}`;
      command = 'rentgen.openSelection';
    } else if (node.receipt) {
      const saved = node.receipt;
      label = node.kind === 'draft' ? saved.title : `Версия ${saved.revision}`;
      description = node.kind === 'draft' ? `v${saved.revision} · ${saved.source_ref.relative_path}` : `${saved.action} · ${saved.recorded_at}`;
      tooltip = `${saved.draft_id}\nВерсия ${saved.revision} · ${saved.status}\nСнимок ${saved.source_ref.snapshot.snapshot_id}`;
      command = 'rentgen.openSelection';
    } else command = 'rentgen.' + node.kind;
    const item = new vscode.TreeItem(label, expanded);
    item.id = node.token ? node.kind + ':' + node.token : node.kind;
    item.contextValue = node.kind === 'source' ? 'rentgen.source' : node.kind;
    item.description = description; item.tooltip = tooltip;
    item.command = {command, title: node.receipt ? 'Сравнить с исходником' : 'Открыть', arguments: node.token ? [node.token] : []};
    item.iconPath = new vscode.ThemeIcon(node.kind === 'source' ? 'file-code' : node.receipt ? 'git-compare' : 'ellipsis');
    return item;
  }
  const sourceView = subscribe(vscode.window.createTreeView('rentgen.sources', {treeDataProvider: {
    onDidChangeTreeData: sourceEvents.event, getTreeItem, getChildren: node => node ? [] : loadSources(),
  }}));
  const draftView = subscribe(vscode.window.createTreeView('rentgen.drafts', {treeDataProvider: {
    onDidChangeTreeData: draftEvents.event, getTreeItem,
    getChildren: node => !node ? loadDrafts() : node.kind === 'draft' ? loadHistory(node.token) : [],
  }}));
  function sourceDescription() {
    sourceView.description = selected ? selected.snapshot_id.slice(0, 12) + (query ? ' · ' + query : '') : 'Нет снимка';
    sourceView.message = !selected ? 'Сначала создайте снимок проекта через capture.' :
      `Снимок ${selected.snapshot_id.slice(0, 12)}. Новый снимок открывается кнопкой «Обновить снимок».`;
    draftView.message = 'Черновики сравниваются с собственным исходным снимком. Выбор черновика не меняет снимок дерева.';
  }
  async function applyHead(reset) {
    const generation = ++selectionGeneration;
    let head;
    try {head = await client.head(); check();}
    catch (error) {if (generation === selectionGeneration) unavailable(error); throw error;}
    if (generation !== selectionGeneration) return;
    if (reset && workbench) {
      // Resolve Core access before replacing the pin. The single publication
      // must succeed before this window adopts the replacement.
      await workbench.reset(head.snapshot,query);
      check();
      if (generation !== selectionGeneration) return;
    }
    if (!sameSnapshot(selected, head.snapshot)) rustIndex?.resetHandles();
    selected = head.snapshot; selection = null;
    resumeReads();
    sourceHandles.clear(); sources.reset(); sourceDescription(); sourceEvents.fire(); changed();
    if (!reset) await persist();
  }
  async function refreshSources() { mutable(); await applyHead(false); }
  async function selectSnapshot(value) {
    mutable();
    if (value === undefined) {
      const id = await vscode.window.showInputBox({title:'Открыть сохранённый снимок',
        prompt:'Полный SHA-256 снимка текущего проекта. Последний снимок выбирается отдельной командой обновления.'});
      if (id === undefined) return null;
      mutable();
      value = {project_id:projectId || selected?.project_id, snapshot_id:id, manifest_hash:id};
    }
    const generation = ++selectionGeneration;
    // Own the requested identity before crossing the Core await. The caller's
    // object must not change which snapshot the verified response selects.
    const target = Object.freeze({project_id:value?.project_id, snapshot_id:value?.snapshot_id, manifest_hash:value?.manifest_hash});
    // Capability validation is delegated to Core before the UI adopts identity.
    await client.sources(target, {query}); check();
    if (generation !== selectionGeneration) return null;
    if (!sameSnapshot(selected, target)) rustIndex?.resetHandles();
    selected = target;
    resumeReads();
    selection = null; sourceHandles.clear(); sources.reset(); sourceDescription(); sourceEvents.fire(); changed();
    await persist(); return selected;
  }
  function search(value) {
    mutable();
    // A failed restore leaves the saved pin intact. A filter change cannot
    // replace it with an empty context before a successful Core read.
    if (!selected) throw new Error('SNAPSHOT_REQUIRED');
    if (typeof value !== 'string' || [...value].length > 256 || Buffer.byteLength(value, 'utf8') > 1024 || /[\p{Cc}\p{Cf}\p{Cs}]/u.test(value)) throw new Error('INVALID_SEARCH');
    query = value; sourceHandles.clear(); sources.reset(); sourceDescription(); sourceEvents.fire(); changed();
    return persist();
  }
  function refreshDrafts(value = status) {
    if (!['active', 'archived'].includes(value)) throw new Error('INVALID_DRAFT_STATUS');
    status = value; draftHandles.clear(); drafts.reset(); histories.clear();
    draftView.description = status === 'active' ? 'Активные' : 'Архив'; draftEvents.fire(); changed();
  }
  function document(record, basename) {
    const token = documents.add(record);
    return vscode.Uri.from({scheme: 'rentgen-view', authority: token, path: '/' + basename});
  }
  function draftUri(receipt, basename) {
    const key = JSON.stringify(receipt);
    if (draftDocuments.has(key)) {
      const uri = draftDocuments.get(key);
      try {documents.get(uri.authority); return uri;}
      catch (error) {if (error.message !== 'UNKNOWN_VIEW_HANDLE') throw error; draftDocuments.delete(key);}
    }
    const uri = document({kind:'draft', receipt, basename}, basename);
    draftDocuments.set(key, uri); return uri;
  }
  function boundDocument(uri) {
    check();
    const record = documents.get(uri.authority);
    if (uri.scheme !== 'rentgen-view' || uri.query || uri.fragment || uri.path !== '/' + record.basename)
      throw new Error('UNKNOWN_VIEW_HANDLE');
    return record;
  }
  const readGeneration = registerView(vscode, context, {
    scheme:'rentgen-view', client, rustIndex, onRefusal:refused,
    onConceal:doc => openedSources.delete(doc),
    async read(uri, publish) {
      const record = boundDocument(uri);
      if (record.kind === 'source') {
        const pending = record.pending;
        if (pending && pending.text !== undefined) {
          if (pending.generation !== contextGeneration) throw new Error('SOURCE_REF_MISMATCH');
          const text = pending.text;
          delete pending.text;
          return publish(text);
        }
        const text = record.position && client.sourceBatchAvailable ?
          (await client.sourceBatch([record.ref]))[0] : await client.source(record.ref, record.onSource);
        boundDocument(uri);
        return publish(text);
      }
      const result = await client.draft(record.receipt.draft_id, record.receipt.revision);
      boundDocument(uri);
      // A revision from a list/history may never be substituted under its URI.
      if (JSON.stringify(result.receipt) !== JSON.stringify(record.receipt)) throw new Error('DRAFT_REVISION_MISMATCH');
      return publish(result.text);
    },
    onClose(doc) {
      const owner = documents.records.get(doc.uri.authority);
      if (!owner || '/' + owner.basename !== doc.uri.path) return;
      openedSources.delete(doc);
      documents.delete(doc.uri.authority);
      for (const [key, uri] of draftDocuments) if (uri.authority === doc.uri.authority) draftDocuments.delete(key);
    },
  });
  function observeInput(listeners, active, interrupt) {
    const win=vscode.window, kinds=vscode.TextEditorSelectionChangeKind;
    if (win.onDidChangeWindowState)
      listeners.push(win.onDidChangeWindowState(s=>{if (!s.focused) interrupt();}));
    if (win.onDidChangeTextEditorSelection && kinds)
      listeners.push(win.onDidChangeTextEditorSelection(e=>{
        if (e.kind===kinds.Mouse || e.kind===kinds.Keyboard) interrupt();
      }));
    if (vscode.workspace.onDidChangeTextDocument)
      listeners.push(vscode.workspace.onDidChangeTextDocument(e=>{
        if (e.document===active() && e.contentChanges.length) interrupt();
      }));
  }
  function observeLayout(listeners, interrupt, trace) {
    const win=vscode.window;
    if (!rustIndex?.layoutOverlap || !rustIndex.beforeShow || vscode.env?.appName!=='Theia IDE' ||
        !win.onDidChangeActiveTextEditor || !win.onDidChangeVisibleTextEditors || !win.onDidChangeWindowState)
      return;
    const first=win.activeTextEditor, focused_before=win.state?.focused===true;
    const visible=()=>!!first && first===win.activeTextEditor && first.document?.uri?.scheme==='file' &&
      first.document.isClosed===false && first.document.isDirty===false &&
      win.visibleTextEditors?.includes(first)===true;
    const visibleBefore=visible();
    let prior=first?.document, changed=false;
    listeners.push(win.onDidChangeActiveTextEditor(editor=>{
      changed=true;
      const next=editor?.document;
      if (next?.isDirty || (next && prior && next!==prior)) interrupt();
      if (next) prior=next;
    }));
    listeners.push(win.onDidChangeVisibleTextEditors(()=>{changed=true;}));
    return (read_us,interrupted)=>{
      const state={initial:true,theia:true,read_us,focused_before,focused_after:win.state?.focused===true,
        visible_editor:visibleBefore && visible(),
        changed:changed || first!==win.activeTextEditor,interrupted};
      const overlap=rustIndex.layoutOverlap(state);
      if (trace) trace.read=Object.freeze(state);
      return overlap;
    };
  }
  // Theia starts extension hosts while its own tabs are still being restored.
  // Observe the first editor and layout events before the only initial show.
  async function waitForLayout(current,initial,theia,draft=false,overlap=0,trace) {
    const win=vscode.window, listeners=[];
    let prior=win.activeTextEditor?.document,changed=false,interrupted=false,delay=0;
    const observe=editor=>{
      const doc=editor?.document;
      if ((doc && prior && doc!==prior) || doc?.isDirty) interrupted=true;
      if (doc) prior=doc;
    };
    try {
      listeners.push(win.onDidChangeActiveTextEditor(editor=>{changed=true;observe(editor);}));
      if (win.onDidChangeVisibleTextEditors)
        listeners.push(win.onDidChangeVisibleTextEditors(()=>{changed=true;}));
      observeInput(listeners,()=>prior,()=>{interrupted=true;});
      for (let round=0;round<=8;round++) {
        check();
        if (!current()) {
          if (draft) return null;
          throw new Error('WORKBENCH_SHOW_UNCONFIRMED');
        }
        observe(win.activeTextEditor);
        const decide=draft ? rustIndex.beforeDraft : rustIndex.beforeShow;
        const frame={initial,theia,round,changed,interrupted,focused:win.state?.focused===true};
        if (!draft && rustIndex.layoutOverlap) frame.empty=!win.activeTextEditor;
        const ms=decide(frame);
        if (trace) trace.rounds.push(layoutRound(win,frame,ms));
        if (ms===null && draft) return null;
        if (!ms) return delay;
        delay+=ms;
        if (delay>2500) throw new Error('WORKBENCH_FOCUS_UNAVAILABLE');
        changed=false;
        // The first budget starts with Core's authorized read. Later quiet
        // intervals always run in full, including after a tab change.
        const remaining=round===0 ? ms-overlap : ms;
        if (overlap && remaining<200) throw new Error('INVALID_WORKBENCH_REPLY');
        await new Promise(resolve=>setTimeout(resolve,remaining));
      }
      throw new Error('WORKBENCH_FOCUS_UNAVAILABLE');
    } finally { for (const listener of listeners) listener.dispose(); }
  }
  async function showRestored(document, options, sameUri, current, initial, overlap, trace) {
    const win=vscode.window, started=process.hrtime.bigint();
    const invalid='WORKBENCH_SHOW_UNCONFIRMED';
    const theia=vscode.env?.appName==='Theia IDE';
    const layout_ms=initial && rustIndex?.beforeShow && theia ?
      await waitForLayout(current,initial,theia,false,overlap,trace) : 0;
    const prior=win.activeTextEditor;
    let activity=false, requested=false, path='direct';
    const watches=[];
    const focused=()=>{
      check();
      const active=win.activeTextEditor?.document;
      if (!current() || document.isClosed || document.isDirty) throw new Error(invalid);
      if (sameUri(active) && active!==document)
        throw new Error(rustIndex?.restoreFocus?'WORKBENCH_MODEL_CHANGED':invalid);
      boundDocument(document.uri);
      return active===document ? document : undefined;
    };
    const observe=()=>{
      const visible=(win.visibleTextEditors??[]).filter(e=>sameUri(e.document));
      const tab=win.tabGroups?.activeTabGroup?.activeTab;
      return {initial,requested,interrupted:!!prior||activity,focused:win.state?.focused===true,
        selected:tab?.isActive===true && tab.isDirty===false && sameUri({uri:tab.input?.uri})===true,
        active:win.activeTextEditor?'other':'none',
        visible:visible.length===0?'none':visible.length===1 && visible[0].document===document?'target':'replaced'};
    };
    try {
      if (rustIndex?.restoreFocus && initial) {
        watches.push(win.onDidChangeActiveTextEditor(()=>{activity=true;}));
        if (win.onDidChangeWindowState) watches.push(win.onDidChangeWindowState(s=>{if (!s.focused) activity=true;}));
      }
      for (;;) {
        if (layout_ms && focused()) break;
        let shown;
        try {
          // Always pass the same open TextDocument. Never request another
          // URI or substitute a model returned by an unrelated editor.
          shown=await win.showTextDocument(document, options);
        } catch (error) {
          if (!error?.message?.startsWith('Failed to show text document ')) throw error;
        }
        if (focused()) break;
        if (!requested) path='deferred';
        try {
          await confirmRestore(fn=>win.onDidChangeActiveTextEditor(fn),focused,current,invalid,'FOCUS_TIMEOUT');
          if (!focused()) throw new Error(invalid);
          break;
        } catch (error) {
          if (error.message!=='FOCUS_TIMEOUT') throw error;
          if (focused()) break;
          if (!rustIndex?.restoreFocus) throw new Error(invalid);
          const focus=observe();
          // Categories only. Never retain document references, paths or contents.
          sourceAttempt=Object.freeze({layout_ms,overlap_ms:overlap,activity,had_editor:!!prior,
            same_editor:!!prior && prior===win.activeTextEditor,acknowledged:shown?.document===document});
          const decision=rustIndex.restoreFocus(focus);
          if (decision==='WORKBENCH_FOCUS_ELSEWHERE' && rustIndex.waitForFocus?.({
            focus,activity,acknowledged:shown?.document===document,
            prior_unchanged:!!prior && prior===win.activeTextEditor && prior.document?.isDirty===false &&
              prior.document.isClosed===false
          })) {
            // Passive only. Never reissue showTextDocument over a different active editor.
            await confirmRestore(fn=>win.onDidChangeActiveTextEditor(fn),focused,()=>{
              check();
              return current() && prior.document.isDirty===false && prior.document.isClosed===false;
            },invalid,decision);
            if (!focused()) throw new Error(invalid);
            break;
          }
          if (decision!=='activate') throw new Error(decision);
          if (requested) throw new Error(invalid);
          requested=true;
          path='refocused';
        }
      }
      lastSourceRestore=Object.freeze({path,layout_ms,elapsed_us:Math.max(1,Number((process.hrtime.bigint()-started)/1000n))});
    } finally {
      for (const watcher of watches) watcher.dispose();
    }
  }
  async function openSelection(token, isCurrent = () => true, restoring = false, initial = false, startup) {
    if (restoring) check(); else mutable();
    let record;
    try { record = sourceHandles.get(token); } catch { record = draftHandles.get(token); }
    if (!isCurrent()) return null;
    changed();
    const ticket = contextGeneration;
    const current = (...args) => ticket === contextGeneration && isCurrent(...args);
    if (record.kind === 'source') {
      const basename = `[${record.ref.snapshot.snapshot_id.slice(0, 12)}] ${posix.basename(record.ref.relative_path)}`;
      // Use the verified bytes before the editor normalizes BOM or newlines.
      let location;
      const onSource = rustIndex && record.handler ? transfer => {
        check();
        if (current() && sameSnapshot(selected, record.ref.snapshot)) {
          location = modules.locate(record.ref, transfer, record.handler, record.binding);
        }
      } : undefined;
      const prepared=startup?.prepared;
      if (prepared) {
        if (!initial || !restoring || record.ref!==prepared.ref) throw new Error('SOURCE_REF_MISMATCH');
        prepared.generation=ticket;
      }
      const uri = document({...record, basename, onSource, pending:prepared}, basename);
      let displayed = false;
      try {
        let document = await vscode.workspace.openTextDocument(uri); check();
        const sameUri=doc=>doc?.uri?.scheme===uri.scheme && doc.uri.authority===uri.authority &&
          doc.uri.path===uri.path && !doc.uri.query && !doc.uri.fragment;
        if (restoring && !document) {
          document=await confirmRestore(fn=>vscode.workspace.onDidOpenTextDocument(fn),
            ()=>vscode.workspace.textDocuments.find(sameUri),current,'WORKBENCH_OPEN_UNCONFIRMED');
          check();
        }
        if (!current()) {documents.delete(uri.authority); return null;}
        // A cached editor model that never consumed the verified text is not evidence of a reopen.
        if (prepared?.text!==undefined) throw new Error('WORKBENCH_OPEN_UNCONFIRMED');
        if (restoring && (!sameUri(document) || document.isClosed || document.isDirty))
          throw new Error('WORKBENCH_OPEN_UNCONFIRMED');
        const options = {preview:false};
        if (restoring && vscode.ViewColumn) options.viewColumn=vscode.ViewColumn.Active;
        if (record.position) {
          const line = record.position.line - 1;
          if (line < 0 || line >= document.lineCount) throw new Error('STALE_SEMANTIC_PAGE');
          // Core counts Unicode scalars. VS Code expects UTF-16 code units.
          const text = document.lineAt(line).text;
          let column = 1, offset = !line && text.startsWith('\ufeff') ? 1 : 0;
          while (column < record.position.column && offset < text.length) {
            offset += text.codePointAt(offset) > 0xffff ? 2 : 1;
            column++;
          }
          if (column !== record.position.column) throw new Error('STALE_SEMANTIC_PAGE');
          const literal = record.position.literal;
          if (literal !== undefined && !text.startsWith(literal,offset)) throw new Error('STALE_SEMANTIC_PAGE');
          options.selection = new vscode.Range(line, offset, line, offset + (literal?.length ?? 0));
        }
        if (record.handler) {
          const line = rustIndex ? location : modules.locate(record.ref, document.getText(), record.handler);
          if (line === undefined) throw new Error('INVALID_FORM_BINDING');
          options.selection = new vscode.Range(line, 0, line, 0);
        }
        if (restoring) {
          // Hand off to the layout/focus observers without an intervening await.
          const overlap=startup?.overlap() ?? 0;
          startup?.finishInput();
          const trace=startup?.trace;
          await showRestored(document,options,sameUri,current,initial,overlap,trace);
          check();
          boundDocument(document.uri);
          if (!current() || vscode.window.activeTextEditor?.document!==document || document.isClosed || document.isDirty)
            throw new Error('WORKBENCH_SHOW_UNCONFIRMED');
          if (trace) Object.freeze(trace.rounds);
          if (prepared) lastSourceRestore=Object.freeze({...lastSourceRestore,initial_read_us:prepared.read_us,
            layout_overlap_ms:overlap,...(trace && {layout_trace:Object.freeze(trace)})});
        } else await vscode.window.showTextDocument(document, options);
        displayed = true;
        check();
        if ((rustIndex?.reuseSource || client.semanticAvailable) && !document.isClosed && !document.isDirty &&
            Number.isSafeInteger(document.version) && documents.records.has(uri.authority)) {
          openedSources.set(document,{token:uri.authority,version:document.version});
        }
        if (!restoring && current([uri]) && sameSnapshot(selected, record.ref.snapshot)) {
          selection = {kind:'source', ref:record.ref}; await persist();
        }
      }
      catch (error) { if (!displayed) documents.delete(uri.authority); throw error; }
      return [uri];
    }
    if (!['draft', 'version'].includes(record.kind)) throw new Error('UNKNOWN_VIEW_HANDLE');
    if (!current()) return null;
    const saved = record.receipt, name = posix.basename(saved.source_ref.relative_path);
    const originalName = `[${saved.source_ref.snapshot.snapshot_id.slice(0, 12)}] ${name}`;
    const basename = `[v${saved.revision}] ${name}`;
    const original = document({kind: 'source', ref: saved.source_ref, basename: originalName}, originalName);
    let candidate, candidateOwned = false, displayed = false;
    try {
      const known = draftDocuments.get(JSON.stringify(saved));
      candidateOwned = !known || !documents.records.has(known.authority);
      candidate = draftUri(saved, basename);
      // Validate both documents before displaying the comparison.
      if (!current()) return null;
      await vscode.workspace.openTextDocument(original);
      check();
      if (!current()) return null;
      await vscode.workspace.openTextDocument(candidate);
      check();
      if (!current()) return null;
      const automatic=restoring && initial && vscode.env?.appName==='Theia IDE';
      const options={preview:false};
      if (automatic) {
        if (rustIndex?.beforeDraft) {
          const delay=await waitForLayout(current,initial,true,true);
          check();
          if (delay===null || !current()) return null;
          boundDocument(original);
          boundDocument(candidate);
        }
        options.preserveFocus=true;
      }
      await vscode.commands.executeCommand('vscode.diff', original, candidate,
        `${saved.title} · v${saved.revision} · ${saved.source_ref.snapshot.snapshot_id.slice(0, 12)}`, options);
      // A submitted display cannot be revoked when the caller later changes.
      displayed = true;
      check();
      if (current([original, candidate]) && selected) {
        if (restoring && initial) lastDraftRestore=automatic ? 'passive' : 'direct';
        if (!restoring) {
          selection = {kind:'draft', draft_id:saved.draft_id, revision:saved.revision}; await persist();
        }
        draftView.message = `Открыта версия ${saved.revision} · исходник ${saved.source_ref.snapshot.snapshot_id.slice(0, 12)}. Дерево: ${selected.snapshot_id.slice(0, 12)}.`;
      }
    } finally {
      if (!displayed) {
        documents.delete(original.authority);
        if (candidate && candidateOwned) {
          documents.delete(candidate.authority);
          const key = JSON.stringify(saved);
          if (draftDocuments.get(key)?.authority === candidate.authority) draftDocuments.delete(key);
        }
      }
    }
    return [original, candidate];
  }
  async function compareModules(node) {
    check();
    if (!client.sourceBatchAvailable) throw new Error('SOURCE_BATCH_UNAVAILABLE');
    const other = sourceHandles.get(node?.token);
    if (selection?.kind !== 'source') throw new Error('Откройте первый модуль в дереве снимка.');
    const refs = [selection.ref, other.ref];
    if (refs.some(ref => !sameSnapshot(selected, ref.snapshot))) throw new Error('SOURCE_REF_MISMATCH');
    if (refs[0].layer_id === refs[1].layer_id && refs[0].relative_path === refs[1].relative_path)
      throw new Error('Выберите другой модуль этого снимка.');
    const generation = contextGeneration;
    const current = () => {check(); return generation === contextGeneration;};
    const texts = await client.sourceBatch(refs);
    if (!current()) return null;
    const uris = [], buffers = [];
    let displayed = false;
    try {
      for (const [i,ref] of refs.entries()) {
        const basename = '[' + ref.layer_id + ' · ' + selected.snapshot_id.slice(0,12) + '] ' + posix.basename(ref.relative_path);
        const pending = {generation, text:texts[i]};
        buffers.push(pending);
        const uri = document({kind:'source', ref, basename, pending}, basename);
        uris.push(uri);
        await vscode.workspace.openTextDocument(uri);
        if (!current()) return null;
      }
      const title = refs.map(ref => ref.layer_id + '/' + ref.relative_path).join(' ↔ ');
      await vscode.commands.executeCommand('vscode.diff', uris[0], uris[1], title, {preview:false});
      displayed = true;
      check();
      return uris;
    } finally {
      for (const pending of buffers) delete pending.text;
      if (!displayed) for (const uri of uris) documents.delete(uri.authority);
    }
  }
  function register(name, callback) {
    subscribe(vscode.commands.registerCommand(name, async (...args) => {
      try { return await callback(...args); }
      catch (error) {
        const message = error.message === 'WORKBENCH_STATE_CONFLICT' ? conflictMessage :
          error.message === 'SNAPSHOT_REQUIRED' ? 'Для поиска сначала откройте снимок или перечитайте сохранённый рабочий контекст.' :
          error.message === 'WORKBENCH_RELOAD_IN_PROGRESS' ? 'Дождитесь загрузки рабочего контекста.' : error.message;
        void vscode.window.showErrorMessage('Рентген: ' + message);
        throw error;
      }
    }));
  }
  register('rentgen.openSelection', token => openSelection(token));
  register('rentgen.compareModules', compareModules);
  const semantic = semanticView(vscode, client, () => {
    check();
    return {snapshot:selected, generation:contextGeneration, source:selection?.kind === 'source' ? selection.ref : null};
  }, async (ref, {line, column, literal}, ensureOrigin) => {
    if (!sameSnapshot(selected, ref.snapshot)) throw new Error('SOURCE_REF_MISMATCH');
    const token = sourceHandles.add({kind:'source', ref, position:{line, column, literal}});
    // Keep the origin current through source delivery. Showing the result changes focus by design.
    const current = shown => { if (!shown) ensureOrigin?.(); return true; };
    try {return await openSelection(token, current);}
    finally {sourceHandles.delete(token);}
  });
  register('rentgen.semanticSearch', () => semantic.search());
  register('rentgen.referencesFromSelection', async () => {
    mutable();
    const win = vscode.window;
    const editor = win.activeTextEditor, doc = editor?.document;
    if (!client.semanticAvailable) throw new Error('SEMANTIC_MODULE_UNAVAILABLE');
    if (readBlocked || doc?.uri.scheme !== 'rentgen-view' || doc.isDirty || doc.isClosed)
      throw new Error('Откройте модуль BSL из снимка проекта.');
    const record = boundDocument(doc.uri), opened = openedSources.get(doc);
    if (!opened || opened.token !== doc.uri.authority || opened.version !== doc.version ||
        record.kind !== 'source' || !/\.bsl$/iu.test(record.ref.relative_path) ||
        !sameSnapshot(selected, record.ref.snapshot)) throw new Error('SOURCE_REF_MISMATCH');
    if (editor.selections.length !== 1) throw new Error('Оставьте одно выделение в модуле.');
    const range = editor.selection;
    const stillSelected = next => next.isReversed === range.isReversed && range.isEqual(next);
    let displaced = false;
    const watch = win.onDidChangeActiveTextEditor(next => {if (next !== editor) displaced = true;});
    const move = win.onDidChangeTextEditorSelection(event => {
      if (event.textEditor === editor && (event.selections.length !== 1 || !stillSelected(event.selections[0])))
        displaced = true;
    });
    try {
      return await semantic.search({doc, range, ensureOrigin() {
        mutable();
        if (displaced || editor !== win.activeTextEditor || editor.document !== doc || doc.isClosed ||
            doc.isDirty || doc.version !== opened.version || openedSources.get(doc) !== opened ||
            editor.selections.length !== 1 || !stillSelected(editor.selection) || readBlocked ||
            !sameSnapshot(selected, record.ref.snapshot) || documents.records.get(opened.token) !== record)
          throw new Error('STALE_SEMANTIC_PAGE');
      }});
    } finally {
      move.dispose();
      watch.dispose();
    }
  });
  // At most one small return point per live editor. Two split views of the
  // same document must never consume each other's selection.
  const componentOrigins=new WeakMap();
  async function navigateComponent(back) {
    mutable();
    const editor=vscode.window.activeTextEditor, doc=editor?.document;
    const editing=doc?.uri.scheme==='file' && !!editRevision && !!rustIndex?.attachmentEdit;
    if (!doc || doc.isClosed || (!editing && (!rustIndex?.attachment || doc.uri.scheme!=='rentgen-view' || doc.isDirty)))
      throw new Error('Откройте исходный модуль BSL из снимка проекта или рабочую копию Рентгена.');
    if (editing && (readBlocked || doc.uri.query || doc.uri.fragment || !selected))
      throw new Error('UNKNOWN_EDIT_DOCUMENT');
    if (editor.selections?.length>1)
      throw new Error('Для перехода к компоненте и обратно оставьте один курсор.');
    const record=editing ? undefined : boundDocument(doc.uri);
    const opened=editing ? doc : openedSources.get(doc);
    if (!editing && (record.kind!=='source' || !opened || opened.token!==doc.uri.authority || opened.version!==doc.version ||
        !record.ref.relative_path.endsWith('.bsl') ||
        !sameSnapshot(selected,record.ref.snapshot))) throw new Error('SOURCE_REF_MISMATCH');
    const version=doc.version, dirty=doc.isDirty, generation=contextGeneration;
    const point=({line,character})=>({line,character});
    const selection=()=>({anchor:point(editor.selection.anchor??editor.selection.active),active:point(editor.selection.active)});
    const current=selection(), origin=componentOrigins.get(editor);
    if (back && ((!editing && !rustIndex.attachmentReturn) || !origin || origin.generation!==generation ||
        origin.opened!==opened || (editing && !origin.mark)))
      throw new Error('Сначала перейдите к подключению из вызова метода в этом редакторе.');
    let target, displaced=false;
    const watch=vscode.window.onDidChangeActiveTextEditor?.(next=>{if(next!==editor) displaced=true;});
    const focus=vscode.window.onDidChangeWindowState?.(next=>{if(!next.focused) displaced=true;});
    try {
      if (editing) {
        const revision=await editRevision();
        mutable();
        if (!revision || readBlocked || !sameSnapshot(selected,revision.source_ref.snapshot))
          throw new Error('SOURCE_REF_MISMATCH');
        if (displaced || doc.isClosed || doc.version!==version || dirty!==doc.isDirty ||
            generation!==contextGeneration || vscode.window.activeTextEditor!==editor)
          throw new Error('EDIT_BUFFER_CHANGED');
        target=rustIndex.attachmentEdit({revision,version,original:back ? origin.original : current,
          back:back ? {mark:origin.mark,current} : undefined},doc.getText());
      } else {
        const visible_bom=doc.lineAt(0).text.startsWith('\ufeff');
        await client.source(record.ref, transfer=>{
          check();
          target=back ? rustIndex.attachmentReturn(record.ref,transfer,{original:origin.original,current,visible_bom})
            : rustIndex.attachment(record.ref,transfer,{...current.active,visible_bom});
        });
      }
    } finally { watch?.dispose();focus?.dispose(); }
    mutable();
    if (displaced || vscode.window.activeTextEditor!==editor || doc!==editor.document ||
        doc.isClosed || doc.isDirty!==dirty || version!==doc.version || generation!==contextGeneration ||
        editor.selections?.length>1 || !isDeepStrictEqual(current,selection()) || componentOrigins.get(editor)!==origin ||
        (!editing && (openedSources.get(doc)!==opened || record!==boundDocument(doc.uri)))) throw new Error('STALE_SEMANTIC_PAGE');
    if (target===undefined) throw new Error('INVALID_SOURCE_TRANSFER');
    if (back) {
      const {anchor,active}=target;
      for (const p of [anchor,active]) {
        if (p.line>=doc.lineCount || p.character>doc.lineAt(p.line).text.length)
          throw new Error('STALE_SEMANTIC_PAGE');
      }
      const range=new vscode.Selection(anchor.line,anchor.character,active.line,active.character);
      editor.selection=range;
      editor.revealRange(range);
      componentOrigins.delete(editor);
      return;
    }
    if (target===null) {
      vscode.window.setStatusBarMessage('Рентген. Для метода под курсором прямое подключение не найдено.',7000);
      return;
    }
    const end=target.character+target.keyword.length;
    if (target.line>=doc.lineCount || doc.lineAt(target.line).text.slice(target.character,end)!==target.keyword)
      throw new Error('STALE_SEMANTIC_PAGE');
    const range=new vscode.Selection(target.line,target.character,target.line,end);
    editor.selection=range;
    editor.revealRange(range);
    if (editing || rustIndex.attachmentReturn)
      componentOrigins.set(editor,{opened,generation,original:current,mark:target.edit_mark});
    vscode.window.setStatusBarMessage((editing?'Рентген. По тексту рабочей копии. ':'Рентген. ')+'Макет '+target.template+'. Возможные типы '+
      target.candidates.join(', ')+'. Загрузка компоненты на платформе не подтверждена.',10000);
  }
  register('rentgen.revealAttachment',()=>navigateComponent(false));
  register('rentgen.returnToComponentCall',()=>navigateComponent(true));
  register('rentgen.refreshSources', refreshSources);
  register('rentgen.selectSnapshot', selectSnapshot);
  register('rentgen.refreshDrafts', () => refreshDrafts());
  register('rentgen.moreSources', async () => { await loadSources(true); sourceEvents.fire(); });
  register('rentgen.moreDrafts', async () => { await loadDrafts(true); draftEvents.fire(); });
  register('rentgen.moreHistory', async token => { await loadHistory(token, true); draftEvents.fire(); });
  register('rentgen.searchSources', async () => {
    const value = await vscode.window.showInputBox({title: 'Найти модуль в текущем снимке', prompt: 'Часть пути. Пустая строка снимает фильтр.', value: query,
      validateInput: input => [...input].length > 256 || /[\p{Cc}\p{Cf}\p{Cs}]/u.test(input) ? 'До 256 символов без управляющих знаков' : undefined});
    if (value !== undefined) await search(value);
  });
  register('rentgen.draftStatus', async () => {
    const choice = await vscode.window.showQuickPick([{label: 'Активные', status: 'active'}, {label: 'Архив', status: 'archived'}], {title: 'Показать черновики'});
    if (choice) refreshDrafts(choice.status);
  });
  async function recheckActive(doc, ref, current, direct=false) {
    const opened = openedSources.get(doc);
    if (!rustIndex?.reuseSource || !opened || doc.isClosed || opened.token!==doc.uri.authority ||
        !documents.records.has(opened.token) || !Number.isSafeInteger(doc.version)) return false;
    const record=boundDocument(doc.uri);
    if (!rustIndex.reuseSource({snapshot:selected, requested:ref, displayed:record.ref,
      opened_version:opened.version, current_version:doc.version})) return false;
    const started=process.hrtime.bigint(), ticket=contextGeneration;
    let displaced=false;
    const watch=vscode.window.onDidChangeActiveTextEditor?.(editor=>{
      if (editor?.document!==doc) displaced=true;
    });
    try {
      // source() verifies the complete reference, size and raw hash again.
      await client.source(ref);
      check();
      if (!current() || ticket!==contextGeneration || displaced || doc.isClosed ||
          doc.version!==opened.version || vscode.window.activeTextEditor?.document!==doc ||
          openedSources.get(doc)!==opened || boundDocument(doc.uri)!==record)
        throw new Error('WORKBENCH_SHOW_UNCONFIRMED');
      lastSourceRestore=Object.freeze({path:'retained',layout_ms:0,direct,
        elapsed_us:Math.max(1,Number((process.hrtime.bigint()-started)/1000n))});
      return true;
    } finally { watch?.dispose(); }
  }
  async function restore(explicit) {
    check();
    const prior=vscode.window.activeTextEditor?.document;
    lastSourceRestore=undefined;
    lastDraftRestore=undefined;
    sourceAttempt=undefined;
    const generation = ++selectionGeneration;
    const watches=[];
    const finishInput=()=>{for (const watch of watches.splice(0)) watch.dispose();};
    let prepared, layout, trace, interrupted=false;
    try {
      if (!explicit && rustIndex?.initialSource)
        observeInput(watches,()=>vscode.window.activeTextEditor?.document,()=>{interrupted=true;});
      const saved = workbench ? await (explicit ? workbench.reload() : workbench.load()) : null; check();
      if (generation !== selectionGeneration) return;
      if (saved === null && !explicit) return refreshSources();
      const current = () => generation === selectionGeneration && trusted() && !disposed && !vscode.window.activeTextEditor?.document?.isDirty;
      // Only an unchanged, live selection may replace the preliminary list
      // with a full authorized source read. Never retry a failed read here.
      const repeated=explicit && !readBlocked && contextError===undefined && prior &&
        current() && prior===vscode.window.activeTextEditor?.document &&
        selection?.kind==='source' && saved?.selection?.kind==='source' &&
        selected && saved.snapshot && rustIndex?.reuseSource && rustIndex.repeatSource?.(
          {snapshot:selected,query,source:selection.ref},
          {snapshot:saved.snapshot,query:saved.query,source:saved.selection.ref}
        ) && await recheckActive(prior,saved.selection.ref,current,true);
      let head;
      if (!saved?.snapshot) head = await client.head();
      else if (!explicit && !readBlocked && contextError===undefined && saved.selection?.kind==='source' &&
          rustIndex?.initialSource?.({snapshot:saved.snapshot,query:saved.query,source:saved.selection.ref})) {
        // Authorize the historical file before publishing any selection. Pass the
        // checked text once to the private provider, never to a command argument.
        if (/^reload-(?:[0-9]|1[01])$/.test(layoutTrial) && vscode.env?.appName==='Theia IDE' &&
            vscode.extensions?.getExtension?.('rentgen-verification.editor-workbench-acceptance'))
          trace={rounds:[]};
        layout=observeLayout(watches,()=>{interrupted=true;},trace);
        const ref=saved.selection.ref, stamp=contextGeneration, start=process.hrtime.bigint();
        prepared={ref,text:await client.source(ref),read_us:Math.max(1,Number((process.hrtime.bigint()-start)/1000n))};
        check();
        if (generation!==selectionGeneration) return;
        if (stamp!==contextGeneration) throw new Error('WORKBENCH_OPEN_UNCONFIRMED');
        if (typeof prepared.text!=='string') throw new Error('INVALID_SOURCE_TRANSFER');
      }
      else if (!repeated) await client.sources(saved.snapshot, {query:saved.query});
      check(); if (generation !== selectionGeneration) return;
      const target = saved === null ? head.snapshot : saved.snapshot;
      if (!sameSnapshot(selected,target)) rustIndex?.resetHandles();
      selected = target; query = saved?.query ?? ''; selection = saved?.selection ?? null;
      resumeReads();
      sourceHandles.clear(); sources.reset(); sourceDescription(); sourceEvents.fire(); changed();
      if (repeated) return;
      if (selection?.kind === 'source') {
        const active=vscode.window.activeTextEditor?.document;
        if (active?.isDirty || (explicit && active!==prior) ||
            (prepared && (interrupted || (layout && prior && active!==prior)))) {
          // Reauthorize even when display is deferred. The selected source
          // may be outside the first page or the saved filter.
          if (!prepared) await client.source(selection.ref);
          check();
        } else if (!explicit || !await recheckActive(active,selection.ref,current)) {
          const token = row('source', {ref:selection.ref}, sourceHandles).token;
          const live=prepared ? ()=>current() && !interrupted : current;
          const overlap=()=>layout?.(prepared.read_us,interrupted);
          await openSelection(token, live, true, !explicit, prepared ? {prepared,finishInput,overlap,trace} : undefined);
        }
      } else if (selection?.kind === 'draft') {
        const savedDraft = await client.draft(selection.draft_id, selection.revision); check();
        if (!explicit) lastDraftRestore='deferred';
        if (current()) await showDraft(savedDraft.receipt, current, true, !explicit);
      }
    } catch (error) {
      if (generation === selectionGeneration) unavailable(error);
      throw error;
    } finally {
      if (prepared) delete prepared.text;
      finishInput();
    }
  }
  async function initialize() {
    try {await restore(false);}
    catch (error) {
      contextError ??= error.message;
      throw error;
    }
  }
  async function showDraft(receipt, isCurrent, restoring = false, initial = false) {
    const token = row('version', {receipt}, draftHandles).token;
    try { return await openSelection(token, isCurrent, restoring, initial); }
    finally { draftHandles.delete(token); }
  }
  register('rentgen.reloadWorkbench', async () => {
    mutable();
    reloading = true;
    try {
      changed();
      await restore(true);
      check();
      if (readBlocked) throw new Error('PROJECT_ACCESS_UNAVAILABLE');
      await vscode.commands.executeCommand('setContext','rentgen.ready',true);
      return selected;
    } finally { reloading = false; }
  });
  register('rentgen.resetWorkbench', async () => {
    mutable();
    reloading = true;
    try {
      changed();
      await applyHead(true);
      check();
      if (readBlocked) throw new Error('PROJECT_ACCESS_UNAVAILABLE');
      await vscode.commands.executeCommand('setContext','rentgen.ready',true);
      return selected;
    } finally { reloading = false; }
  });
  subscribe({dispose() { disposed = true; modules.clear(); selectionGeneration++; sourceHandles.clear(); draftHandles.clear(); documents.clear(); draftDocuments.clear(); histories.clear(); sources.reset(); drafts.reset(); }});
  refreshDrafts(); sourceDescription();
  // Read-only automation API uses the same providers and minted command handles.
  const api = Object.freeze({initialize, refreshSources, selectSnapshot, refreshDrafts, search, sources: loadSources, drafts: loadDrafts, history: loadHistory,
    workbenchError:() => contextError,
    sourceRestoreStatus:() => lastSourceRestore,
    draftRestoreStatus:() => lastDraftRestore,
    sourceRestoreAttempt:() => sourceAttempt,
    semanticPage:semantic.semanticPage, openSemantic:semantic.openSemantic, openUnlinked:semantic.openUnlinked,
    selectedSnapshot() {check(); return selected ? Object.freeze({...selected}) : null;},
    contextVersion() {check(); return contextGeneration;},
    revisionBinding(uri) {
      const record = boundDocument(uri);
      const receipt = record.kind === 'source' ? null : record.receipt;
      return {ref:sourceRef(receipt?.source_ref ?? record.ref,projectId),receipt:receipt && structuredClone(receipt)};
    },
    workbenchSnapshot() {
      check();
      const savedSelection = !selection ? null : selection.kind === 'source' ?
        Object.freeze({kind:'source', ref:sourceRef(selection.ref, selected.project_id)}) :
        Object.freeze({kind:'draft', draft_id:selection.draft_id, revision:selection.revision});
      return Object.freeze({snapshot:api.selectedSnapshot(), query, selection:savedSelection});
    },
    onDidChangeContext:contextEvents.event,
    registerSource(ref, handler = null, binding = null) {
      check(); if (!selected) throw new Error('SNAPSHOT_REQUIRED');
      ref = sourceRef(ref, selected.project_id);
      if (!sameSnapshot(selected, ref.snapshot)) throw new Error('SOURCE_REF_MISMATCH');
      if (!handler) return row('source', {ref}, sourceHandles);
      if (rustIndex) {
        const owner = sourceRef(binding?.owner, selected.project_id);
        const form = sourceRef(binding?.form, selected.project_id);
        binding = Object.freeze({owner, form, events:Object.freeze([...binding.events])});
      }
      const token = sourceHandles.add({kind:'source', ref, handler, binding});
      return Object.freeze({kind:'source', ref, handler, token});
    },
    async openSourceRef(ref) {const value = api.registerSource(ref); return openSelection(value.token);},
    async draftDocument(receipt) {
      check();
      if (readBlocked) throw new Error('PROJECT_ACCESS_UNAVAILABLE');
      const generation = readGeneration();
      const result = await client.draft(receipt.draft_id, receipt.revision); check();
      if (generation !== readGeneration()) throw new Error('PROJECT_ACCESS_UNAVAILABLE');
      if (!isDeepStrictEqual(result.receipt, receipt)) throw new Error('DRAFT_REVISION_MISMATCH');
      const basename = `[v${receipt.revision}] ${posix.basename(receipt.source_ref.relative_path)}`;
      const uri = draftUri(receipt, basename);
      const bytes = Buffer.from(result.text, 'utf8');
      return {uri, text:result.text, receipt:result.receipt,
        rawSha256:createHash('sha256').update(bytes).digest('hex'), sizeBytes:bytes.length};
    },
    selectedSource(token) { const record = sourceHandles.get(token); if (record.kind !== 'source') throw new Error('UNKNOWN_VIEW_HANDLE'); return record.ref; },
    selectedDraft(token) { const record = draftHandles.get(token); if (!['draft','version'].includes(record.kind)) throw new Error('UNKNOWN_VIEW_HANDLE'); return record.receipt; },
    async openDraft(receipt, isCurrent = () => true) {
      return showDraft(receipt, isCurrent);
    },
  });
  return api;
}
module.exports = { createViews };
