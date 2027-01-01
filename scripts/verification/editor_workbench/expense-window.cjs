'use strict';
// A private development extension in a fresh, empty VSCodium window. The
// workbench owns the session, source editor, selection and stepping commands.
const vscode = require('vscode');
const {createHash} = require('node:crypto');
const fs = require('node:fs/promises');
const path = require('node:path');
const {setTimeout: delay} = require('node:timers/promises');
const {debug, window, workspace} = vscode;
const type = 'rentgen-expense';
const moduleName = 'Module.bsl';
const windows = process.platform === 'win32';
const root = process.env.RENTGEN_EXPENSE_PROFILE;
const cli = process.env.RENTGEN_EXPENSE_CLI_SHA256;
const scenario = process.env.RENTGEN_EXPENSE_SCENARIO_SHA256;
const source = process.env.RENTGEN_EXPENSE_SOURCE_SHA256;
const hash = bytes => createHash('sha256').update(bytes).digest('hex');
const config = Object.freeze({type, request:'launch', name:'Расходная накладная · шаг 6',
  stopOnEntry:true, rentgenWaitForModel:true, sourceSha256:source, scenarioSha256:scenario});
let stage = 'PROFILE';

function check(value) {
  if (!value) throw new Error(stage);
}

function local(value) {
  check(typeof value === 'string' && !value.includes('\0') && path.isAbsolute(value) &&
    path.resolve(value) === value);
  if (windows) {
    check(/^[a-z]:\\/i.test(value) && !/[:"<>|?*\x00-\x1f]/.test(value.slice(2)) &&
      !/[. ](?:\\|$)/.test(value));
  }
  return value;
}

function samePath(actual, expected) {
  local(actual);
  local(expected);
  check(windows ? path.relative(expected, actual) === '' : actual === expected);
}

function sameFile(a, b) {
  return a.dev === b.dev && a.ino === b.ino;
}

async function directory(expected, ...aliases) {
  for (const other of aliases) samePath(other, expected);
  const info = await fs.lstat(expected, {bigint:true});
  check(info.isDirectory() && !info.isSymbolicLink() && info.ino !== 0n);
  const real = await fs.realpath(expected);
  samePath(real, expected);
  for (const other of new Set([real, ...aliases])) {
    const actual = await fs.lstat(other, {bigint:true});
    check(actual.isDirectory() && !actual.isSymbolicLink() && sameFile(info, actual));
  }
  return info;
}

function extensionPaths(item) {
  const uri = item.extensionUri;
  check(uri.scheme === 'file' && !uri.authority && !uri.query && !uri.fragment);
  return [item.extensionPath, uri.fsPath];
}

// Derive every target from this development extension. Never use an environment
// variable alone to select a profile, an installed debugger or a window to quit.
function layout(context) {
  check(process.arch === 'x64' && (windows || (process.platform === 'linux' && process.getuid() !== 0)));
  check(context.extensionMode === vscode.ExtensionMode.Development &&
    context.extension.id === 'rentgen.expense-window-observer');
  const base = path.dirname(local(__dirname));
  const temp = path.dirname(base);
  if (windows) {
    check(/^rg-ed-[a-f0-9]{12}$/.test(path.basename(base)) && temp !== path.parse(temp).root);
    samePath(process.env.RENTGEN_EXPENSE_RUNNER_TEMP, temp);
  } else check(path.basename(base) === 'expense-codium');
  samePath(__dirname, path.join(base, 'observer'));
  const user = path.join(base, windows ? 'editor-user' : 'user-data');
  const storage = context.globalStorageUri;
  check(['file','vscode-userdata'].includes(storage.scheme) && !storage.authority &&
    !storage.query && !storage.fragment);
  const relative = path.relative(user, local(storage.fsPath));
  check(!path.isAbsolute(relative) && !relative.split(path.sep).includes('..') &&
    path.basename(relative) === context.extension.id);
  return {base, user};
}

// Ownership of the window is independent of permission to write a result.
// A bad output directory must never redirect a write or keep our own window up.
async function privateWindow(context, original) {
  const {base, user} = layout(context);
  const temp = path.dirname(base);
  const ancestors = [];
  for (let dir = path.dirname(temp); path.dirname(dir) !== dir; dir = path.dirname(dir)) ancestors.unshift(dir);
  for (const dir of ancestors) await directory(dir);
  const dirs = {
    temp:await directory(temp, windows ? process.env.RENTGEN_EXPENSE_RUNNER_TEMP : temp),
    base:await directory(base),
    observer:await directory(__dirname, ...extensionPaths(context)),
    user:await directory(user)
  };
  if (!windows) {
    for (const info of [dirs.base, dirs.observer]) {
      check(info.uid === BigInt(process.getuid()) && (info.mode & 0o7777n) === 0o700n);
    }
  }
  if (original) check(Object.keys(dirs).every(key => sameFile(dirs[key], original[key])));
  return dirs;
}

async function privateRoot(context, original) {
  const expected = path.join(path.dirname(__dirname), 'profile');
  samePath(root, expected);
  const dirs = await privateWindow(context, original);
  const info = await directory(expected, root);
  if (!windows) check(info.uid === BigInt(process.getuid()) && (info.mode & 0o7777n) === 0o700n);
  if (original?.profile) check(sameFile(info, original.profile));
  check((await fs.readdir(root)).length === 0);
  return {...dirs, profile:info};
}

async function installed(product) {
  check(product?.id === 'rentgen.expense-debug' && product.packageJSON.version === '0.0.1');
  const extensions = path.join(path.dirname(__dirname), 'extensions');
  await directory(extensions);
  await directory(path.join(extensions, 'rentgen.expense-debug-0.0.1'),
    process.env.RENTGEN_EXPENSE_EXTENSION, ...extensionPaths(product));
}

function localBlankWindow() {
  return vscode.env.uiKind === vscode.UIKind.Desktop && !vscode.env.remoteName &&
    !workspace.workspaceFile && !workspace.workspaceFolders?.length;
}

function emptyWindow() {
  return localBlankWindow() && workspace.isTrusted === true;
}

// The hosted exercise compares identical saves, then returns to the original
// module. Only this verifier receives expected digests from the driver. The
// installed debugger reads its build identities from its own inputs.json.
function savedBuild(second, snapshot) {
  const pair = [process.env.RENTGEN_EXPENSE_BUILD_INPUTS_ID, process.env.RENTGEN_EXPENSE_SECOND_BUILD_INPUTS_ID];
  const otherCli = process.env.RENTGEN_EXPENSE_SECOND_CLI_SHA256;
  const snapshotId = process.env.RENTGEN_EXPENSE_SNAPSHOT_BUILD_INPUTS_ID;
  const snapshotSource = process.env.RENTGEN_EXPENSE_SNAPSHOT_SOURCE_SHA256;
  const snapshotCli = process.env.RENTGEN_EXPENSE_SNAPSHOT_CLI_SHA256;
  const extra = [snapshotId, snapshotSource, snapshotCli];
  const history = extra.some(value => value !== undefined);
  if (!history && !snapshot && [...pair, otherCli].every(value => value === undefined)) return;
  check(pair[0] !== pair[1] && otherCli !== cli &&
    [...pair, otherCli, ...(history ? extra : [])].every(value => typeof value === 'string' && /^[0-9a-f]{64}$/.test(value)));
  if (history) check(!pair.includes(snapshotId) && snapshotSource !== source && ![cli, otherCli].includes(snapshotCli));
  if (snapshot) {
    check(history && second);
    return {id:snapshotId, other:pair[1], cli:snapshotCli, snapshot:true,
      command:'rentgenExpense.debugSnapshot', alternate:'rentgenExpense.debugSave2',
      config:{...config, name:config.name + ' · исходный снимок', buildInputsId:snapshotId, sourceSha256:snapshotSource}};
  }
  const index = second ? 1 : 0;
  return {history, id:pair[index], other:pair[1-index], cli:second ? otherCli : cli,
    command:'rentgenExpense.debugSave' + (index + 1), alternate:'rentgenExpense.debugSave' + (2 - index),
    config:{...config, name:config.name + ' · сохранение ' + (index + 1), buildInputsId:pair[index]}};
}

function isEdited(state) {
  return Boolean(state.save && !state.save.snapshot);
}

function lineAt(state, original) {
  return original + (isEdited(state) ? 1 : 0);
}

function allowed(value, state) {
  const expected = state.save?.config ?? config;
  return value && Object.keys(expected).every(key => Object.hasOwn(value, key) && value[key] === expected[key]) &&
    Object.keys(value).every(key => Object.hasOwn(expected, key) ||
      ['__sessionId','__configurationTarget','__origin'].includes(key) ||
      (key === 'noDebug' && value[key] === false));
}

function moduleSource(value, state) {
  if (state?.save && (value?.adapterData?.buildInputsId !== state.save.id ||
      Object.keys(value.adapterData).length !== 1)) return false;
  return value?.name === moduleName && value.path === '/' + moduleName && value.sourceReference === 1 &&
    Array.isArray(value.checksums) && value.checksums.length === 1 && value.checksums[0]?.algorithm === 'SHA256' &&
    value.checksums[0].checksum === (state?.save?.config ?? config).sourceSha256;
}

function modelStage(state) {
  if (!state.modelSourceRequest) return 'MODEL_REQUEST';
  if (!state.modelContent || !state.content) return 'MODEL_REPLY';
  return state.modelRequest ? 'MODEL_READY' : 'MODEL_CHECK';
}

const shortage = 'Пара.Значение > Остатки[Пара.Ключ]';

// Match the workbench request and its response by index. The editor may sort
// the two locations, but only the added location may carry the condition.
function confirmedPoints(args, body, state, conditional) {
  const sent = args?.breakpoints, received = body?.breakpoints;
  if (args?.source?.sourceReference !== 1 || !Array.isArray(sent) || !Array.isArray(received) ||
      sent.length !== (conditional ? 2 : 1) || received.length !== sent.length) return false;
  const wanted = new Map([[lineAt(state, 93), undefined]]);
  if (conditional) wanted.set(lineAt(state, 92), shortage);
  return sent.every((point, index) => {
    const bp = received[index];
    return wanted.has(point?.line) && point.condition === wanted.get(point.line) &&
      wanted.delete(point.line) && bp?.verified === true && bp.line === point.line &&
      bp.id === bp.line && moduleSource(bp.source, state);
  });
}

// The adapter may answer launch after configurationDone. Attribute replies to
// the request's stop, including any late traffic from a previous variables view.
function tracker(state) {
  const pending = new Map();
  const moves = state.conditional
    ? ['launch','next','continue','continue','stepBack'] : ['launch','next','continue','stepBack'];
  let movement;
  function adapterFailure(kind) {
    const phase = state.disconnected ? 'END' : state.terminated ? 'TERM' :
      state.stops.length ? (state.conditional ? ['ENTRY', 'STEP', 'CONDITION', 'BREAK', 'BACK'] :
        ['ENTRY', 'STEP', 'BREAK', 'BACK'])[state.stops.length - 1] :
      state.modelReady ? 'READY' : movement === 'launch' ? modelStage(state) : 'START';
    state.failure ??= 'ADAPTER_' + kind + '_' + phase;
  }
  function receive(message) {
    if (message.type === 'event') {
      if (message.event === 'loadedSource') {
        check(state.save && !state.announced && !state.sourceRequest && !state.stops.length &&
          message.body?.reason === 'new' && moduleSource(message.body.source, state));
        state.announced = true;
      } else if (message.event === 'stopped') {
        const {threadId, reason, hitBreakpointIds} = message.body;
        check(state.stops.length < moves.length && movement === moves[state.stops.length]);
        check(threadId === 1 && message.body.allThreadsStopped === true);
        check(state.modelReady === true);
        if (reason === 'breakpoint') {
          const expected = state.conditional && state.stops.length === 2 ? 92 : 93;
          check(hitBreakpointIds?.length === 1 && hitBreakpointIds[0] === lineAt(state, expected));
        } else check(hitBreakpointIds === undefined);
        state.stops.push({reason, frames:[], scopes:new Map(), variables:new Map()});
        movement = undefined;
      } else if (message.event === 'terminated') {
        check(movement === 'stepOut' && state.stops.length === moves.length);
        state.terminated = true;
      }
      return;
    }
    check(message.type === 'response');
    const {request_seq:seq, command:cmd, body, success} = message;
    const request = pending.get(seq);
    check(request && request.cmd === cmd);
    pending.delete(seq);
    const {args, stop} = request;
    if (request.refusal) {
      check(state.save && state.foreignProbe === request.refusal && !request.refusal.refused &&
        success === false && message.message === 'DAP_STALE_REFERENCE' && body === undefined);
      request.refusal.refused = true;
      return;
    }
    if (cmd === 'setBreakpoints') {
      if (stop?.breakpoint?.seq === seq) {
        stop.breakpoint.verified = success === true && confirmedPoints(args, body, state, stop.breakpoint.conditional);
      }
    } else if (['launch','next','continue','stepBack','stepOut'].includes(cmd)) {
      check(success && !movement && (cmd === 'launch' ? allowed(args, state) : args.threadId === 1));
      movement = cmd;
    } else if (cmd === 'rentgenModelReady') {
      check(success === true && state.modelRequest === seq && !state.modelReady &&
        movement === 'launch' && !state.stops.length && body && typeof body === 'object' &&
        !Array.isArray(body) && Object.keys(body).length === 0);
      state.modelReady = true;
    } else if (cmd === 'disconnect') {
      // A failed startup also stops its own adapter. Keep the stage that
      // made the command fail if the cleanup beats the command response.
      if (success && !state.stops.length && movement === 'launch' && !state.modelReady) {
        state.failure ??= modelStage(state);
        return;
      }
      check(success === true && state.terminated && !state.disconnected);
      state.disconnected = true;
    } else if (cmd === 'source') {
      check(success === true && args.sourceReference === 1 && body.mimeType === 'text/x-rentgen-expense-bsl' &&
        typeof body.content === 'string' && body.content.startsWith('\uFEFF') &&
        hash(body.content) === (state.save?.config ?? config).sourceSha256);
      // A second load cannot satisfy the first request's deadline.
      if (seq === state.sourceRequest) state.content = body.content;
      if (seq === state.modelSourceRequest) state.modelContent = true;
    } else if (cmd === 'stackTrace') {
      check(success && args.threadId === 1 && body.totalFrames === 2);
      body.stackFrames.forEach((frame, i) => {
        const index = (args.startFrame ?? 0) + i;
        check(index < 2 && moduleSource(frame.source, state) && Number.isSafeInteger(frame.id));
        stop.frames[index] = structuredClone(frame);
      });
      if (seq === stop.entryRequest) {
        check(body.stackFrames.length === 1);
        stop.entryFrame = stop.frames[0];
      }
    } else if (cmd === 'scopes' || cmd === 'variables') {
      const id = cmd === 'scopes' ? args.frameId : args.variablesReference;
      if (success) {
        if (cmd === 'scopes') stop.scopes.set(id, body.scopes);
        else if (args.filter !== 'indexed') stop.variables.set(id, body.variables);
      } else if (message.message === 'DAP_STALE_REFERENCE' && state.probe?.[cmd] === id) {
        state.refused.add(cmd);
      }
    }
  }
  return {
    onWillReceiveMessage(message) {
      if (message.type !== 'request') return;
      const {seq, command:cmd, arguments:args = {}} = message;
      if (!Number.isSafeInteger(seq) || seq < 1 || pending.has(seq)) {
        state.failure ??= 'DAP_PROTOCOL';
        return;
      }
      if (cmd === 'disconnect' && movement === 'launch' && !state.modelReady && !state.stops.length) {
        // Preserve the failed load even if cleanup closes stdout before a reply.
        state.failure ??= modelStage(state);
      }
      if (state.save && (cmd === 'source' || cmd === 'setBreakpoints')) {
        const refusal = state.foreignProbe;
        if (refusal && refusal.cmd === cmd && !refusal.seq && !moduleSource(args?.source, state) &&
            moduleSource(args?.source, {save:{id:refusal.id, config:{sourceSha256:refusal.checksum}}})) {
          refusal.seq = seq;
          pending.set(seq, {cmd, args, refusal});
          return;
        }
        if (!state.announced || !moduleSource(args?.source, state)) {
          state.failure ??= cmd === 'source' ? 'DAP_SOURCE' : 'DAP_SETBREAKPOINTS';
          return;
        }
      }
      if (cmd === 'source') {
        if (args?.sourceReference !== 1) {
          state.failure ??= 'DAP_SOURCE';
          return;
        }
        state.sourceRequest ??= seq;
        if (movement === 'launch') state.modelSourceRequest ??= seq;
      }
      if (cmd === 'rentgenModelReady') {
        if (movement !== 'launch' || state.modelRequest || state.stops.length || !state.content || !state.modelContent ||
            args?.sourceSha256 !== (state.save?.config ?? config).sourceSha256 || Object.keys(args).length !== (state.save ? 2 : 1) ||
            (state.save && args.buildInputsId !== state.save.id)) {
          state.failure ??= 'DAP_RENTGENMODELREADY';
          return;
        }
        state.modelRequest = seq;
      }
      const stop = state.stops.at(-1);
      // Each replacement, including an empty list, supersedes the previous
      // request. A late reply cannot verify the new set or a later stop.
      if (cmd === 'setBreakpoints' && stop?.breakpoint) {
        stop.breakpoint.seq = seq;
        stop.breakpoint.verified = undefined;
      }
      // Observe the first one-frame lookup separately from normal paging.
      // The workbench may also reveal the source without such a lookup.
      if (cmd === 'stackTrace' && state.stops.length === 1 && args?.threadId === 1 &&
          (args.startFrame ?? 0) === 0 && args.levels === 1) stop.entryRequest ??= seq;
      pending.set(seq, {cmd, args, stop});
      observeKey(state, cmd);
    },
    onDidSendMessage(message) {
      try { receive(message); } catch {
        const key = message.type === 'event' ? message.event : message.command;
        const known = ['loadedSource','source','stackTrace','rentgenModelReady','launch','stopped','terminated','next','continue',
          'stepBack','stepOut','setBreakpoints','scopes','variables','disconnect'];
        state.failure ??= known.includes(key) ? 'DAP_' + key.toUpperCase() : 'DAP_PROTOCOL';
      }
    },
    onError(error) {
      // In VSCodium 1.135 the executable adapter reports every stdout close
      // as Error('read error') (debug/node/debugAdapter.ts). Only the first
      // such event AFTER both DAP acknowledgments can be normal. It never
      // substitutes for the process exit or for any workbench observation.
      const close = error?.message === 'read error';
      if (close && state.terminated && state.disconnected && !state.stdoutClosed) {
        state.stdoutClosed = true;
        return;
      }
      adapterFailure(close ? 'CLOSE' : 'ERROR');
    },
    onExit(code, signal) {
      if (signal != null || code == null) adapterFailure('SIGNAL');
      else if (code !== 0) adapterFailure(code === 2 ? 'EXIT2' : 'EXIT');
      else if (!state.disconnected || state.cleanExit) adapterFailure('ORDER');
      else state.cleanExit = true;
    }
  };
}

function live(state) {
  check(!state.failure && !state.closed && emptyWindow());
}

function request(state, cmd, args) {
  live(state);
  check(debug.activeDebugSession?.id === state.session.id);
  return state.session.customRequest(cmd, args);
}

async function wait(state, read, optionalMs) {
  const end = Date.now() + (optionalMs ?? 8000);
  do {
    live(state);
    const value = read();
    if (value) return value;
    await delay(25);
  } while (Date.now() < end);
  // The final delay can deliver either an adapter failure or the awaited event.
  live(state);
  const value = read(true);
  if (value) return value;
  check(optionalMs !== undefined);
}

function active(state, frame) {
  const item = debug.activeStackItem;
  return debug.activeDebugSession?.id === state.id && item?.session.id === state.id &&
    item.threadId === 1 && item.frameId === frame.id;
}

function modulePath(uri) {
  // URI paths can have a leading slash. The DAP label itself never does.
  return uri?.scheme === 'debug' && !uri.authority && !uri.fragment &&
    (uri.path === moduleName || uri.path === '/' + moduleName);
}

function moduleUri(uri, id) {
  return modulePath(uri) && typeof id === 'string' && id.length > 0 &&
    uri.query === 'session=' + id + '&ref=1';
}

function visible(state, line) {
  const editor = window.activeTextEditor;
  const actual = editor?.document.uri;
  return moduleUri(actual, state.id) &&
    window.visibleTextEditors.includes(editor) &&
    editor.selections.length === 1 && editor.selection.active.line + 1 === line &&
    editor.visibleRanges.some(range => range.contains(editor.selection.active)) && editor.document;
}

const entryStages = new Set(['IDLE', 'PENDING', 'STACK', 'URI', 'OPEN', 'MODEL', 'FOCUS', 'OTHER',
  'WAIT_TAB', 'TAB_CHANGED', 'SHOW', 'SHOW_REJECTED', 'SHOW_RETURNED', 'ACTIVATION_TIMEOUT',
  'SHOW_THROW', 'NO_PANE', 'NO_PANE_AWAY', 'NO_PANE_VISIBLE', 'NO_PANE_BLUR',
  'LOST_EDITOR', 'LOST_EDITOR_AWAY', 'LOST_EDITOR_VISIBLE', 'LOST_EDITOR_BLUR',
  'NATIVE', 'REVEALED', 'GONE', 'FAILED']);

// Called only after the last failed entry poll. Even a reported reveal
// cannot substitute for an active editor with the expected visible selection.
function missingEntryEditor(doc, id, product) {
  let fallback = 'NO_EDITOR';
  try {
    const editors = window.visibleTextEditors;
    const visible = editors.some(editor => editor.document === doc);
    let match;
    for (const group of window.tabGroups.all) {
      for (const tab of group.tabs) {
        const {input} = tab;
        if (!(input instanceof vscode.TabInputText)) continue;
        const uri = input.uri;
        if (!moduleUri(uri, id)) continue;
        if (visible) return 'NO_EDITOR_VISIBLE_TAB';
        fallback = 'NO_EDITOR_TAB';
        if (editors.length || match) return fallback;
        match = {group, tab, uri};
      }
    }
    if (visible) return 'NO_EDITOR_VISIBLE';
    if (match) {
      // With both spellings open, document order cannot identify the tab's model.
      const models = workspace.textDocuments.filter(d => !d.isClosed && moduleUri(d.uri, id));
      if (models.length !== 1 || models[0] !== doc) return fallback;
      const groupActive = match.group.isActive, tabActive = match.tab.isActive;
      if (typeof groupActive !== 'boolean' || typeof tabActive !== 'boolean') return fallback;
      // Both URIs match this session and reference. The only admitted
      // spelling difference is the leading slash in the module path.
      const spelling = match.uri.path === doc.uri.path ? 'EXACT' : 'SLASH';
      const value = product.exports?.entryStage;
      if (!entryStages.has(value)) return fallback;
      return `TAB_${spelling}_G${Number(groupActive)}T${Number(tabActive)}_${value}`;
    }
    const value = product.exports?.entryStage;
    if (entryStages.has(value)) return 'NO_EDITOR_ENTRY_' + value;
  } catch {
    // Neither extension exceptions nor arbitrary values may reach the receipt.
  }
  return fallback;
}

// Keep diagnostics finite. A hidden text model, a competing editor and a
// selection outside the viewport all need different fixes. Never open a
// document or move the cursor to make the observation succeed.
function viewFailure(state, line, product) {
  const doc = workspace.textDocuments.find(d => !d.isClosed && moduleUri(d.uri, state.id));
  if (!doc) return line === lineAt(state, 67) ? 'OPEN' : 'CLOSED';
  if (doc.isDirty) return 'DIRTY';
  if (doc.languageId !== 'rentgen-expense-bsl') return 'LANGUAGE';
  const text = doc.getText();
  if (text !== state.content && text !== state.content.slice(1)) return 'CONTENT';
  const editor = window.activeTextEditor;
  if (!editor) return line === lineAt(state, 67) && product ? missingEntryEditor(doc, state.id, product) : 'NO_EDITOR';
  if (editor.document !== doc) return 'OTHER_EDITOR';
  if (!window.visibleTextEditors.includes(editor)) return 'HIDDEN';
  if (editor.selections.length !== 1) return 'SELECTION';
  const pos = editor.selection.active;
  if (pos.line + 1 !== line) return pos.line === 0 && pos.character === 0 ? 'ORIGIN' : 'CARET';
  return 'VIEWPORT';
}

function entryStage(stop, state) {
  const line = lineAt(state, 67);
  if (!stop.entryRequest) return 'ENTRY_STACK_REQUEST_' + line;
  if (!stop.entryFrame) return 'ENTRY_STACK_REPLY_' + line;
  if (stop.entryFrame.column === 0) return 'ENTRY_COLUMN_' + line;
  return 'SOURCE_REQUEST_' + line;
}

async function entrySource(state, stop) {
  // One deadline for observing source. The stack lookup only diagnoses a
  // missing request. It is never a prerequisite for an automatic IDE reveal.
  await wait(state, () => {
    stage = entryStage(stop, state);
    return state.sourceRequest;
  });
  stage = 'SOURCE_REPLY_' + lineAt(state, 67);
  await wait(state, () => state.content);
}

async function inspect(state, index, line, reason, product) {
  stage = 'STACK_' + line;
  const stop = await wait(state, () => {
    const value = state.stops[index];
    return value?.frames[0] && value.frames[1] && value;
  });
  const [top, caller] = stop.frames;
  check(stop.reason === reason && top.name === 'ПрименитьКоманду' && top.line === line &&
    caller.name === 'РассчитатьШаги' && caller.line === lineAt(state, 48) && top.id !== caller.id);
  stage = 'FOCUS_' + line;
  await wait(state, () => active(state, top));
  stage = 'URI_' + line;
  const uri = debug.asDebugSourceUri(top.source, state.session);
  check(modulePath(uri));
  stage = 'URI_QUERY_' + line;
  check(moduleUri(uri, state.id));
  if (index === 0) {
    // The installed extension or workbench opens the source. Never request it
    // here. Later stops must retain this same unchanged document.
    await entrySource(state, stop);
  }
  const doc = await wait(state, final => {
    const selected = visible(state, line);
    if (!selected) stage = viewFailure(state, line, final && product) + '_' + line;
    return selected;
  });
  stage = 'TEXT_' + line;
  // Monaco can consume the leading UTF-8 signature. The wire hash above
  // always covers it and all original line endings, including the last LF.
  const text = doc.getText();
  check(doc.languageId === 'rentgen-expense-bsl' && !doc.isClosed && !doc.isDirty && (text === state.content || text === state.content.slice(1)));
  if (index === 0) {
    state.doc = doc;
    state.version = doc.version;
  }
  check(doc === state.doc && doc.version === state.version);

  stage = 'LOCALS_' + line;
  const loaded = () => {
    const scopes = stop.scopes.get(top.id);
    if (!scopes) return;
    const [scope] = scopes;
    check(scopes.length === 1 && scope.presentationHint === 'locals' && !scope.expensive &&
      scope.variablesReference > 0 && scope.namedVariables > 0 && scope.namedVariables <= 32);
    const items = stop.variables.get(scope.variablesReference);
    if (items?.length === scope.namedVariables) return {items, reference:scope.variablesReference};
  };
  // Wait for the actual workbench first. If its Variables pane is collapsed,
  // label an explicit read separately and keep the same session and frame.
  let values = await wait(state, loaded, 1200);
  const method = values ? 'ide' : 'custom';
  if (!values) {
    const {scopes} = await request(state, 'scopes', {frameId:top.id});
    await request(state, 'variables', {variablesReference:scopes[0].variablesReference});
    values = await wait(state, loaded);
  }
  const locals = new Map();
  for (const item of values.items) {
    check(item.variablesReference === 0 && item.evaluateName === item.name && !locals.has(item.name));
    locals.set(item.name, JSON.parse(item.value));
  }
  check(locals.get('Действие.document') === 'RN-002' && locals.get('Действие.op') === 'post' &&
    locals.get('Действие.lines.Количество()') === 3 && locals.get('Действие.expected_revision') === 0 &&
    locals.get('Состояние.Ревизия') === 0 && locals.get('Состояние.Проведен') === false &&
    locals.get('Движения.Количество()') === 0);
  if (index < 2) check(!locals.has('Проведение') && !locals.has('Пара.Ключ'));
  else check(locals.get('Проведение') === true && locals.get('Пара.Ключ') === 'CABLE' &&
    locals.get('Пара.Значение') === (isEdited(state) ? 110002 : 110000) &&
    locals.get('Остатки[Пара.Ключ]') === (isEdited(state) ? 107498 : 107500));
  check(active(state, top) && visible(state, line) === doc && !doc.isDirty &&
    doc.version === state.version && state.stops.length === index + 1);
  return {line:top.line, caller:caller.line, reason:stop.reason, method, locals,
    frame:top.id, reference:values.reference};
}

// Only the second installed Linux run uses keyboard input. The driver has a
// dedicated Xvfb display and a random title for its sole development window.
// Never fall back to executeCommand if focus, the key or the DAP request fails.
const shortcuts = [
  ['workbench.action.debug.stepOver', 'F10', 67, 'next'],
  ['editor.debug.action.toggleBreakpoint', 'F9', 93, 'setBreakpoints'],
  ['workbench.action.debug.continue', 'F5', 71, 'continue']
];

function windowId(text) {
  check(/^[1-9][0-9]{0,9}\n$/.test(text) && Number(text) <= 0xffffffff);
  return text.trim();
}

async function keyTarget(base, env, xdo, executable) {
  const {DISPLAY, XAUTHORITY, RENTGEN_EXPENSE_KEY_TITLE:title} = env;
  check(process.platform === 'linux' && /^:[1-9][0-9]{1,4}$/.test(DISPLAY) &&
    typeof title === 'string' && /^Rentgen-[0-9a-f]{32}$/.test(title));
  samePath(XAUTHORITY, path.join(path.dirname(base), 'expense-screen', 'Xauthority'));
  const id = windowId(await xdo('search', '--onlyvisible', '--name', title));
  const pid = windowId(await xdo('getwindowpid', id));
  samePath(await executable('/proc/' + pid + '/exe'), path.join(base, 'editor', 'codium'));
  return id;
}

async function pressShortcut(state, id) {
  const expected = shortcuts[state.keys.length];
  check(expected && id === expected[0] && !state.waitingForKey);
  const [, key, line, request] = expected;
  const original = stage;
  stage = 'KEY_WINDOW';
  const base = path.dirname(__dirname);
  const exec = require('node:util').promisify(require('node:child_process').execFile);
  const xdo = async (...args) => {
    live(state);
    const {stdout} = await exec('/usr/bin/xdotool', args, {timeout:2000, maxBuffer:256,
      env:{DISPLAY:process.env.DISPLAY, XAUTHORITY:process.env.XAUTHORITY, LC_ALL:'C'}});
    return stdout;
  };
  const target = () => keyTarget(base, process.env, xdo, fs.realpath);
  const owned = await target();
  if (state.keyWindow) check(state.keyWindow === owned);
  state.keyWindow = owned;
  stage = 'KEY_FOCUS';
  await xdo('windowfocus', '--sync', owned);
  await wait(state, () => window.state?.focused === true, 1500);
  check(await target() === owned && windowId(await xdo('getwindowfocus', '-f')) === owned);
  live(state);
  check(window.state?.focused === true && active(state, state.stops.at(-1).frames[0]) &&
    visible(state, line) === state.doc && !state.doc.isDirty && state.doc.version === state.version);
  stage = 'KEY_' + key;
  state.waitingForKey = {key, line, request};
  await xdo('key', '--window', owned, key);
  await wait(state, () => !state.waitingForKey);
  stage = original;
}

function observeKey(state, command) {
  if (state.waitingForKey && state.waitingForKey.request === command) {
    state.keys.push(state.waitingForKey);
    state.waitingForKey = undefined;
  }
}

async function setBreakpoint(state, command) {
  stage = 'BREAKPOINT';
  live(state);
  const editor = window.activeTextEditor;
  const stop = state.stops[1], frame = stop.frames[0];
  const current = () => state.stops.at(-1) === stop && active(state, frame) &&
    window.activeTextEditor === editor && editor?.document === state.doc &&
    state.doc.languageId === 'rentgen-expense-bsl' && !state.doc.isClosed && !state.doc.isDirty &&
    state.doc.version === state.version;
  check(current() && visible(state, lineAt(state, 71)) === state.doc);
  async function select(selection) {
    const line = selection.active.line;
    let confirmed = editor.selection.active.line === line;
    const listener = window.onDidChangeTextEditorSelection(event => {
      if (event.textEditor === editor && event.selections.length === 1 &&
          event.selections[0].active.line === line && current()) confirmed = true;
    });
    try {
      if (!confirmed) editor.selection = selection;
      editor.revealRange(selection);
      await wait(state, () => confirmed && current() && visible(state, line + 1) === state.doc);
    } finally {
      listener.dispose();
    }
  }
  const previous = editor.selection;
  const where = new vscode.Position(lineAt(state, 92), 0);
  await select(new vscode.Selection(where, where));
  check(current() && visible(state, lineAt(state, 93)) === state.doc);
  const attempt = stop.breakpoint = {};
  await command('editor.debug.action.toggleBreakpoint');
  // The visible IDE breakpoint must be verified by the installed debugger.
  // A custom setBreakpoints call could hide a broken editor-to-source mapping.
  await wait(state, () => attempt.verified !== undefined);
  check(attempt.verified);
  const listed = () => debug.breakpoints.some(item => item.enabled && item.location?.range.start.line === lineAt(state, 92) &&
    item.location.uri.toString() === state.doc.uri.toString());
  await wait(state, listed);
  // Toggle uses the current line. Undo that cursor movement before continue,
  // so only the workbench can bring the selection back to the breakpoint.
  stage = 'BREAKPOINT_RETURN';
  check(current() && attempt.verified);
  await select(previous);
  check(current() && visible(state, lineAt(state, 71)) === state.doc && attempt.verified && listed());
  return 'ide';
}

// Exercise a real SourceBreakpoint in the first standard session. Keep
// the ordinary F9 point active before, during and after this extra stop.
async function stopAtShortage(state, command, owned) {
  stage = 'CONDITION_ADD';
  const uri = state.doc.uri;
  const location = new vscode.Location(uri, new vscode.Position(91, 0));
  const point = new vscode.SourceBreakpoint(location, true, shortage);
  const current = (stop, line) => {
    live(state);
    check(state.stops.at(-1) === stop && active(state, stop.frames[0]) &&
      visible(state, line) === state.doc && !state.doc.isDirty && state.doc.version === state.version);
  };
  const present = item => debug.breakpoints.some(bp => bp.id === item.id && bp.enabled &&
    bp.location?.uri.toString() === uri.toString() && bp.location.range.start.line === item.location.range.start.line &&
    bp.condition === item.condition);
  const begin = state.stops[1];
  current(begin, 71);
  const added = begin.breakpoint = {conditional:true};
  debug.addBreakpoints([point]);
  await wait(state, () => added.verified !== undefined);
  check(added.verified && debug.breakpoints.length === 2 && point.id !== owned.id &&
    present(point) && present(owned));
  current(begin, 71);
  stage = 'CONDITION_RUN';
  await command('workbench.action.debug.continue');
  // Both visits have line 92. inspect also requires the CABLE amounts in
  // this new active frame, so a pause on SWITCH cannot satisfy the check.
  const hit = await inspect(state, 2, 92, 'breakpoint');
  stage = 'CONDITION_CLEAR';
  const stop = state.stops[2];
  current(stop, 92);
  check(added.verified && present(point) && present(owned));
  const removed = stop.breakpoint = {};
  debug.removeBreakpoints([point]);
  await wait(state, () => removed.verified !== undefined);
  check(removed.verified && debug.breakpoints.length === 1 && present(owned));
  current(stop, 92);
  return hit;
}

async function rejectOtherBuild(state, previous) {
  stage = 'FOREIGN_BUILD';
  const current = state.stops[0].frames[0].source;
  check(moduleSource(current, state) && state.announced && state.modelReady &&
    state.entry?.frame === state.stops[0].frames[0].id && state.doc && state.stops.length === 1 &&
    visible(state, lineAt(state, 67)) === state.doc && !state.doc.isDirty);
  // Try the correct text with the other ID first. On return to the snapshot
  // check the previous checksum alone, then replay the complete prior source.
  const sources = [['', {...current, adapterData:{buildInputsId:state.save.other}}]];
  if (state.save.snapshot) {
    const old = previous.stops[0].frames[0].source;
    check(moduleSource(old, previous) && previous.save.id === state.save.other &&
      previous.content !== state.content && previous.doc !== state.doc &&
      old.checksums[0].checksum !== current.checksums[0].checksum);
    sources.push(['checksum.', {...current, checksums:old.checksums}], ['previous.', old]);
  }
  const rejected = [];
  for (const [prefix, wrong] of sources) {
    for (const [cmd, args] of [['source',{sourceReference:1, source:wrong}],
      ['setBreakpoints',{source:wrong, breakpoints:[{line:lineAt(state, 93)}]}]]) {
      check(!moduleSource(wrong, state));
      const probe = state.foreignProbe = {cmd, id:wrong.adapterData.buildInputsId, checksum:wrong.checksums[0].checksum};
      const failed = await request(state, cmd, args).then(() => false, () => true);
      check(failed);
      await wait(state, () => probe.refused);
      state.foreignProbe = undefined;
      rejected.push(prefix + cmd);
    }
  }
  // The failed requests cannot supply the positive observation.
  const body = await request(state, 'source', {sourceReference:1, source:current});
  check(body?.content === state.content && !debug.breakpoints.length && state.stops.length === 1 &&
    visible(state, lineAt(state, 67)) === state.doc);
  return rejected;
}

// Frame, variable and source references are local to the adapter process.
// At its first stop each new adapter deliberately reuses all three numbers.
// The host must not route a terminated session's request to the new process.
async function previousSession(state, old) {
  stage = 'RESTART_SESSION';
  live(state);
  check(old.closed && old.ended && old.disconnected && old.cleanExit && !old.failure && !old.foreign &&
    old.session.id === old.id && state.session.id === state.id && old.id !== state.id &&
    old.doc !== state.doc && moduleUri(old.doc.uri, old.id) && moduleUri(state.doc.uri, state.id) &&
    old.doc.uri.toString() !== state.doc.uri.toString() && old.entry.frame === state.entry.frame &&
    old.entry.reference === state.entry.reference);
  const rejected = [];
  const src = state.save ? {sourceReference:1, source:state.stops[0].frames[0].source} : {sourceReference:1};
  for (const [cmd, args] of [['source',src], ['scopes',{frameId:old.entry.frame}],
    ['variables',{variablesReference:old.entry.reference}]]) {
    stage = 'RESTART_' + cmd.toUpperCase();
    live(state);
    check(debug.activeDebugSession?.id === state.id && typeof old.session.customRequest === 'function');
    const refused = await old.session.customRequest(cmd, args).then(() => false, () => true);
    check(refused);
    rejected.push(cmd);
    // Pair every refusal with a successful request through the current handle.
    const result = await request(state, cmd, args);
    if (cmd === 'source') check(result?.content === state.content);
    if (cmd === 'scopes') check(result?.scopes?.length === 1 &&
      result.scopes[0].variablesReference === state.entry.reference);
    if (cmd === 'variables') check(result?.variables?.some(item =>
      item.name === 'Действие.document' && JSON.parse(item.value) === 'RN-002'));
    live(state);
    check(state.stops.length === 1 && active(state, state.stops[0].frames[0]) &&
      visible(state, lineAt(state, 67)) === state.doc && !state.doc.isDirty && state.doc.version === state.version);
  }
  return rejected;
}

async function clearDemoPoint(state, owned) {
  stage = 'CLEAR_POINT';
  live(state);
  check(state.cleanExit && state.disconnected && state.ended && !debug.activeDebugSession);
  const items = debug.breakpoints;
  if (items.length) {
    const [point] = items;
    check(items.length === 1 && point.id === owned.id && point.enabled &&
      point.location?.range.start.line === lineAt(state, 92) && moduleUri(point.location.uri, state.id));
    debug.removeBreakpoints([point]);
  }
  await wait(state, () => !debug.breakpoints.length && !debug.activeDebugSession && !debug.activeStackItem);
}

async function run(state, subscriptions, previous) {
  stage = 'ENV';
  check(emptyWindow() && !debug.activeDebugSession && !debug.breakpoints.length && vscode.version === '1.135.0');
  check([cli,scenario,source].every(value => typeof value === 'string' && /^[0-9a-f]{64}$/.test(value)));
  const product = vscode.extensions.getExtension('rentgen.expense-debug');
  stage = 'EXTENSION';
  await installed(product);
  live(state);
  check(!debug.activeDebugSession && !debug.breakpoints.length);
  state.save = savedBuild(Boolean(previous), state.snapshot);
  state.conditional = !state.save && !previous;
  if (previous && !windows && !state.save) state.keys = [];
  function command(id) {
    live(state);
    check(state.session ? debug.activeDebugSession?.id === state.id : !debug.activeDebugSession);
    if (state.keys && shortcuts.some(row => row[0] === id)) return pressShortcut(state, id);
    return vscode.commands.executeCommand(id);
  }
  function bind(session) {
    check(!state.failure && !state.closed && emptyWindow() && session.type === type && !session.workspaceFolder &&
      !session.parentSession && allowed(session.configuration, state) && (!state.id || session.id === state.id));
    state.id = session.id;
  }
  subscriptions.push(debug.registerDebugAdapterTrackerFactory(type, {
    createDebugAdapterTracker(session) {
      bind(session);
      return tracker(state);
    }
  }));
  subscriptions.push(debug.onDidStartDebugSession(session => {
    // Bind the workbench event and adapter traffic to one session.
    try {
      bind(session);
      check(!state.session);
      state.session = session;
    } catch {
      state.foreign = true;
      state.failure ??= 'SESSION';
    }
  }));
  subscriptions.push(debug.onDidTerminateDebugSession(session => {
    if (session.id === state.id) state.ended = true;
  }));
  subscriptions.push(workspace.onDidChangeWorkspaceFolders(() => {
    state.foreign = true;
    state.failure ??= 'WORKSPACE';
  }));

  stage = 'START';
  const launchCommand = state.save?.command ?? 'rentgenExpense.debugDemo';
  const started = await command(launchCommand);
  if (started !== true && state.id) stage = modelStage(state);
  check(started === true && state.modelReady);
  await wait(state, () => product.isActive && state.session);
  const seen = [await inspect(state, 0, lineAt(state, 67), 'entry', product)];
  state.entry = {frame:seen[0].frame, reference:seen[0].reference};
  if (state.save) state.crossed = await rejectOtherBuild(state, previous);
  if (previous) state.rejected = await previousSession(state, previous);
  stage = 'BUSY';
  check(await command(state.save?.alternate ?? launchCommand) === false && debug.activeDebugSession?.id === state.id);
  stage = 'STEP_OVER';
  await command('workbench.action.debug.stepOver');
  seen.push(await inspect(state, 1, lineAt(state, 71), 'step'));
  const breakpoint = await setBreakpoint(state, command);
  const [owned] = debug.breakpoints;
  check(debug.breakpoints.length === 1 && typeof owned.id === 'string' && owned.id.length > 0 &&
    owned.enabled && owned.location?.range.start.line === lineAt(state, 92) && moduleUri(owned.location.uri, state.id));
  if (state.conditional) seen.push(await stopAtShortage(state, command, owned));
  stage = 'CONTINUE';
  await command('workbench.action.debug.continue');
  seen.push(await inspect(state, seen.length, lineAt(state, 93), 'breakpoint'));
  stage = 'BACK';
  await command('workbench.action.debug.stepBack');
  seen.push(await inspect(state, seen.length, lineAt(state, 92), 'step'));

  stage = 'STALE';
  check(new Set(seen.map(s => s.frame)).size === seen.length &&
    new Set(seen.map(s => s.reference)).size === seen.length);
  const decision = seen.at(-2);
  state.probe = {scopes:decision.frame, variables:decision.reference};
  for (const [cmd, key] of [['scopes','frameId'], ['variables','variablesReference']]) {
    stage = 'STALE_' + cmd.toUpperCase();
    const rejected = await request(state, cmd, {[key]:state.probe[cmd]}).then(() => false, () => true);
    check(rejected);
    await wait(state, () => state.refused.has(cmd));
  }
  stage = 'END';
  await command('workbench.action.debug.stepOut');
  await wait(state, () => state.terminated && state.disconnected && state.ended && !debug.activeDebugSession);
  stage = 'ADAPTER_NO_EXIT';
  await wait(state, () => state.cleanExit === true);
  stage = 'END';
  check(!debug.activeDebugSession);
  await clearDemoPoint(state, owned);
  if (state.keys) check(state.keys.length === shortcuts.length && !state.waitingForKey);
  const last = decision.locals;
  return {schema:1, installed:true, command:launchCommand, second_start_refused:true, model_before_entry:state.modelReady,
    language:state.doc.languageId, breakpoint_command:'editor.debug.action.toggleBreakpoint',
    disconnect:state.disconnected, adapter_exit_observed:state.cleanExit === true,
    stdout_close_observed:state.stdoutClosed === true, api_version:vscode.version, cli_sha256:state.save?.cli ?? cli, scenario_sha256:scenario,
    source_sha256:hash(state.content), source_reference:state.stops[0].frames[0].source.sourceReference,
    ...(state.save ? {build_inputs_id:state.save.id, loaded_before_model:state.announced, foreign_refused:state.crossed} : {}),
    ...(state.conditional ? {conditional:{line:seen[2].line, sku:seen[2].locals.get('Пара.Ключ'),
      requested:seen[2].locals.get('Пара.Значение'), available:seen[2].locals.get('Остатки[Пара.Ключ]'),
      removed:true}} : {}),
    lines:seen.map(s => s.line), callers:seen.map(s => s.caller), reasons:seen.map(s => s.reason),
    variables:seen.map(s => s.method), breakpoint, document:last.get('Действие.document'),
    expected_revision:last.get('Действие.expected_revision'), revision:last.get('Состояние.Ревизия'),
    sku:last.get('Пара.Ключ'), requested:last.get('Пара.Значение'), available:last.get('Остатки[Пара.Ключ]'),
    movements:last.get('Движения.Количество()'), stale_frame:state.refused.has('scopes'),
    stale_variables:state.refused.has('variables'), terminated:state.terminated};
}

async function boundedCleanup(operation) {
  let timer;
  try {
    await Promise.race([operation, new Promise(resolve => { timer = setTimeout(resolve, 2000); })]);
  } finally {
    clearTimeout(timer);
  }
}

async function record(state, previous) {
  const subscriptions = [];
  let timer, result;
  try {
    const timeout = new Promise(resolve => {
      timer = setTimeout(() => resolve({error:state.failure ?? 'TIMEOUT_' + stage}), previous ? 30000 : 60000);
    });
    result = await Promise.race([run(state, subscriptions, previous), timeout]);
  } catch {
    result = {error:state.failure ?? stage};
  } finally {
    clearTimeout(timer);
    state.closed = true;
    for (const disposable of subscriptions.reverse()) {
      try { disposable.dispose(); } catch { state.failure ??= 'SESSION'; }
    }
    if (state.session && !state.ended) {
      try {
        await boundedCleanup(debug.stopDebugging(state.session));
      } catch {
        state.failure ??= 'SESSION';
      }
    }
  }
  return result;
}

function mayQuit(state) {
  return !state.foreign && localBlankWindow() && !workspace.textDocuments?.some(doc => doc.isDirty) &&
    (!debug.activeDebugSession || (state.session && debug.activeDebugSession.id === state.session.id));
}

function restartRecord(state, observation) {
  return {...(state.keys ? {shortcuts:state.keys} : {}),
    fresh_session:true, fresh_source_uri:true, points_cleared:true, reused_numbers:true,
    old_requests_rejected:state.rejected, current_requests_verified:true, observation};
}

async function observe(context) {
  let state = {stops:[], refused:new Set()};
  const owner = await privateWindow(context);
  try {
    if (!mayQuit(state)) {
      state.foreign = true;
      return;
    }
    const profile = await privateRoot(context, owner);
    let result = await record(state);
    if (!result.error && !state.failure && !state.foreign) {
      await privateRoot(context, profile);
      const previous = state;
      const first = result;
      state = {stops:[], refused:new Set()};
      const second = await record(state, previous);
      result = second.error ? second : {...first, schema:state.save?.history ? 5 : state.save ? 4 : windows ? 2 : 3,
        restart:restartRecord(state, second)};
      if (!result.error && !state.failure && !state.foreign && state.save?.history) {
        await privateRoot(context, profile);
        const lastSave = state;
        state = {snapshot:true, stops:[], refused:new Set()};
        const snapshot = await record(state, lastSave);
        if (snapshot.error) result = snapshot;
        else {
          check(previous.id !== state.id && previous.doc !== state.doc && previous.content !== state.content);
          result.snapshot = restartRecord(state, snapshot);
        }
      }
    }
    await privateRoot(context, profile);
    if (!emptyWindow()) state.failure ??= 'WORKSPACE';
    if (debug.activeDebugSession) state.failure ??= 'SESSION';
    const observation = state.failure && !result.error ? {error:state.failure} : result;
    await fs.writeFile(path.join(root, 'observation.json'), JSON.stringify(observation) + '\n',
      {flag:'wx',mode:0o600});
  } finally {
    if (mayQuit(state)) {
      await privateWindow(context, owner);
      if (mayQuit(state)) await boundedCleanup(vscode.commands.executeCommand('workbench.action.quit'));
    }
  }
}

// Return from activation first so the host can activate the debugger and quit.
exports.activate = context => { void observe(context).catch(() => undefined); };
