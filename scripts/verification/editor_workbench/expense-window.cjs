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
const root = process.env.RENTGEN_EXPENSE_PROFILE;
const cli = process.env.RENTGEN_EXPENSE_CLI_SHA256;
const scenario = process.env.RENTGEN_EXPENSE_SCENARIO_SHA256;
const source = process.env.RENTGEN_EXPENSE_SOURCE_SHA256;
const hash = bytes => createHash('sha256').update(bytes).digest('hex');
const command = id => vscode.commands.executeCommand(id);
const config = Object.freeze({type, request:'launch', name:'Расходная накладная · шаг 6',
  stopOnEntry:true, sourceSha256:source, scenarioSha256:scenario});
let stage = 'PROFILE';

function check(value) {
  if (!value) throw new Error(stage);
}

async function privateRoot() {
  check(process.platform === 'linux' && process.arch === 'x64' && process.getuid() !== 0);
  check(path.isAbsolute(root) && root !== __dirname && await fs.realpath(root) === root);
  const dir = await fs.lstat(root);
  check(dir.isDirectory() && dir.uid === process.getuid() && (dir.mode & 0o7777) === 0o700);
}

const launchCommand = 'rentgenExpense.debugDemo';

function emptyWindow() {
  return vscode.env.uiKind === vscode.UIKind.Desktop && !vscode.env.remoteName &&
    workspace.isTrusted === true && !workspace.workspaceFile && !workspace.workspaceFolders?.length;
}

function allowed(value) {
  return value && Object.keys(config).every(key => value[key] === config[key]) &&
    Object.keys(value).every(key => Object.hasOwn(config, key) ||
      ['__sessionId','__configurationTarget','__origin'].includes(key) ||
      (key === 'noDebug' && value[key] === false));
}

function moduleSource(value) {
  return value?.name === 'Module.bsl' && value.sourceReference === 1 && value.path === undefined &&
    value.checksums?.length === 1 && value.checksums[0].algorithm === 'SHA256' &&
    value.checksums[0].checksum === source;
}

// The adapter may answer launch after configurationDone. Attribute replies to
// the request's stop, including any late traffic from a previous variables view.
function tracker(state) {
  const pending = new Map();
  let movement;
  function receive(message) {
    if (message.type === 'event') {
      if (message.event === 'stopped') {
        const {threadId, reason, hitBreakpointIds} = message.body;
        check(state.stops.length < 4 && movement === ['launch','next','continue','stepBack'][state.stops.length]);
        check(threadId === 1 && message.body.allThreadsStopped === true);
        if (reason === 'breakpoint') check(hitBreakpointIds?.length === 1 && hitBreakpointIds[0] === 93);
        state.stops.push({reason, frames:[], scopes:new Map(), variables:new Map()});
        movement = undefined;
      } else if (message.event === 'terminated') {
        check(movement === 'stepOut' && state.stops.length === 4);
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
    if (cmd === 'setBreakpoints') {
      if (args.breakpoints.length === 1 && args.breakpoints[0].line === 93) {
        const bp = body?.breakpoints?.[0];
        state.breakpoint = success && body.breakpoints.length === 1 && bp.verified === true &&
          bp.line === 93 && bp.id === 93 && moduleSource(bp.source);
      }
    } else if (['launch','next','continue','stepBack','stepOut'].includes(cmd)) {
      check(success && !movement && (cmd === 'launch' ? allowed(args) : args.threadId === 1));
      movement = cmd;
    } else if (cmd === 'disconnect') {
      check(success && state.terminated);
      state.disconnected = true;
    } else if (cmd === 'source') {
      check(success && args.sourceReference === 1 && body.mimeType === 'text/x-rentgen-expense-bsl' &&
        body.content.startsWith('\uFEFF') &&
        hash(body.content) === source);
      state.content = body.content;
    } else if (cmd === 'stackTrace') {
      check(success && args.threadId === 1 && body.totalFrames === 2);
      body.stackFrames.forEach((frame, i) => {
        const index = (args.startFrame ?? 0) + i;
        check(index < 2 && moduleSource(frame.source) && Number.isSafeInteger(frame.id));
        stop.frames[index] = structuredClone(frame);
      });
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
      if (message.type === 'request') pending.set(message.seq, {cmd:message.command,
        args:message.arguments ?? {}, stop:state.stops.at(-1)});
    },
    onDidSendMessage(message) {
      try { receive(message); } catch {
        const key = message.type === 'event' ? message.event : message.command;
        const known = ['source','stackTrace','launch','stopped','terminated','next','continue',
          'stepBack','stepOut','setBreakpoints','scopes','variables','disconnect'];
        state.failure ??= known.includes(key) ? 'DAP_' + key.toUpperCase() : 'DAP_PROTOCOL';
      }
    },
    onError() { state.failure ??= 'ADAPTER_ERROR'; },
    onExit(code) {
      if (code !== undefined && code !== 0) state.failure ??= 'ADAPTER_ERROR';
      if (code === 0) state.cleanExit = true;
    }
  };
}

async function wait(state, read, optionalMs) {
  const end = Date.now() + (optionalMs ?? 8000);
  do {
    check(!state.failure && !state.closed && emptyWindow());
    const value = read();
    if (value) return value;
    await delay(25);
  } while (Date.now() < end);
  check(optionalMs !== undefined);
}

function active(state, frame) {
  const item = debug.activeStackItem;
  return debug.activeDebugSession?.id === state.id && item?.session.id === state.id &&
    item.threadId === 1 && item.frameId === frame.id;
}

function visible(uri, line) {
  const editor = window.activeTextEditor;
  const actual = editor?.document.uri;
  // A reference-only source may use its display name as the editor path.
  // The session and source reference in the debug URI must still match.
  return actual?.scheme === 'debug' && !actual.authority && !actual.fragment &&
    actual.query === uri.query && [uri.path, 'Module.bsl', '/Module.bsl'].includes(actual.path) &&
    window.visibleTextEditors.includes(editor) &&
    editor.selections.length === 1 && editor.selection.active.line + 1 === line &&
    editor.visibleRanges.some(range => range.contains(editor.selection.active)) && editor.document;
}

async function inspect(state, index, line, reason) {
  stage = 'STACK_' + line;
  const stop = await wait(state, () => {
    const value = state.stops[index];
    return value?.frames[0] && value.frames[1] && value;
  });
  const [top, caller] = stop.frames;
  check(stop.reason === reason && top.name === 'ПрименитьКоманду' && top.line === line &&
    caller.name === 'РассчитатьШаги' && caller.line === 48 && top.id !== caller.id);
  stage = 'FOCUS_' + line;
  await wait(state, () => active(state, top));
  stage = 'URI_' + line;
  const uri = debug.asDebugSourceUri(top.source, state.session);
  check(uri.scheme === 'debug' && uri.query);
  stage = 'SOURCE_' + line;
  await wait(state, () => state.content);
  stage = 'SELECTION_' + line;
  const doc = await wait(state, () => visible(uri, line));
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
    const {scopes} = await state.session.customRequest('scopes', {frameId:top.id});
    await state.session.customRequest('variables', {variablesReference:scopes[0].variablesReference});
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
    locals.get('Пара.Значение') === 110000 && locals.get('Остатки[Пара.Ключ]') === 107500);
  check(active(state, top) && visible(uri, line) === doc && !doc.isDirty &&
    doc.version === state.version && state.stops.length === index + 1);
  return {line:top.line, caller:caller.line, reason:stop.reason, method, locals,
    frame:top.id, reference:values.reference};
}

async function setBreakpoint(state) {
  stage = 'BREAKPOINT';
  const editor = window.activeTextEditor;
  check(editor?.document === state.doc && state.doc.languageId === 'rentgen-expense-bsl');
  const where = new vscode.Position(92, 0);
  editor.selection = new vscode.Selection(where, where);
  editor.revealRange(editor.selection);
  await wait(state, () => visible(state.doc.uri, 93));
  await command('editor.debug.action.toggleBreakpoint');
  // The visible IDE breakpoint must be verified by the installed debugger.
  // A custom setBreakpoints call could hide a broken editor-to-source mapping.
  await wait(state, () => state.breakpoint !== undefined);
  check(state.breakpoint);
  await wait(state, () => debug.breakpoints.some(item => item.enabled && item.location?.range.start.line === 92 &&
    item.location.uri.toString() === state.doc.uri.toString()));
  return 'ide';
}

async function run(state, subscriptions) {
  stage = 'ENV';
  check(emptyWindow() && !debug.activeDebugSession && !debug.breakpoints.length && vscode.version === '1.135.0');
  check([cli,scenario,source].every(value => typeof value === 'string' && /^[0-9a-f]{64}$/.test(value)));
  const product = vscode.extensions.getExtension('rentgen.expense-debug');
  stage = 'EXTENSION';
  check(product && product.extensionPath === process.env.RENTGEN_EXPENSE_EXTENSION &&
    product.packageJSON.version === '0.0.1' && product.extensionUri.scheme === 'file');
  function bind(session) {
    check(!state.failure && !state.closed && emptyWindow() && session.type === type && !session.workspaceFolder &&
      !session.parentSession && allowed(session.configuration) && (!state.id || session.id === state.id));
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
      state.failure ??= 'SESSION';
    }
  }));
  subscriptions.push(debug.onDidTerminateDebugSession(session => {
    if (session.id === state.id) state.ended = true;
  }));
  subscriptions.push(workspace.onDidChangeWorkspaceFolders(() => { state.failure ??= 'WORKSPACE'; }));

  stage = 'START';
  check(await command(launchCommand) === true);
  await wait(state, () => product.isActive && state.session);
  const seen = [await inspect(state, 0, 67, 'entry')];
  stage = 'BUSY';
  check(await command(launchCommand) === false && debug.activeDebugSession?.id === state.id);
  stage = 'STEP_OVER';
  await command('workbench.action.debug.stepOver');
  seen.push(await inspect(state, 1, 71, 'step'));
  const breakpoint = await setBreakpoint(state);
  stage = 'CONTINUE';
  await command('workbench.action.debug.continue');
  seen.push(await inspect(state, 2, 93, 'breakpoint'));
  stage = 'BACK';
  await command('workbench.action.debug.stepBack');
  seen.push(await inspect(state, 3, 92, 'step'));

  stage = 'STALE';
  check(new Set(seen.map(s => s.frame)).size === 4 && new Set(seen.map(s => s.reference)).size === 4);
  state.probe = {scopes:seen[2].frame, variables:seen[2].reference};
  for (const [cmd, key] of [['scopes','frameId'], ['variables','variablesReference']]) {
    stage = 'STALE_' + cmd.toUpperCase();
    const rejected = await state.session.customRequest(cmd, {[key]:state.probe[cmd]}).then(() => false, () => true);
    check(rejected);
    await wait(state, () => state.refused.has(cmd));
  }
  stage = 'END';
  await command('workbench.action.debug.stepOut');
  await wait(state, () => state.terminated && state.disconnected && state.ended && !debug.activeDebugSession);
  await wait(state, () => state.cleanExit, 1000);
  const last = seen[2].locals;
  return {schema:1, installed:true, command:launchCommand, second_start_refused:true,
    language:state.doc.languageId, breakpoint_command:'editor.debug.action.toggleBreakpoint',
    disconnect:state.disconnected, adapter_exit_observed:state.cleanExit === true, api_version:vscode.version, cli_sha256:cli, scenario_sha256:scenario,
    source_sha256:hash(state.content), source_reference:state.stops[0].frames[0].source.sourceReference,
    lines:seen.map(s => s.line), callers:seen.map(s => s.caller), reasons:seen.map(s => s.reason),
    variables:seen.map(s => s.method), breakpoint, document:last.get('Действие.document'),
    expected_revision:last.get('Действие.expected_revision'), revision:last.get('Состояние.Ревизия'),
    sku:last.get('Пара.Ключ'), requested:last.get('Пара.Значение'), available:last.get('Остатки[Пара.Ключ]'),
    movements:last.get('Движения.Количество()'), stale_frame:state.refused.has('scopes'),
    stale_variables:state.refused.has('variables'), terminated:state.terminated};
}

async function record() {
  const state = {stops:[], refused:new Set()};
  const subscriptions = [];
  let timer, result;
  try {
    const timeout = new Promise(resolve => {
      timer = setTimeout(() => resolve({error:state.failure ?? 'TIMEOUT_' + stage}), 60000);
    });
    result = await Promise.race([run(state, subscriptions), timeout]);
  } catch {
    result = {error:state.failure ?? stage};
  } finally {
    clearTimeout(timer);
    state.closed = true;
    for (const disposable of subscriptions.reverse()) disposable.dispose();
    if (state.session && !state.ended) {
      await Promise.race([debug.stopDebugging(state.session).then(undefined, () => {}), delay(2000)]);
    }
  }
  await privateRoot();
  await fs.writeFile(path.join(root, 'observation.json'), JSON.stringify(result) + '\n', {flag:'wx',mode:0o600});
}

async function observe(context) {
  check(context.extensionMode === vscode.ExtensionMode.Development && context.extensionPath === __dirname &&
    context.extension.id === 'rentgen.expense-window-observer');
  await privateRoot();
  const owned = emptyWindow() && !debug.activeDebugSession;
  try {
    await record();
  } finally {
    // Loading the observer in a project must never close a user's window.
    if (owned && emptyWindow()) await command('workbench.action.quit');
  }
}

// Return from activation first so the host can activate the debugger and quit.
exports.activate = context => { void observe(context).catch(() => undefined); };
