'use strict';
// Only installed demos. Neither the command nor launch.json can choose a file,
// executable, environment, task, adapter server or debug console expression.
const vscode = require('vscode');
const {createHash, randomUUID} = require('node:crypto');
const {constants} = require('node:fs');
const fs = require('node:fs/promises');
const path = require('node:path');
const {debug, workspace} = vscode;

const ID = 'rentgen.expense-debug';
const COMMAND = 'rentgenExpense.debugDemo';
const SAVED = ['rentgenExpense.debugSave1', 'rentgenExpense.debugSave2'];
const HISTORY = [...SAVED, 'rentgenExpense.debugSnapshot'];
const TYPE = 'rentgen-expense';
const PLATFORM = process.platform + '-' + process.arch;
const WINDOWS = PLATFORM === 'win32-x64';
const CLI = path.join(__dirname, 'bin', WINDOWS ? 'rentgen-expense.exe' : 'rentgen-expense');
const SECOND = path.join(__dirname, 'bin', WINDOWS ? 'rentgen-expense-2.exe' : 'rentgen-expense-2');
const SNAPSHOT = path.join(__dirname, 'bin', WINDOWS ? 'rentgen-expense-snapshot.exe' : 'rentgen-expense-snapshot');
const SCENARIO = path.join(__dirname, 'data', 'expense.json');
const HASH = /^[a-f0-9]{64}$/;
const sha = bytes => createHash('sha256').update(bytes).digest('hex');

const UNSUPPORTED = 'Установите расширение для своей системы. Поддерживаются настольные версии для Linux x64 и Windows x64.';
const EMPTY = 'Откройте новое доверенное локальное окно без папки и рабочей области и повторите команду.';
const BUSY = 'Дождитесь завершения текущей отладки или остановите её перед новым запуском.';
const COMMAND_ONLY = 'Запустите «Отладить учебную расходную накладную» из палитры команд без параметров.';
const INVALID = 'Не удалось проверить файлы отладчика. Переустановите исходный VSIX для своей системы.';
const FAILED = 'Не удалось начать отладку учебной накладной. Повторите команду в новом пустом окне.';

function check(ok) {
  if (!ok) throw new Error(INVALID);
}

function ownPath(value) {
  // file: URIs may lowercase the drive letter. Preserve the exact rest of
  // the path, including case-sensitive directories on Windows.
  if (typeof value !== 'string') return false;
  if (!WINDOWS) return value === __dirname;
  return /^[a-z]:\\/i.test(__dirname) && value.slice(1) === __dirname.slice(1) &&
    value.charAt(0).toLowerCase() === __dirname.charAt(0).toLowerCase();
}

function installed(context) {
  return context.extensionMode === vscode.ExtensionMode.Production && context.extension.id === ID &&
    context.extension.packageJSON.version === '0.0.1' && ownPath(context.extensionPath) &&
    context.extensionUri.scheme === 'file' && !context.extensionUri.authority &&
    ownPath(context.extensionUri.fsPath);
}

async function directory(dir) {
  check((await fs.lstat(dir)).isDirectory() && path.relative(dir, await fs.realpath(dir)) === '');
}

// Reject a link, alias or special file before opening. Check the opened file
// and the name again after a bounded read, including one byte for growth.
async function read(file, limit) {
  const info = await fs.lstat(file, {bigint:true});
  check(info.isFile() && info.nlink === 1n && info.size > 0n && info.size <= BigInt(limit));
  const same = stat => stat.isFile() && stat.nlink === 1n && stat.dev === info.dev &&
    stat.ino === info.ino && stat.mode === info.mode && stat.size === info.size &&
    stat.mtimeNs === info.mtimeNs;
  const flags = WINDOWS ? constants.O_RDONLY : constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK;
  const handle = await fs.open(file, flags);
  try {
    check(same(await handle.stat({bigint:true})));
    const data = Buffer.alloc(Number(info.size) + 1);
    let offset = 0;
    while (offset < data.length) {
      const {bytesRead} = await handle.read(data, offset, data.length - offset, offset);
      if (!bytesRead) break;
      offset += bytesRead;
    }
    check(offset === data.length - 1 && same(await fs.lstat(file, {bigint:true})));
    return data.subarray(0, offset);
  } finally {
    await handle.close();
  }
}

async function manifest(schema) {
  await directory(__dirname);
  const bytes = await read(path.join(__dirname, 'inputs.json'), 4096);
  const text = bytes.toString('utf8');
  const value = JSON.parse(text);
  const fields = ['cli_sha256','scenario_sha256','source_sha256'];
  // Each variant has a flat, closed set of colon-free values. An extra
  // separator catches duplicate properties hidden by JSON.parse.
  if (schema !== 1) fields.push('build_inputs_id', 'second_cli_sha256', 'second_build_inputs_id');
  if (schema === 3) fields.push('snapshot_cli_sha256', 'snapshot_source_sha256', 'snapshot_build_inputs_id');
  check(value?.schema === schema && typeof value.platform === 'string' &&
    Object.keys(value).length === fields.length + 2 && text.split(':').length === fields.length + 3 &&
    fields.every(key => typeof value[key] === 'string' && value[key].length === 64 && HASH.test(value[key])));
  if (schema !== 1) check((WINDOWS || PLATFORM === 'linux-x64') && value.platform === PLATFORM &&
    value.cli_sha256 !== value.second_cli_sha256 && value.build_inputs_id !== value.second_build_inputs_id);
  if (schema === 3) check(value.snapshot_source_sha256 !== value.source_sha256 &&
    ![value.cli_sha256, value.second_cli_sha256].includes(value.snapshot_cli_sha256) &&
    ![value.build_inputs_id, value.second_build_inputs_id].includes(value.snapshot_build_inputs_id));
  return Object.freeze({...value, digest:sha(bytes)});
}

async function verify(pins) {
  check((await manifest(pins.schema)).digest === pins.digest);
  await directory(path.dirname(SCENARIO));
  check(sha(await read(SCENARIO, 256 * 1024)) === pins.scenario_sha256);
  await directory(path.dirname(CLI));
  if (!WINDOWS) await fs.access(CLI, constants.X_OK);
  check(sha(await read(CLI, 64 * 1024 * 1024)) === pins.cli_sha256);
  if (pins.schema !== 1) {
    if (!WINDOWS) await fs.access(SECOND, constants.X_OK);
    check(sha(await read(SECOND, 64 * 1024 * 1024)) === pins.second_cli_sha256);
  }
  if (pins.schema === 3) {
    if (!WINDOWS) await fs.access(SNAPSHOT, constants.X_OK);
    check(sha(await read(SNAPSHOT, 64 * 1024 * 1024)) === pins.snapshot_cli_sha256);
  }
}

// The workbench may attach internal metadata. No user launch options survive
// resolution. The one-time command token is removed before the DAP launch.
function matches(config, expected) {
  return config && Object.keys(expected).every(key => config[key] === expected[key]) &&
    Object.keys(config).every(key => Object.hasOwn(expected, key) ||
      ['__sessionId','__configurationTarget','__origin'].includes(key) ||
      (key === 'noDebug' && config[key] === false));
}

function refused(text) {
  void vscode.window.showErrorMessage(text);
  return false;
}

function cancel(start) {
  if (!start) return;
  start.cancelled = true;
  start.notify?.();
}

// A positive startDebugging reply and the asynchronous descriptor factory
// and the session event may arrive in any order. Only wait for a launch authorized by
// this command. Losing the window or session immediately revokes the grant.
function waitForDescriptor(start) {
  return new Promise(resolve => {
    const timer = setTimeout(() => cancel(start), 8000);
    start.notify = () => {
      clearTimeout(timer);
      delete start.notify;
      resolve();
    };
  });
}

exports.activate = async context => {
  const add = item => context.subscriptions.push(item);
  const sessions = new Set();
  let pending, running, disposed = false;
  const supported = (WINDOWS || PLATFORM === 'linux-x64') && installed(context);
  // Bind inputs.json once per activation, then recheck it at both boundaries.
  const commands = context.extension?.packageJSON?.contributes?.commands;
  const declares = ids => Array.isArray(commands) && commands.length === ids.length &&
    ids.every((id, i) => commands[i]?.command === id);
  const variants = declares(HISTORY) ? HISTORY : declares(SAVED) ? SAVED : [COMMAND];
  const paired = variants.length > 1;
  const pins = supported ? await manifest(variants.length).catch(() => undefined) : undefined;

  function blocked(ownId) {
    if (!supported || (pins && pins.platform !== PLATFORM) || vscode.env.uiKind !== vscode.UIKind.Desktop)
      return UNSUPPORTED;
    if (disposed || workspace.isTrusted !== true || vscode.env.remoteName ||
        workspace.workspaceFile || workspace.workspaceFolders?.length) return EMPTY;
    if (!pins) return INVALID;
    if ([...sessions, debug.activeDebugSession?.id, debug.activeStackItem?.session.id]
      .some(id => id && id !== ownId)) return BUSY;
  }

  function belongs(start, session) {
    return start && !start.cancelled && session.type === TYPE && !session.workspaceFolder &&
      !session.parentSession && session.id && (!start.id || start.id === session.id) &&
      matches(session.configuration, start.config);
  }

  function stopOwned(start) {
    if (!start?.session || start.stopping || start.ended) return;
    start.stopping = true;
    void Promise.resolve(debug.stopDebugging(start.session)).catch(() => refused(FAILED));
  }

  // Workbench debug documents can be unavailable during a cold launch.
  // Only retry resolution of this exact URI. A returned document, even a bad
  // one, goes through verification exactly once. Never retry a display request.
  async function openEntry(uri, current) {
    for (const delay of [0, 80, 160, 320, 640, 1000, 1000, 1000, 1000]) {
      if (delay) await new Promise(resolve => setTimeout(resolve, delay));
      if (!current()) return;
      try {
        return await workspace.openTextDocument(uri);
      } catch {
        if (!current()) return;
      }
    }
    throw new Error(FAILED);
  }

  // The show RPC can finish before the host announces the active editor.
  // Wait for that one editor only. A conflicting event ends this attempt
  // even if the user switches back before the next turn of the event loop.
  async function waitForEditor(shown, current, start) {
    const subscriptions = [];
    let timer;
    try {
      return await new Promise((resolve, reject) => {
        const checkFrame = () => { if (!current()) resolve(false); };
        subscriptions.push(debug.onDidChangeActiveStackItem(checkFrame));
        subscriptions.push(debug.onDidChangeActiveDebugSession(checkFrame));
        subscriptions.push(vscode.window.onDidChangeActiveTextEditor(editor => {
          if (editor) resolve(editor === shown);
        }));
        subscriptions.push(vscode.window.onDidChangeTextEditorSelection(event => {
          if (event.textEditor === shown && event.kind !== undefined) resolve(false);
        }));
        timer = setTimeout(() => {
          start.entryStage = 'ACTIVATION_TIMEOUT';
          reject(new Error(FAILED));
        }, 1500);
      });
    } finally {
      clearTimeout(timer);
      for (const item of subscriptions) item.dispose();
    }
  }

  // A stopped frame also asks the workbench to open its source. A TabInputText
  // can arrive before there is a visible TextEditor. Let that opening finish
  // before resolving the model ourselves or sending a second editor request.
  async function resolveEntry(start, same, current, uri) {
    const {window} = vscode;
    const groups = window.tabGroups;
    const find = input => workspace.textDocuments?.find(d =>
      !d.isClosed && same(d.uri) && d.uri.path === input.path);
    if (!groups) {
      start.entryStage = 'OPEN';
      return {doc:find(uri) ?? await openEntry(uri, current)};
    }
    const listeners = [];
    let timer, target, candidate, cancelled = false, ready;
    const waiting = new Promise(resolve => { ready = resolve; });
    const matches = tab => tab?.input instanceof vscode.TabInputText && same(tab.input.uri);
    function abandon() {
      if (cancelled) return;
      cancelled = true;
      start.entryStage = 'TAB_CHANGED';
      start.entrySeen = true;
      ready();
    }
    function inspect(last = false) {
      if (cancelled) return;
      if (!current()) {
        cancelled = true;
        return ready();
      }
      const tab = groups.activeTabGroup.activeTab;
      const editor = window.activeTextEditor;
      if (target && tab !== target) return abandon();
      // A tab can be reported as opened one event before it becomes active.
      // Never activate a background tab ourselves or pick among duplicates.
      const tabs = groups.all.flatMap(g => g.tabs.filter(matches));
      if (tabs.length > 1 || (candidate && tabs[0] !== candidate)) return abandon();
      candidate = tabs[0];
      if (matches(tab)) {
        if (candidate !== tab) return abandon();
        target = tab;
      } else if (tab && tab !== start.previousTab) return abandon();
      if (editor && !same(editor.document.uri) && editor !== start.previousEditor) return abandon();
      if (candidate && !target) {
        if (last) abandon();
        return;
      }
      if (last || same(editor?.document.uri)) ready();
    }
    const update = () => inspect();
    const stillHere = () => {
      inspect();
      return !cancelled;
    };
    start.entryStage = 'WAIT_TAB';
    try {
      listeners.push(groups.onDidChangeTabGroups(update));
      listeners.push(groups.onDidChangeTabs(event => {
        if (candidate && event.closed.includes(candidate)) abandon();
        else inspect();
      }));
      listeners.push(window.onDidChangeActiveTextEditor(update));
      listeners.push(window.onDidChangeTextEditorSelection(event => {
        if (event.kind !== undefined && same(event.textEditor.document.uri)) abandon();
      }));
      listeners.push(debug.onDidChangeActiveStackItem(update));
      listeners.push(debug.onDidChangeActiveDebugSession(update));
      timer = setTimeout(() => inspect(true), 600);
      inspect();
      await waiting;
      clearTimeout(timer);
      if (!stillHere()) return;
      // Keep listening during asynchronous model resolution. A switch away
      // and back must not be hidden by the final activeTab value.
      const input = target?.input.uri ?? uri;
      start.entryStage = 'OPEN';
      const doc = find(input) ?? await openEntry(input, stillHere);
      inspect(true);
      if (cancelled || !doc) return;
      if (target && target.input.uri.path !== doc.uri.path) return abandon();
      return {doc, tab:target, column:target && groups.activeTabGroup.viewColumn};
    } finally {
      clearTimeout(timer);
      for (const item of listeners) item.dispose();
    }
  }

  // Compare the host's complete message for this document locally. The
  // observer sees only a fixed code and the state at rejection, never a URI.
  function rejectedShow(error, doc, previousTab) {
    let stage = 'SHOW_REJECTED';
    try {
      const message = error?.message;
      if (typeof message !== 'string') return stage;
      const uri = doc.uri.toString();
      const prefix = 'Could NOT open editor for "' + uri + '"';
      if (message === prefix + '.') stage = 'NO_PANE';
      else if (message === prefix + ' because another editor opened in the meantime.') stage = 'LOST_EDITOR';
      else return stage;

      const {window} = vscode;
      const tab = window.tabGroups?.activeTabGroup?.activeTab;
      if (tab && tab !== previousTab &&
          !(tab.input instanceof vscode.TabInputText && tab.input.uri.toString() === uri)) return stage + '_AWAY';
      if (window.visibleTextEditors?.some(editor => editor.document === doc)) return stage + '_VISIBLE';
      if (window.state?.focused === false) return stage + '_BLUR';
    } catch {
      // A missing diagnostic must not replace the original failure.
    }
    return stage;
  }

  function sourceAddress(session, source) {
    const uri = debug.asDebugSourceUri(source, session);
    const same = value => value?.scheme === 'debug' && !value.authority && !value.fragment &&
      (value.path === source.name || value.path === '/' + source.name) &&
      value.query === 'session=' + session.id + '&ref=1';
    check(same(uri));
    return {uri, same};
  }

  function verifyModel(start, doc, same) {
    check(same(doc.uri) && !doc.isClosed && !doc.isDirty && doc.languageId === 'rentgen-expense-bsl');
    // The text model can strip the single UTF-8 signature from the wire text.
    const text = doc.getText();
    check(sha(text.startsWith('\uFEFF') ? text : '\uFEFF' + text) === start.config.sourceSha256);
  }

  // On a cold workbench the native debug: provider can be registered after
  // launch. A failed first reveal may leave an error tab for that URI. Ask
  // the provider for the model before the adapter may stop or reveal a frame.
  async function prepareEntry(start) {
    const {session} = start;
    const current = () => pending === start && belongs(start, session) && !blocked(start.id) &&
      !start.ended && !start.stopping && sessions.has(start.id) &&
      vscode.window.activeTextEditor === start.previousEditor &&
      vscode.window.tabGroups?.activeTabGroup.activeTab === start.previousTab;
    const {uri, same} = sourceAddress(session, {name:'Module.bsl', path:'/Module.bsl', sourceReference:1});
    const doc = await openEntry(uri, current);
    check(doc && current());
    verifyModel(start, doc, same);
    const result = await session.customRequest('rentgenModelReady', {sourceSha256:start.config.sourceSha256, ...start.binding});
    check(result && typeof result === 'object' && !Array.isArray(result) && !Object.keys(result).length);
  }

  async function waitForModel(start) {
    let timer;
    try {
      await Promise.race([prepareEntry(start), new Promise((_, reject) => {
        timer = setTimeout(() => {
          cancel(start);
          reject(new Error(FAILED));
        }, 12000);
      })]);
    } finally {
      clearTimeout(timer);
    }
  }

  // Only the first active frame of our launch may open the virtual module.
  // The adapter owns its coordinates. Subsequent navigation belongs to the IDE.
  async function showEntry(start, frameId, current) {
    const session = start.session;
    start.entryStage = 'STACK';
    const stack = await session.customRequest('stackTrace', {threadId:1, startFrame:0, levels:1});
    if (!current()) return;
    const frame = stack?.stackFrames?.[0];
    if (frame && frame.id !== frameId) {
      start.entryStage = 'OTHER'; // The user selected the caller.
      return;
    }
    const source = frame?.source;
    check(Array.isArray(stack?.stackFrames) && stack.stackFrames.length === 1 && source?.name === 'Module.bsl' && source.path === '/' + source.name &&
      source.sourceReference === 1 && (paired ? source.adapterData?.buildInputsId === start.binding.buildInputsId &&
        Object.keys(source.adapterData).length === 1 : !source.adapterData?.buildInputsId) &&
      Array.isArray(source.checksums) && source.checksums.length === 1 &&
      source.checksums[0]?.algorithm === 'SHA256' && source.checksums[0].checksum === start.config.sourceSha256 &&
      Number.isSafeInteger(frame.line) && frame.line > 0 &&
      Number.isSafeInteger(frame.column) && frame.column > 0);
    start.entryStage = 'URI';
    const {uri, same} = sourceAddress(session, source);
    const native = await resolveEntry(start, same, current, uri);
    if (!native?.doc || !current()) return;
    const {doc} = native;
    const previousTab = vscode.window.tabGroups?.activeTabGroup?.activeTab;
    if (native.tab && previousTab !== native.tab) {
      start.entryStage = 'TAB_CHANGED';
      start.entrySeen = true;
      return;
    }
    start.entryStage = 'MODEL';
    verifyModel(start, doc, same);
    const line = frame.line - 1, column = frame.column - 1;
    check(line < doc.lineCount && column <= doc.lineAt(line).text.length);
    const editor = vscode.window.activeTextEditor;
    if (editor?.document === doc && editor.selections.length === 1 &&
        editor.selection.active.line === line && editor.visibleRanges.some(r => r.contains(editor.selection.active))) {
      start.entryStage = 'NATIVE';
      return;
    }
    // Between a lost session and its return the user can place a cursor
    // in the exact same model. Apply no selection until this is ruled out.
    const selected = (start.focusUntil || native.tab) && editor?.document === doc &&
      (editor.selections.length !== 1 || !editor.selection.isEmpty ||
        editor.selection.active.line !== 0 || editor.selection.active.character !== 0);
    if (selected || (editor && editor !== start.previousEditor && editor.document !== doc)) {
      start.entryStage = 'OTHER';
      return;
    }
    const version = doc.version;
    const range = new vscode.Range(line, column, line, column);
    start.entrySeen = true; // A transient thread-only focus must not repeat the show RPC.
    let shown, requested = false;
    start.entryStage = 'SHOW';
    try {
      const request = vscode.window.showTextDocument(doc, {
        viewColumn:native.column ?? editor?.viewColumn ?? vscode.ViewColumn.One,
        preview:false, preserveFocus:false, selection:range
      });
      requested = true;
      shown = await request;
    } catch (error) {
      start.entryStage = requested ? rejectedShow(error, doc, previousTab) : 'SHOW_THROW';
      throw new Error(FAILED);
    }
    start.entryStage = 'SHOW_RETURNED';
    // Resolving the model and making the first editor visible are separate
    // host operations. Correct only an untouched default caret in that editor.
    // A later frame, a different tab or a fresh selection belongs to the user.
    const valid = () => current() && shown?.document === doc && doc.version === version &&
      !doc.isClosed && !doc.isDirty && same(doc.uri) && doc.languageId === 'rentgen-expense-bsl' &&
      shown.selections.length === 1;
    if (!valid()) return;
    const cursor = shown.selection;
    const origin = cursor.isEmpty && cursor.active.line === 0 && cursor.active.character === 0;
    if (cursor.active.line !== line && !origin) return;
    const active = vscode.window.activeTextEditor;
    if (active !== shown) {
      if (active && (active !== editor || active !== start.previousEditor)) return;
      if (!cursor.isEmpty || !(await waitForEditor(shown, current, start)) || !valid() ||
          shown !== vscode.window.activeTextEditor || !shown.selection.isEqual(cursor)) return;
    }
    if (origin && (line || column))
      shown.selection = new vscode.Selection(line, column, line, column);
    if (origin || !shown.visibleRanges.some(r => r.contains(cursor.active)))
      shown.revealRange(range, vscode.TextEditorRevealType.InCenterIfOutsideViewport);
    start.entryStage = 'REVEALED';
  }

  function revealEntry() {
    const start = running;
    if (!start || start.entrySeen) return;
    const allowed = () => {
      const item = debug.activeStackItem;
      return running === start && !start.stopping && !blocked(start.id) &&
        (!item || (item.session.id === start.id && item.threadId === 1 &&
          (item.frameId === undefined || start.entryFrame === undefined || item.frameId === start.entryFrame)));
    };
    const finish = stage => {
      start.entryStage = stage;
      start.entrySeen = true;
      delete start.previousEditor;
      delete start.previousTab;
    };
    // Record conflicting navigation even when the original request is in
    // flight and the host switches back before that request completes.
    if (!allowed()) return finish('GONE');
    if (start.openingEntry) return;
    if (start.focusUntil && Date.now() > start.focusUntil) return finish('GONE');
    const frameId = debug.activeStackItem?.frameId;
    if (!Number.isSafeInteger(frameId) || debug.activeDebugSession?.id !== start.id) return;
    start.entryFrame ??= frameId;
    const current = () => {
      if (start.entryStage === 'GONE' || !allowed()) {
        if (!start.entrySeen) finish('GONE');
        return false;
      }
      const focused = debug.activeDebugSession?.id === start.id && debug.activeStackItem?.frameId === frameId;
      if (!focused && !start.entrySeen) start.entryStage = 'FOCUS';
      return focused;
    };
    start.openingEntry = true;
    return showEntry(start, frameId, current).catch(() => {
      // Once a verification or display request fails it cannot be retried
      // just because a focus event arrives later.
      start.entrySeen = true;
      if (current()) refused('Не удалось открыть проверенный исходник учебной накладной.');
    }).finally(() => {
      start.openingEntry = false;
      // At cold start either the session or its selected frame can be
      // absent for one notification. Allow one bounded return of that
      // exact frame, only before sending the first display request.
      if (!start.entrySeen && start.entryStage === 'FOCUS' && !start.focusUntil && allowed()) {
        start.focusUntil = Date.now() + 1500;
        return revealEntry();
      }
      finish(start.entryStage);
    });
  }
  add(debug.onDidChangeActiveStackItem(revealEntry));
  add(debug.onDidChangeActiveDebugSession(revealEntry));

  add(debug.onDidStartDebugSession(session => {
    sessions.add(session.id);
    if (pending) {
      if (pending.resolved && belongs(pending, session)) {
        pending.id = session.id;
        pending.started = true;
        if (pending.session) pending.notify?.();
      } else cancel(pending);
    }
  }));
  add(debug.onDidTerminateDebugSession(session => {
    sessions.delete(session.id);
    if (pending?.id === session.id) {
      pending.ended = true;
      cancel(pending);
    }
    if (running?.id === session.id) running = undefined;
  }));
  add(workspace.onDidChangeWorkspaceFolders(() => {
    cancel(pending);
    stopOwned(pending || running);
  }));
  add({dispose() {
    disposed = true;
    cancel(pending);
  }});

  add(debug.registerDebugConfigurationProvider(TYPE, {
    resolveDebugConfiguration(folder, value) {
      const start = pending;
      if (folder || !start?.armed || start.cancelled || blocked() ||
          !matches(value, {...start.config, rentgenTicket:start.ticket})) return null;
      start.armed = false;
      start.resolved = true;
      const {rentgenTicket, ...resolved} = value;
      return resolved;
    }
  }));

  add(debug.registerDebugAdapterDescriptorFactory(TYPE, {
    async createDebugAdapterDescriptor(session, executable) {
      const start = pending;
      if (executable || !start?.resolved || start.claimed || !belongs(start, session) || blocked(session.id))
        throw new Error(COMMAND_ONLY);
      start.claimed = true;
      start.id = session.id;
      try {
        await verify(pins).catch(() => { throw new Error(INVALID); });
        // Workspace, session and authorization may change while hashing.
        if (pending !== start || !belongs(start, session) || blocked(session.id)) throw new Error(COMMAND_ONLY);
        const adapter = new vscode.DebugAdapterExecutable(start.binary,
          ['dap', SCENARIO, '6'], {cwd:__dirname});
        start.session = session;
        return adapter;
      } finally {
        if (!start.session) cancel(start);
        else if (start.started) start.notify?.();
      }
    }
  }));

  async function launch(variant, args) {
    if (args.length) return refused(paired ? 'Запустите отладку сохранения из палитры команд без параметров.' : COMMAND_ONLY);
    if (pending || running) return refused(BUSY);
    const reason = blocked();
    if (reason) return refused(reason);
    // The command selects one whole row. Never combine the binary of one
    // capture with the model or the operation ID of a different one.
    const snapshot = variant === HISTORY[2];
    const second = variant === SAVED[1];
    const binary = snapshot ? SNAPSHOT : second ? SECOND : CLI;
    const buildInputsId = snapshot ? pins.snapshot_build_inputs_id : second ? pins.second_build_inputs_id : pins.build_inputs_id;
    const binding = paired ? {buildInputsId} : {};
    const suffix = snapshot ? ' · исходный снимок' : paired ? ' · сохранение ' + (second ? 2 : 1) : '';
    const name = 'Расходная накладная · шаг 6' + suffix;
    const start = pending = {binary, binding, ticket:randomUUID(), entryStage:'PENDING', previousEditor:vscode.window.activeTextEditor,
      previousTab:vscode.window.tabGroups?.activeTabGroup.activeTab, config:{
      type:TYPE, request:'launch', name, stopOnEntry:true, rentgenWaitForModel:true, ...binding,
      scenarioSha256:pins.scenario_sha256, sourceSha256:snapshot ? pins.snapshot_source_sha256 : pins.source_sha256
    }};
    try {
      await verify(pins);
      const changed = blocked();
      if (start.cancelled || changed) return refused(changed || BUSY);
      start.armed = true;
      const ok = await debug.startDebugging(undefined, {...start.config, rentgenTicket:start.ticket});
      if (ok && start.resolved && (!start.session || !start.started) && !start.cancelled) await waitForDescriptor(start);
      if (!ok || !start.session || !start.started || start.cancelled || blocked(start.id)) return refused(FAILED);
      await waitForModel(start);
      if (start.cancelled || blocked(start.id)) return refused(FAILED);
      running = start;
      void revealEntry(); // The stopped event may have reached the host before the ready reply.
      return true;
    } catch {
      return refused(start.resolved || start.armed ? FAILED : INVALID);
    } finally {
      pending = undefined;
      if (running !== start) stopOwned(start);
    }
  }

  // No workspace setting or command argument can select an executable.
  for (const id of variants)
    add(vscode.commands.registerCommand(id, (...args) => launch(id, args)));

  // Read-only failure context. No source text, identifiers, host paths or
  // error messages escape. Consumers must observe the actual UI separately.
  return Object.freeze({
    get entryStage() { return running?.entryStage ?? (pending ? 'PENDING' : 'IDLE'); }
  });
};
