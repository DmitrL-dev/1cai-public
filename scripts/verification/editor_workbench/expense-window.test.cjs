'use strict';
// Guard tests only. The hosted VSCodium run owns all debug UI assertions.
const test = require('node:test');
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const {readFileSync} = require('node:fs');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const {compileFunction} = require('node:vm');
const filename = path.join(__dirname, 'expense-window.cjs');
const load = compileFunction(readFileSync(filename, 'utf8') +
  '\nreturn {savedBuild, layout, privateRoot, installed, wait, request, sameFile, observe, moduleSource, moduleUri, tracker, inspect, setBreakpoint, confirmedPoints, previousSession, clearDemoPoint, keyTarget, observeKey};',
  ['exports','require','__dirname','process','Date'], {filename});

function fixture(temp, platform = process.platform, options = {}) {
  const windows = platform === 'win32';
  const paths = windows ? path.win32 : path.posix;
  const base = paths.join(temp, windows ? 'rg-ed-0123456789ab' : 'expense-codium');
  const observer = paths.join(base, 'observer');
  const profile = paths.join(base, 'profile');
  const user = paths.join(base, windows ? 'editor-user' : 'user-data');
  const extension = paths.join(base, 'extensions', 'rentgen.expense-debug-0.0.1');
  const env = {RENTGEN_EXPENSE_PROFILE:profile, RENTGEN_EXPENSE_RUNNER_TEMP:temp,
    RENTGEN_EXPENSE_EXTENSION:extension, ...options.env};
  const api = {ExtensionMode:{Development:2}, env:{uiKind:1}, UIKind:{Desktop:1},
    workspace:{isTrusted:true, textDocuments:[]}, window:{visibleTextEditors:[]}, debug:{}};
  const id = 'rentgen.expense-window-observer';
  const context = {extensionMode:2, extension:{id}, extensionPath:observer,
    extensionUri:{scheme:'file', fsPath:observer},
    globalStorageUri:{scheme:'file', fsPath:paths.join(user, 'User', 'globalStorage', id)}};
  const product = {id:'rentgen.expense-debug', packageJSON:{version:'0.0.1'},
    extensionPath:extension, extensionUri:{scheme:'file', fsPath:extension}};
  const guards = load({}, name => name === 'vscode' ? api : name === 'node:path' ? paths : require(name),
    options.observer ?? observer, {platform, arch:options.arch ?? 'x64', env,
      getuid:windows ? undefined : process.getuid}, options.clock ?? Date);
  return {base, observer, profile, user, extension, context, product, api, ...guards};
}

test('Linux keys require our private display, one exact owner and the installed executable', async () => {
  const base = '/runner/expense-codium';
  const title = 'Rentgen-' + 'a'.repeat(32);
  const env = {DISPLAY:':99', XAUTHORITY:'/runner/expense-screen/Xauthority', RENTGEN_EXPENSE_KEY_TITLE:title};
  const {keyTarget} = fixture('/runner', 'linux');
  for (const field of Object.keys(env)) {
    for (const bad of [null, '', ':0', 'remote:99', '../Xauthority', '.*', title + 'a']) {
      await assert.rejects(keyTarget(base, {...env, [field]:bad}, () => '12\n', () => base + '/editor/codium'));
    }
  }
  for (const bad of ['15\n24\n', '0\n', '99\n\n', '4294967296\n', '0x44\n', ' 19\n', '98', '']) {
    for (const target of ['search', 'getwindowpid']) {
      await assert.rejects(keyTarget(base, env, op => op === target ? bad : '1\n', () => base + '/editor/codium'));
    }
  }
  const find = (...args) => {
    assert.ok(['search', 'getwindowpid'].includes(args[0]));
    if (args[0] === 'search') {
      assert.deepEqual(args, ['search', '--onlyvisible', '--name', title]);
      return '231\n';
    }
    assert.deepEqual(args, ['getwindowpid', '231']);
    return '16\n';
  };
  await assert.rejects(keyTarget(base, env, find, () => '/foreign/editor/codium'));
  assert.equal(await keyTarget(base, env, find, exe => {
    assert.equal(exe, '/proc/16/exe');
    return base + '/editor/codium';
  }), '231');
  await assert.rejects(fixture('D:\\Runner', 'win32').keyTarget(base, env, find, () => base + '/editor/codium'));
});

test('only a matching DAP request confirms a pending keyboard action, once', () => {
  const {observeKey} = fixture('/runner', 'linux');
  for (const request of ['next', 'setBreakpoints', 'continue']) {
    const item = {request};
    const state = {keys:[]};
    observeKey(state, request);
    state.waitingForKey = item;
    observeKey(state, 'stackTrace');
    assert.deepEqual(state.keys, []);
    observeKey(state, request);
    observeKey(state, request);
    assert.deepEqual(state.keys, [item]);
    assert.equal(state.waitingForKey, undefined);
  }
});

const content = '\uFEFFМодуль\n';
const checksum = createHash('sha256').update(content).digest('hex');
const scenarioHash = createHash('sha256').update('scenario').digest('hex');

function sourceProbe(clock) {
  const f = fixture('D:\\Runner', 'win32', {env:{
    RENTGEN_EXPENSE_SOURCE_SHA256:checksum, RENTGEN_EXPENSE_SCENARIO_SHA256:scenarioHash}, clock});
  const state = {stops:[]};
  const probe = f.tracker(state);
  return {f, state, probe,
    send(seq, ref = 1) {
      probe.onWillReceiveMessage({type:'request', seq, command:'source', arguments:{sourceReference:ref}});
    },
    reply(seq, change = {}) {
      probe.onDidSendMessage({type:'response', command:'source', request_seq:seq, success:true,
        body:{mimeType:'text/x-rentgen-expense-bsl', content, ...change}});
    }};
}

for (const [host, system] of [['/runner','linux'], ['D:\\Runner','win32']]) {
  test(system + ': saved sources carry the exact same build from announcement through model readiness', () => {
    const env = {RENTGEN_EXPENSE_CLI_SHA256:'a'.repeat(64), RENTGEN_EXPENSE_SECOND_CLI_SHA256:'b'.repeat(64),
      RENTGEN_EXPENSE_BUILD_INPUTS_ID:'c'.repeat(64), RENTGEN_EXPENSE_SECOND_BUILD_INPUTS_ID:'d'.repeat(64),
      RENTGEN_EXPENSE_SOURCE_SHA256:checksum, RENTGEN_EXPENSE_SCENARIO_SHA256:scenarioHash};
    const firstText = '\uFEFFИсходный модуль\n';
    const firstHash = createHash('sha256').update(firstText).digest('hex');
    const pins = {RENTGEN_EXPENSE_SNAPSHOT_SOURCE_SHA256:firstHash, RENTGEN_EXPENSE_SNAPSHOT_BUILD_INPUTS_ID:'e'.repeat(64),
      RENTGEN_EXPENSE_SNAPSHOT_CLI_SHA256:'f'.repeat(64)};
    const legacy = fixture(host, system, {env});
    assert.equal(legacy.savedBuild(false).history, false);
    assert.throws(() => legacy.savedBuild(true, true));
    const f = fixture(host, system, {env:{...env, ...pins}});
    assert.throws(() => f.savedBuild(false, true));
    for (const [second, snapshot] of [[false, false], [true, false], [true, true]]) {
      const text = snapshot ? firstText : content;
      const digest = snapshot ? firstHash : checksum;
      for (const variant of ['ok','missing','repeated','foreign','bare','stale','wrongReady','accepted','wrongError',
        ...(snapshot ? ['oldText','oldHash','oldReady'] : [])]) {
        const save = f.savedBuild(second, snapshot);
        assert.equal(save.command, snapshot ? 'rentgenExpense.debugSnapshot' : second ? 'rentgenExpense.debugSave2' : 'rentgenExpense.debugSave1');
        assert.equal(save.id, snapshot ? pins.RENTGEN_EXPENSE_SNAPSHOT_BUILD_INPUTS_ID :
          second ? env.RENTGEN_EXPENSE_SECOND_BUILD_INPUTS_ID : env.RENTGEN_EXPENSE_BUILD_INPUTS_ID);
        assert.equal(save.config.sourceSha256, digest);
        const state = {save, stops:[]};
        const probe = f.tracker(state);
        const request = (seq, command, args) => probe.onWillReceiveMessage({type:'request', seq, command, arguments:args});
        const reply = (seq, command, body) => probe.onDidSendMessage({type:'response', request_seq:seq, command, success:true, body});
        const src = {name:'Module.bsl', path:'/Module.bsl', sourceReference:1,
          checksums:[{algorithm:'SHA256', checksum:variant === 'oldHash' ? checksum : digest}], adapterData:{buildInputsId:save.id}};
        const other = {...src, adapterData:{buildInputsId:save.other}};
        request(1, 'launch', save.config);
        const loaded = {type:'event', event:'loadedSource', body:{reason:'new', source:variant === 'foreign' ? other : src}};
        if (variant !== 'missing') probe.onDidSendMessage(loaded);
        if (variant === 'repeated') probe.onDidSendMessage(loaded);
        reply(1, 'launch', {});
        request(2, 'source', {sourceReference:1, source:variant === 'bare' ? undefined : variant === 'stale' ? other : src});
        reply(2, 'source', {mimeType:'text/x-rentgen-expense-bsl', content:variant === 'oldText' ? content : text});
        request(3, 'rentgenModelReady', {sourceSha256:variant === 'oldReady' ? checksum : digest, buildInputsId:variant === 'wrongReady' ? save.other : save.id});
        reply(3, 'rentgenModelReady', {});
        if (!['ok','accepted','wrongError'].includes(variant)) {
          assert.ok(state.failure, variant);
          continue;
        }
        assert.equal(state.modelReady, true);
        assert.equal(state.content, text);
        assert.equal(state.failure, undefined);
        const wrong = [other];
        if (snapshot) {
          const oldChecksums = [{algorithm:'SHA256', checksum}];
          wrong.push({...src, checksums:oldChecksums}, {...other, checksums:oldChecksums});
        }
        let seq = 3;
        for (const bad of wrong) {
          for (const [i, cmd] of ['source','setBreakpoints'].entries()) {
            state.foreignProbe = {cmd, id:bad.adapterData.buildInputsId, checksum:bad.checksums[0].checksum};
            request(++seq, cmd, {source:bad, ...(i ? {breakpoints:[{line:snapshot ? 93 : 94}]} : {sourceReference:1})});
            probe.onDidSendMessage({type:'response', command:cmd, request_seq:seq, success:variant === 'accepted',
              message:variant === 'wrongError' ? 'DAP_INVALID_REQUEST' : 'DAP_STALE_REFERENCE'});
            if (variant === 'ok') {
              assert.equal(state.foreignProbe.refused, true);
              assert.equal(state.failure, undefined);
            } else assert.ok(state.failure, variant);
          }
        }
      }
    }
    for (const bad of [{RENTGEN_EXPENSE_SNAPSHOT_SOURCE_SHA256:checksum},
      {RENTGEN_EXPENSE_SNAPSHOT_CLI_SHA256:env.RENTGEN_EXPENSE_SECOND_CLI_SHA256},
      {RENTGEN_EXPENSE_SNAPSHOT_BUILD_INPUTS_ID:env.RENTGEN_EXPENSE_BUILD_INPUTS_ID},
      ...Object.keys(pins).map(key => ({[key]:undefined}))]) {
      assert.throws(() => fixture(host, system, {env:{...env,...pins,...bad}}).savedBuild(false));
    }
    for (const bad of [{RENTGEN_EXPENSE_SECOND_CLI_SHA256:env.RENTGEN_EXPENSE_CLI_SHA256},
      {RENTGEN_EXPENSE_SECOND_BUILD_INPUTS_ID:env.RENTGEN_EXPENSE_BUILD_INPUTS_ID},
      {RENTGEN_EXPENSE_BUILD_INPUTS_ID:undefined}]) {
      assert.throws(() => fixture(host, system, {env:{...env,...bad}}).savedBuild(false));
    }
  });
}

test('only a verified source followed by one ready reply permits the first stop', () => {
  for (const variant of ['ok', 'early', 'pending', 'wrong', 'missing', 'late', 'repeat', 'denied', 'cleanup']) {
    const {state, probe, send, reply} = sourceProbe();
    const request = (seq, command, args) => probe.onWillReceiveMessage({type:'request', seq, command, arguments:args});
    const response = (seq, command, success = true) =>
      probe.onDidSendMessage({type:'response', command, request_seq:seq, success, body:{}});
    request(1, 'launch', {type:'rentgen-expense', request:'launch', name:'Расходная накладная · шаг 6',
      stopOnEntry:true, sourceSha256:checksum, scenarioSha256:scenarioHash, rentgenWaitForModel:true});
    if (variant !== 'early') response(1, 'launch');
    send(2);
    if (variant !== 'pending') reply(2);
    if (variant === 'early') response(1, 'launch');
    const ready = seq => request(seq, 'rentgenModelReady', {sourceSha256:variant === 'wrong' ? 'other' : checksum});
    if (variant === 'cleanup') {
      request(3, 'disconnect', {});
      assert.equal(state.failure, 'MODEL_CHECK');
      probe.onError(new Error('read error'));
      probe.onExit(2);
      response(3, 'disconnect');
      assert.equal(state.failure, 'MODEL_CHECK');
      assert.equal(state.disconnected, undefined);
      continue;
    }
    if (variant !== 'missing') {
      ready(3);
      if (variant === 'pending') reply(2);
      if (variant !== 'late') response(3, 'rentgenModelReady', variant !== 'denied');
    }
    if (variant === 'repeat') ready(4);
    probe.onDidSendMessage({type:'event', event:'stopped', body:{reason:'entry', threadId:1, allThreadsStopped:true}});
    if (variant === 'late') response(3, 'rentgenModelReady');
    if (variant === 'ok') {
      assert.equal(state.failure, undefined);
      assert.equal(state.modelReady, true);
      assert.equal(state.stops.length, 1);
    } else {
      assert.equal(state.failure, ['missing', 'late'].includes(variant) ? 'DAP_STOPPED' : 'DAP_RENTGENMODELREADY', variant);
    }
  }
});

test('the host closes stdout on both sides of exit, only after a confirmed disconnect', () => {
  function finish() {
    const {probe, state} = sourceProbe();
    state.stops = [{}, {}, {}, {}];
    probe.onWillReceiveMessage({type:'request', seq:1, command:'stepOut', arguments:{threadId:1}});
    probe.onDidSendMessage({type:'response', request_seq:1, command:'stepOut', success:true, body:{}});
    probe.onDidSendMessage({type:'event', event:'terminated', body:{}});
    probe.onWillReceiveMessage({type:'request', seq:2, command:'disconnect'});
    const reply = () => probe.onDidSendMessage({type:'response', request_seq:2, command:'disconnect', success:true});
    assert.equal(state.terminated, true);
    return {state, probe, reply, close:() => probe.onError(new Error('read error'))};
  }
  for (const order of ['close-first','exit-first','exit-only']) {
    const {state, probe, reply, close} = finish();
    reply();
    if (order === 'close-first') {
      close();
      assert.equal(state.cleanExit, undefined);
    }
    probe.onExit(0);
    if (order === 'exit-first') close();
    assert.equal(state.disconnected, true);
    assert.equal(state.cleanExit, true);
    assert.equal(state.stdoutClosed, order === 'exit-only' ? undefined : true);
    assert.equal(state.failure, undefined);
  }
  for (const [expected, fail] of [
    ['CLOSE_TERM', ({close, reply}) => { close(); reply(); }],
    ['ORDER_TERM', ({probe, reply}) => { probe.onExit(0); reply(); }],
    ['CLOSE_END', ({reply, close}) => { reply(); close(); close(); }],
    ['ERROR_END', ({probe, reply}) => { reply(); probe.onError(new Error('read error: private')); }],
    ['EXIT2_END', ({probe, reply, close}) => { reply(); close(); probe.onExit(2); }],
    ['EXIT_END', ({probe, reply}) => { reply(); probe.onExit(1); }],
    ['SIGNAL_END', ({probe, reply}) => { reply(); probe.onExit(undefined); }],
    ['SIGNAL_END', ({probe, reply}) => { reply(); probe.onExit(0, 'SIGTERM'); }],
    ['ORDER_END', ({probe, reply}) => { reply(); probe.onExit(0); probe.onExit(0); }],
  ]) {
    const t = finish();
    fail(t);
    t.probe.onError(new Error('private'));
    assert.equal(t.state.failure, 'ADAPTER_' + expected);
  }
  const t = sourceProbe();
  t.probe.onError(new Error('read error'));
  assert.equal(t.state.failure, 'ADAPTER_CLOSE_START');
});

test('the virtual module uses one exact DAP label and a debug URI', () => {
  const {f} = sourceProbe();
  const value = {name:'Module.bsl', path:'/Module.bsl', sourceReference:1, checksums:[{algorithm:'SHA256', checksum}]};
  assert.equal(f.moduleSource(value), true);
  for (const change of [{name:'Other.bsl'}, {path:undefined}, {path:'Module.bsl'}, {path:'//Module.bsl'}, {path:'../Module.bsl'},
    {sourceReference:2}, {checksums:[]}, {checksums:[{algorithm:'SHA256', checksum:'0'.repeat(64)}]}]) {
    assert.equal(f.moduleSource({...value, ...change}), false);
  }
  const uri = {scheme:'debug', path:'/Module.bsl', query:'session=one&ref=1'};
  assert.equal(f.moduleUri(uri, 'one'), true);
  assert.equal(f.moduleUri({...uri, path:'Module.bsl'}, 'one'), true);
  for (const change of [{scheme:'file'}, {path:''}, {path:'/other/Module.bsl'}, {authority:'host'},
    {query:''}, {fragment:'other'}, {query:'session=two&ref=1'}, {query:'session=one&ref=2'},
    {query:'ref=1&session=one'}, {query:'session=one&ref=1&ref=1'}])
    assert.equal(f.moduleUri({...uri, ...change}, 'one'), false);
});

function entryProbe() {
  // Advance through the first polling interval without waiting for a real IDE.
  let now = 0;
  const sample = sourceProbe({now:() => (now += 9000)});
  const {f, state, probe} = sample;
  const source = {name:'Module.bsl', path:'/Module.bsl', sourceReference:1, checksums:[{algorithm:'SHA256', checksum}]};
  const top = {id:5, name:'ПрименитьКоманду', source, line:67, column:1};
  const caller = {id:6, name:'РассчитатьШаги', source, line:48, column:1};
  state.stops.push({reason:'entry', frames:[top, caller]});
  state.id = 'one';
  state.session = {id:state.id};
  const uri = {scheme:'debug', path:'/Module.bsl', query:'session=one&ref=1'};
  f.api.debug.asDebugSourceUri = () => uri;
  f.api.debug.activeDebugSession = state.session;
  f.api.debug.activeStackItem = {session:state.session, threadId:1, frameId:top.id};
  f.api.TabInputText = class { constructor(uri) { this.uri = uri; } };
  f.api.window.tabGroups = {all:[]};
  return {...sample, uri, top, caller,
    inspect:() => f.inspect(state, 0, 67, 'entry', f.product),
    stack(seq, startFrame = 0, levels = 1) {
      probe.onWillReceiveMessage({type:'request', command:'stackTrace', seq, arguments:{threadId:1, startFrame, levels}});
    },
    frames(seq, ...stackFrames) {
      probe.onDidSendMessage({type:'response', command:'stackTrace', request_seq:seq, success:true,
        body:{totalFrames:2, stackFrames}});
    }};
}

test('missing source distinguishes top-frame lookup, matching reply and zero column', async () => {
  const p = entryProbe();
  p.stack(1, 1);
  p.frames(1, p.caller);
  await assert.rejects(p.inspect(), /ENTRY_STACK_REQUEST_67/);
  p.stack(2);
  p.stack(3, 0, 2);
  p.frames(3, p.top, p.caller);
  await assert.rejects(p.inspect(), /ENTRY_STACK_REPLY_67/);
  p.frames(2, {...p.top, column:0});
  await assert.rejects(p.inspect(), /ENTRY_COLUMN_67/);
  const valid = entryProbe();
  valid.stack(1);
  valid.frames(1, valid.top);
  await assert.rejects(valid.inspect(), /SOURCE_REQUEST_67/);
});

test('automatic source does not require a one-frame lookup or an observer request', async () => {
  const p = entryProbe();
  p.send(1);
  await assert.rejects(p.inspect(), /SOURCE_REPLY_67/);
  p.reply(1);
  const other = {...p.uri, query:'session=other&ref=1'};
  p.f.api.workspace.textDocuments.push({uri:other});
  await assert.rejects(p.inspect(), /OPEN_67/);
  p.f.api.workspace.textDocuments.push({uri:p.uri, languageId:'rentgen-expense-bsl', getText:() => content});
  await assert.rejects(p.inspect(), /NO_EDITOR_67/);
  p.f.api.debug.asDebugSourceUri = () => other;
  await assert.rejects(p.inspect(), /URI_QUERY_67/);
  assert.equal(p.state.failure, undefined);
});

test('diagnose a loaded model separately from a focused selection and a visible caret', async () => {
  const p = entryProbe();
  p.send(1);
  p.reply(1);
  const {workspace, window} = p.f.api;
  const doc = {uri:p.uri, languageId:'plaintext', isDirty:true, getText:() => 'wrong'};
  workspace.textDocuments.push(doc);
  await assert.rejects(p.inspect(), /DIRTY_67/);
  doc.isDirty = false;
  await assert.rejects(p.inspect(), /LANGUAGE_67/);
  doc.languageId = 'rentgen-expense-bsl';
  await assert.rejects(p.inspect(), /CONTENT_67/);
  doc.getText = () => content.slice(1);
  await assert.rejects(p.inspect(), /NO_EDITOR_67/);
  window.activeTextEditor = {document:{uri:{scheme:'file'}}};
  await assert.rejects(p.inspect(), /OTHER_EDITOR_67/);
  const editor = window.activeTextEditor = {document:doc, selections:[], visibleRanges:[]};
  await assert.rejects(p.inspect(), /HIDDEN_67/);
  window.visibleTextEditors.push(editor);
  await assert.rejects(p.inspect(), /SELECTION_67/);
  editor.selection = {active:{line:0, character:0}};
  editor.selections.push(editor.selection);
  await assert.rejects(p.inspect(), /ORIGIN_67/);
  editor.selection.active.line = 1;
  await assert.rejects(p.inspect(), /CARET_67/);
  editor.selection.active.line = 66;
  await assert.rejects(p.inspect(), /VIEWPORT_67/);
  assert.equal(p.state.failure, undefined);
});

function loadedEntry() {
  const p = entryProbe();
  p.send(1);
  p.reply(1);
  const doc = {uri:p.uri, languageId:'rentgen-expense-bsl', getText:() => content};
  p.f.api.workspace.textDocuments.push(doc);
  return {...p, doc};
}

test('missing focus distinguishes visible model, exact text tab and both without reading exports', async () => {
  const p = loadedEntry();
  const {window, TabInputText} = p.f.api;
  let reads = 0;
  Object.defineProperty(p.f.product, 'exports', {get() { reads++; return {entryStage:'REVEALED'}; }});
  const other = {...p.uri, query:'session=other&ref=1'};
  window.visibleTextEditors.push({document:{...p.doc, uri:other}}, {document:p.doc});
  const group = {tabs:[{input:new TabInputText(other)}, {input:{uri:p.uri}}]};
  window.tabGroups.all.push({tabs:[]}, group);
  await assert.rejects(p.inspect(), {message:'NO_EDITOR_VISIBLE_67'});
  group.tabs.push({input:new TabInputText({...p.uri, path:'Module.bsl'})});
  await assert.rejects(p.inspect(), {message:'NO_EDITOR_VISIBLE_TAB_67'});
  window.visibleTextEditors.pop();
  await assert.rejects(p.inspect(), {message:'NO_EDITOR_TAB_67'});
  assert.equal(reads, 0);
  group.tabs.pop();
  await assert.rejects(p.inspect(), {message:'NO_EDITOR_ENTRY_REVEALED_67'});
  assert.equal(reads, 1);
  assert.equal(window.activeTextEditor, undefined);
});

test('only the last failed poll distinguishes the module tab spelling, group and active tab', async () => {
  const p = loadedEntry();
  const {window, TabInputText} = p.f.api;
  const tab = {input:new TabInputText({...p.uri})};
  const group = {tabs:[tab]};
  window.tabGroups.all.push(group);
  let reads = 0, textReads = 0;
  p.doc.getText = () => { textReads++; return content; };
  for (const [docPath, tabPath, groupActive, tabActive, stage, message] of [
    ['Module.bsl', 'Module.bsl', true, true, 'WAIT_TAB', 'TAB_EXACT_G1T1_WAIT_TAB_67'],
    ['Module.bsl', 'Module.bsl', true, true, 'NO_PANE', 'TAB_EXACT_G1T1_NO_PANE_67'],
    ['/Module.bsl', 'Module.bsl', false, true, 'LOST_EDITOR_VISIBLE', 'TAB_SLASH_G0T1_LOST_EDITOR_VISIBLE_67'],
    ['/Module.bsl', '/Module.bsl', false, true, 'REVEALED', 'TAB_EXACT_G0T1_REVEALED_67'],
    ['Module.bsl', '/Module.bsl', false, false, 'TAB_CHANGED', 'TAB_SLASH_G0T0_TAB_CHANGED_67'],
    ['/Module.bsl', 'Module.bsl', true, false, 'SHOW', 'TAB_SLASH_G1T0_SHOW_67']
  ]) {
    p.doc.uri = {...p.uri, path:docPath};
    tab.input.uri = {...p.uri, path:tabPath};
    group.isActive = groupActive;
    tab.isActive = tabActive;
    p.f.product.exports = {get entryStage() { reads++; return stage; }};
    const before = reads;
    await assert.rejects(p.inspect(), {message});
    assert.equal(reads, before + 1);
    assert.equal(textReads, 2 * reads); // Only the usual initial and final model checks.
  }
  assert.equal(window.activeTextEditor, undefined);
  assert.equal(window.visibleTextEditors.length, 0);
});

test('two open module models leave the tab ambiguous in either document order', async () => {
  const p = loadedEntry();
  const {workspace, window, TabInputText} = p.f.api;
  const tab = {input:new TabInputText({...p.uri}), isActive:true};
  window.tabGroups.all.push({tabs:[tab], isActive:true});
  let reads = 0;
  p.f.product.exports = {get entryStage() { reads++; return 'WAIT_TAB'; }};
  const alias = {...p.doc, uri:{...p.uri, path:'Module.bsl'}};
  workspace.textDocuments.push(alias);
  await assert.rejects(p.inspect(), {message:'NO_EDITOR_TAB_67'});
  workspace.textDocuments.reverse();
  await assert.rejects(p.inspect(), {message:'NO_EDITOR_TAB_67'});
  assert.equal(reads, 0);
  alias.isClosed = true;
  workspace.textDocuments.push({...p.doc, uri:{...p.uri, query:'session=other&ref=1'}});
  await assert.rejects(p.inspect(), {message:'TAB_EXACT_G1T1_WAIT_TAB_67'});
  assert.equal(reads, 1);
});

test('ambiguous or incomplete tab observations keep the earlier bounded refusal', async () => {
  const p = loadedEntry();
  const {window, TabInputText} = p.f.api;
  const tab = {input:new TabInputText(p.uri), isActive:true};
  const group = {tabs:[tab], isActive:true};
  window.tabGroups.all.push(group);
  const fallback = () => assert.rejects(p.inspect(), {message:'NO_EDITOR_TAB_67'});
  let reads = 0;
  p.f.product.exports = {get entryStage() { reads++; return 'SHOW'; }};
  window.tabGroups.all.push({tabs:[{...tab, input:new TabInputText({...p.uri, path:'Module.bsl'})}]});
  await fallback();
  window.tabGroups.all.pop();
  window.visibleTextEditors.push({document:{uri:{scheme:'file'}}});
  await fallback();
  window.visibleTextEditors.pop();
  delete group.isActive;
  await fallback();
  group.isActive = true;
  tab.isActive = 1;
  await fallback();
  tab.isActive = true;
  assert.equal(reads, 0);
  for (const value of [undefined, 'SHOW\n::error::private', 'WAIT_TAB_67', {toString:() => 'SHOW'}]) {
    p.f.product.exports = {entryStage:value};
    await fallback();
  }
  p.f.product.exports = {get entryStage() { throw new Error('private'); }};
  await fallback();
});

test('the installed extension cannot supply an unbounded error or claim success', async () => {
  const p = loadedEntry();
  let reads = 0;
  for (const value of ['IDLE', 'PENDING', 'STACK', 'URI', 'OPEN', 'MODEL', 'FOCUS', 'OTHER', 'SHOW',
    'WAIT_TAB', 'TAB_CHANGED', 'SHOW_REJECTED', 'SHOW_RETURNED', 'ACTIVATION_TIMEOUT',
    'SHOW_THROW', 'NO_PANE', 'NO_PANE_AWAY', 'NO_PANE_VISIBLE', 'NO_PANE_BLUR',
    'LOST_EDITOR', 'LOST_EDITOR_AWAY', 'LOST_EDITOR_VISIBLE', 'LOST_EDITOR_BLUR',
    'NATIVE', 'REVEALED', 'GONE', 'FAILED']) {
    p.f.product.exports = {get entryStage() { reads++; return value; }};
    const before = reads;
    await assert.rejects(p.inspect(), {message:'NO_EDITOR_ENTRY_' + value + '_67'});
    assert.equal(reads, before + 1);
  }
  for (const value of [undefined, null, 'OPEN\n::error::private', 'show', 'C:\\private',
    'NO_PANE_BLUR_VISIBLE', 'LOST_EDITOR_AWAY_AWAY', 'NO_PANE\n',
    {toString:() => 'SHOW'}, ['SHOW'], Symbol('SHOW')]) {
    p.f.product.exports = {entryStage:value};
    await assert.rejects(p.inspect(), {message:'NO_EDITOR_67'});
  }
  p.f.product.exports = {get entryStage() { throw new Error('private'); }};
  await assert.rejects(p.inspect(), {message:'NO_EDITOR_67'});
  Object.defineProperty(p.f.product, 'exports', {get() { throw new Error('private'); }});
  await assert.rejects(p.inspect(), {message:'NO_EDITOR_67'});
});

test('a transient missing editor never requests product diagnostics', async () => {
  const p = loadedEntry();
  let reads = 0;
  p.f.product.exports = {get entryStage() { reads++; return 'SHOW'; }};
  p.doc.getText = () => {
    queueMicrotask(() => { p.f.api.window.activeTextEditor = {document:{uri:{scheme:'file'}}}; });
    return content;
  };
  await assert.rejects(p.inspect(), {message:'OTHER_EDITOR_67'});
  assert.equal(reads, 0);
});

function restartProbe() {
  const {f, state, uri} = entryProbe();
  const calls = [];
  const entry = {frame:5, reference:7};
  uri.toString = () => uri.query;
  state.doc = {uri, version:1, isDirty:false};
  Object.assign(state, {entry, version:1, content});
  const editor = {document:state.doc, selections:[{}], selection:{active:{line:66}},
    visibleRanges:[{contains:() => true}]};
  f.api.window.activeTextEditor = editor;
  f.api.window.visibleTextEditors = [editor];
  const old = {closed:true, ended:true, cleanExit:true, disconnected:true, id:'gone', entry:{...entry},
    doc:{uri:{...uri, query:'session=gone&ref=1', toString:() => 'gone'}},
    session:{id:'gone', async customRequest(cmd, args) {
      calls.push(['old', cmd, args]);
      throw new Error('ended');
    }}};
  state.session.customRequest = async (cmd, args) => {
    calls.push(['new', cmd, args]);
    if (cmd === 'source') return {content};
    if (cmd === 'scopes') return {scopes:[{variablesReference:7}]};
    if (cmd === 'variables') return {variables:[{name:'Действие.document', value:'"RN-002"'}]};
    throw new Error('unexpected');
  };
  return {f, old, state, calls};
}

test('identical DAP numbers belong to separate installed sessions', async () => {
  const {f, old, state, calls} = restartProbe();
  assert.deepEqual(await f.previousSession(state, old), ['source','scopes','variables']);
  const commands = [['source',{sourceReference:1}], ['scopes',{frameId:5}], ['variables',{variablesReference:7}]];
  assert.deepEqual(calls, commands.flatMap(([cmd,args]) => [['old',cmd,args],['new',cmd,args]]));
});

test('a reused session, a leaked reply or an unavailable current adapter rejects the restart', async () => {
  for (const change of ['session','document','uri','frame','scope','active','absent',
    'source','scopes','variables','current','stale','wrong']) {
    const {f, old, state} = restartProbe();
    if (change === 'session') old.id = old.session.id = state.id;
    if (change === 'document') old.doc = state.doc;
    if (change === 'uri') old.doc.uri = state.doc.uri;
    if (change === 'frame') old.entry.frame++;
    if (change === 'scope') old.entry.reference++;
    if (change === 'active') old.ended = false;
    if (change === 'absent') delete old.session.customRequest;
    if (['source','scopes','variables'].includes(change)) {
      old.session.customRequest = async cmd => {
        if (cmd === change) return {};
        throw new Error('ended');
      };
    }
    if (change === 'current') state.session.customRequest = async () => ({});
    if (change === 'stale') state.session.customRequest = async () => { throw new Error('ended'); };
    if (change === 'wrong') f.api.debug.activeStackItem.session = old.session;
    await assert.rejects(f.previousSession(state, old));
  }
});

test('only a single owned point can be cleared between installed sessions', async () => {
  for (const change of ['ok', 'none', 'foreign', 'id', 'uri', 'live']) {
    const {f, state} = restartProbe();
    Object.assign(state, {cleanExit:true, disconnected:true, ended:true});
    const debug = f.api.debug;
    debug.activeDebugSession = change === 'live' ? state.session : undefined;
    debug.activeStackItem = undefined;
    const point = {id:'point', enabled:true, location:{uri:state.doc.uri, range:{start:{line:92}}}};
    debug.breakpoints = [point];
    if (change === 'none') debug.breakpoints = [];
    if (change === 'foreign') debug.breakpoints.push({...point, id:'extra'});
    if (change === 'uri') point.location.uri.query = 'session=other&ref=1';
    if (change === 'id') debug.breakpoints = [{...point,id:'another'}];
    const removed = [];
    debug.removeBreakpoints = items => {removed.push(...items); debug.breakpoints = [];};
    if (['ok','none'].includes(change)) await f.clearDemoPoint(state, point);
    else await assert.rejects(f.clearDemoPoint(state, point));
    assert.deepEqual(removed, change === 'ok' ? [point] : []);
  }
});

test('an added condition and the F9 point must both match the latest workbench request', () => {
  const {f, state, top} = entryProbe();
  const source = top.source;
  const conditional = {line:92, condition:'Пара.Значение > Остатки[Пара.Ключ]'};
  const plain = {line:93};
  const ack = line => ({id:line, line, verified:true, source});
  const request = points => ({source, breakpoints:points});
  const confirm = (sent, received) => f.confirmedPoints(request(sent), {breakpoints:received}, state, true);
  const accepted = [ack(92), ack(93)];
  assert.equal(confirm([conditional, plain], accepted), true);
  assert.equal(confirm([plain, conditional], [...accepted].reverse()), true);
  for (const points of [[plain], [conditional, conditional], [plain, plain], [plain, conditional],
    [{line:92}, plain], [{...conditional, condition:'Сумма=0'}, plain],
    [conditional, {...plain, condition:conditional.condition}]]) assert.equal(confirm(points, accepted), false);
  for (const result of [[ack(93), ack(92)], [ack(92)], [ack(92), {...ack(93), id:92}],
    [{...ack(92), verified:false}, ack(93)], [ack(92), {...ack(93), source:{}}]])
    assert.equal(confirm([conditional, plain], result), false);
  assert.equal(f.confirmedPoints(request([plain]), {breakpoints:[ack(93)]}, state, false), true);
  assert.equal(f.confirmedPoints(request([conditional]), {breakpoints:[ack(92)]}, state, false), false);
});

test('the extra stop belongs to the first installed launch and must hit 92 before 93', () => {
  for (const wrong of [undefined, 2, 3]) {
    const {state, f} = entryProbe();
    state.conditional = true;
    state.modelReady = true;
    state.stops.push({reason:'step'});
    const probe = f.tracker(state);
    for (const [seq, line] of [[2,92], [3,93]]) {
      probe.onWillReceiveMessage({type:'request', seq, command:'continue', arguments:{threadId:1}});
      probe.onDidSendMessage({type:'response', request_seq:seq, command:'continue', success:true});
      probe.onDidSendMessage({type:'event', event:'stopped', body:{threadId:1, reason:'breakpoint',
        allThreadsStopped:true, hitBreakpointIds:[seq === wrong ? 185 - line : line]}});
      if (seq === wrong) {
        assert.equal(state.failure, 'DAP_STOPPED');
        break;
      }
      assert.equal(state.failure, undefined);
      assert.equal(state.stops.length, seq + 1);
    }
  }
});

function breakpointProbe() {
  const {f, state, top, uri, probe} = entryProbe();
  const {window, debug} = f.api;
  const frame = {...top, id:9, line:71};
  state.stops.push({reason:'step', frames:[frame]});
  debug.activeStackItem.frameId = frame.id;
  debug.breakpoints = [];
  uri.toString = () => 'debug:' + uri.path + '?' + uri.query;
  state.version = 1;
  state.doc = {uri, languageId:'rentgen-expense-bsl', version:state.version};
  f.api.Position = class { constructor(line, character) { Object.assign(this, {line, character}); } };
  f.api.Selection = class { constructor(anchor, active) { Object.assign(this, {anchor, active}); } };
  const listeners = new Set(), commands = [];
  window.onDidChangeTextEditorSelection = fn => {
    listeners.add(fn);
    return {dispose() { listeners.delete(fn); }};
  };
  const notify = event => { for (const fn of listeners) fn(event); };
  let selection = {active:new f.api.Position(70, 0)};
  const editor = {
    document:state.doc, visibleRanges:[{contains:() => true}], revealRange() {},
    get selections() { return [selection]; },
    get selection() { return selection; },
    set selection(next) {
      selection = next; // A local read succeeds even before the workbench event.
      sample.changed({textEditor:this, selections:[next]});
    }
  };
  window.activeTextEditor = editor;
  window.visibleTextEditors.push(editor);
  const point = {verified:true, id:93, line:93, source:top.source};
  const sample = {state, window, debug, editor, commands, listeners, notify, changed:notify,
    send(seq, args = {breakpoints:[{line:93}]}) {
      probe.onWillReceiveMessage({type:'request', command:'setBreakpoints', seq, arguments:{source:top.source, ...args}});
    },
    reply(seq, breakpoints = [point]) {
      probe.onDidSendMessage({type:'response', command:'setBreakpoints', request_seq:seq, success:true, body:{breakpoints}});
    },
    run(respond) {
      return f.setBreakpoint(state, command => {
        commands.push(command);
        debug.breakpoints.push({enabled:true, location:{uri, range:{start:{line:92}}}});
        respond();
      });
    }
  };
  return sample;
}

test('only the original editor and frame can acknowledge the move to line 93', async () => {
  for (const kind of ['silent', 'foreign', 'frame', 'editor']) {
    const p = breakpointProbe();
    p.changed = event => {
      if (kind === 'silent') return;
      if (kind === 'foreign') event.textEditor = {};
      if (kind === 'frame') p.debug.activeStackItem.frameId++;
      if (kind === 'editor') {
        p.window.activeTextEditor = {...p.editor};
        p.window.visibleTextEditors.push(p.window.activeTextEditor);
      }
      p.notify(event);
    };
    await assert.rejects(p.run(() => {}), {message:'BREAKPOINT'});
    assert.deepEqual(p.commands, []);
    assert.equal(p.listeners.size, 0);
  }
});

test('a fresh IDE request verifies line 93 and restores the selection to 71', async () => {
  const p = breakpointProbe();
  p.changed = event => queueMicrotask(() => p.notify(event));
  p.send(1, {}); // A clear without a breakpoints array is valid before the toggle.
  p.reply(1, []);
  assert.equal(await p.run(() => {
    assert.equal(p.editor.selection.active.line, 92);
    p.send(2);
    p.reply(2);
  }), 'ide');
  assert.deepEqual(p.commands, ['editor.debug.action.toggleBreakpoint']);
  assert.equal(p.editor.selection.active.line, 70);
  assert.equal(p.listeners.size, 0);
});

test('an earlier reply cannot prove a toggle or revive cleared breakpoints', async () => {
  for (const kind of ['before', 'late', 'clear', 'other line', 'bad reply', 'missing IDE point']) {
    const p = breakpointProbe();
    if (kind === 'before' || kind === 'late') p.send(1);
    if (kind === 'before') p.reply(1);
    await assert.rejects(p.run(() => {
      if (kind === 'late') p.reply(1);
      if (kind === 'clear') { p.send(1); p.send(2, {}); p.reply(2, []); p.reply(1); }
      if (kind === 'other line') { p.send(2, {breakpoints:[{line:71}]}); p.reply(2); }
      if (kind === 'bad reply') { p.send(2); p.reply(2, []); }
      if (kind === 'missing IDE point') { p.send(2); p.reply(2); p.debug.breakpoints = []; }
    }), {message:'BREAKPOINT'});
    assert.equal(p.state.failure, undefined);
    assert.equal(p.listeners.size, 0);
  }
  const p = breakpointProbe();
  p.changed = event => {
    if (event.selections[0].active.line === 70) p.send(2, {breakpoints:[]});
    p.notify(event);
  };
  await assert.rejects(p.run(() => { p.send(1); p.reply(1); }), {message:'BREAKPOINT_RETURN'});
  assert.equal(p.listeners.size, 0);
});

test('only a matching reply completes the first observed source request', () => {
  const {state, send, reply} = sourceProbe();
  assert.equal(state.sourceRequest, undefined);
  send(4);
  send(5);
  assert.equal(state.sourceRequest, 4);
  reply(5);
  assert.equal(state.content, undefined);
  reply(4);
  assert.equal(state.content, content);
  assert.equal(state.failure, undefined);
  reply(4);
  assert.equal(state.failure, 'DAP_SOURCE');
});

test('reject unsolicited source, wrong reference, MIME, BOM and changed bytes', () => {
  const missing = sourceProbe();
  missing.reply(1);
  assert.equal(missing.state.failure, 'DAP_SOURCE');
  const wrong = sourceProbe();
  wrong.send(1, 2);
  assert.equal(wrong.state.failure, 'DAP_SOURCE');
  for (const change of [{mimeType:'text/plain'}, {content:content.slice(1)}, {content:content + '\n'}]) {
    const {state, send, reply} = sourceProbe();
    send(1);
    reply(1, change);
    assert.equal(state.failure, 'DAP_SOURCE');
    assert.equal(state.content, undefined);
  }
});

test('Windows accepts a drive-case difference only inside the assigned runner directory', async () => {
  const temp = 'D:\\Runner temp';
  const f = fixture(temp, 'win32', {env:{RENTGEN_EXPENSE_RUNNER_TEMP:'d:\\Runner temp'}});
  assert.deepEqual(f.layout(f.context), {base:f.base, user:f.user});
  for (const bad of ['D:relative', '\\Runner temp', '\\\\server\\share', '\\\\?\\D:\\Runner temp',
    'D:\\Runner temp\\..\\Runner temp', 'D:\\other', 'D:\\Runner temp.', 'D:\\Runner temp:stream']) {
    const probe = fixture(temp, 'win32', {env:{RENTGEN_EXPENSE_RUNNER_TEMP:bad}});
    assert.throws(() => probe.layout(probe.context), /PROFILE/);
  }
  for (const options of [{arch:'arm64'}, {observer:'D:\\Runner temp\\shared\\observer'}]) {
    const probe = fixture(temp, 'win32', options);
    assert.throws(() => probe.layout(probe.context), /PROFILE/);
  }
  for (const value of [f.user, undefined]) {
    const probe = fixture(temp, 'win32', {env:{RENTGEN_EXPENSE_PROFILE:value}});
    await assert.rejects(probe.privateRoot(probe.context), /PROFILE/);
  }
  const other = fixture('D:\\other', 'win32');
  assert.throws(() => f.layout(other.context), /PROFILE/);
  assert.throws(() => f.layout({...f.context, extensionMode:1}), /PROFILE/);
  const unsupported = fixture('/tmp', 'darwin');
  assert.throws(() => unsupported.layout(unsupported.context), /PROFILE/);
});

async function directories(t) {
  const temp = await fs.mkdtemp(path.join(await fs.realpath(os.tmpdir()), 'expense observer-'));
  t.after(() => fs.rm(temp, {recursive:true, force:true}));
  const f = fixture(temp);
  for (const dir of [f.observer, f.user, f.profile, f.extension]) {
    await fs.mkdir(dir, {recursive:true, mode:0o700});
  }
  return f;
}

test('refused result directory stays untouched and quit is bounded', {timeout:6000}, async t => {
  const f = await directories(t);
  const calls = [];
  f.api.commands = {executeCommand(id) { calls.push(id); return new Promise(() => {}); }};
  await fs.writeFile(path.join(f.profile, 'occupied'), 'existing');
  await assert.rejects(f.observe(f.context), /PROFILE/);
  assert.deepEqual(await fs.readdir(f.profile), ['occupied']);
  assert.deepEqual(calls, ['workbench.action.quit']);
});

test('an untrusted blank private window rejects startup and still quits', async t => {
  const f = await directories(t);
  const calls = [];
  f.api.commands = {executeCommand(id) { calls.push(id); }};
  f.api.workspace.isTrusted = false;
  await f.observe(f.context);
  const result = JSON.parse(await fs.readFile(path.join(f.profile, 'observation.json'), 'utf8'));
  assert.deepEqual(result, {error:'ENV'});
  assert.deepEqual(calls, ['workbench.action.quit']);
});

test('a foreign window, project, session or dirty model cannot be closed or used for evidence', async t => {
  const f = await directories(t);
  const calls = [];
  f.api.commands = {executeCommand(id) { calls.push(id); }};
  const other = {...f.context, globalStorageUri:{scheme:'file', fsPath:path.join(f.base, 'other')}};
  await assert.rejects(f.observe(other), /PROFILE/);
  for (const [object, key, value] of [
    [f.api.workspace, 'workspaceFolders', [{}]], [f.api.workspace, 'workspaceFile', {}],
    [f.api.workspace, 'textDocuments', [{isDirty:true}]], [f.api.env, 'remoteName', 'foreign'],
    [f.api.debug, 'activeDebugSession', {id:'other'}],
  ]) {
    object[key] = value;
    await f.observe(f.context);
    delete object[key];
  }
  assert.deepEqual(calls, []);
  assert.deepEqual(await fs.readdir(f.profile), []);
});

test('the initially empty output directory must survive unchanged and private', async t => {
  const f = await directories(t);
  const original = await f.privateRoot(f.context);
  await f.privateRoot(f.context, original);
  if (process.platform === 'linux') {
    await fs.chmod(f.profile, 0o755);
    await assert.rejects(f.privateRoot(f.context), /PROFILE/);
    await fs.chmod(f.profile, 0o700);
  }
  await fs.rename(f.user, f.user + '-old');
  await fs.mkdir(f.user);
  await assert.rejects(f.privateRoot(f.context, original), /PROFILE/);
  const current = await f.privateRoot(f.context);
  await fs.writeFile(path.join(f.profile, 'observation.json'), '{}');
  await assert.rejects(f.privateRoot(f.context), /PROFILE/);
  await fs.rename(f.profile, f.profile + '-old');
  await fs.mkdir(f.profile, {mode:0o700});
  await assert.rejects(f.privateRoot(f.context, current), /PROFILE/);
  assert.equal(f.sameFile(current.profile, {...current.profile, dev:current.profile.dev + 1n}), false);
});

test('the installed directory, both extension paths and the local URI must agree', async t => {
  const f = await directories(t);
  if (process.platform === 'win32') {
    const changeDrive = value => value[0].toLowerCase() + value.slice(1);
    f.product.extensionPath = changeDrive(f.extension);
    f.context.extensionUri.fsPath = changeDrive(f.observer);
  }
  await f.privateRoot(f.context);
  await f.installed(f.product);
  await assert.rejects(f.installed({...f.product, extensionPath:f.observer}), /PROFILE/);
  for (const change of [{fsPath:f.observer}, {authority:'host'}, {scheme:'remote'}, {query:'suffix'}]) {
    await assert.rejects(f.installed({...f.product, extensionUri:{...f.product.extensionUri, ...change}}), /PROFILE/);
  }
  await assert.rejects(f.privateRoot({...f.context, extensionPath:f.extension}), /PROFILE/);
});

test('a junction or symbolic link cannot redirect the profile, install tree or runner root', async t => {
  const f = await directories(t);
  const redirect = async dir => {
    await fs.rename(dir, dir + '-real');
    await fs.symlink(dir + '-real', dir, process.platform === 'win32' ? 'junction' : 'dir');
  };
  await redirect(path.dirname(f.extension));
  await assert.rejects(f.installed(f.product), /PROFILE/);
  await redirect(f.profile);
  await assert.rejects(f.privateRoot(f.context), /PROFILE/);
  const other = await directories(t);
  await redirect(other.base);
  await assert.rejects(other.privateRoot(other.context), /PROFILE/);
});

test('a final optional poll cannot suppress a failure or issue a late request', async () => {
  const f = fixture('C:\\Runner', 'win32');
  for (const failure of [{failure:'ADAPTER_ERROR_ENTRY'}, {closed:true}]) {
    const state = {};
    const pending = f.wait(state, () => false, 0);
    Object.assign(state, failure);
    await assert.rejects(pending, /PROFILE/);
    assert.throws(() => f.request(state, 'scopes', {}), /PROFILE/);
  }
  assert.equal(await f.wait({}, () => false, 0), undefined);
  let delivered;
  const pending = f.wait({}, () => delivered, 0);
  delivered = 'last poll';
  assert.equal(await pending, delivered);
  f.api.debug.activeDebugSession = {id:'other'};
  assert.throws(() => f.request({session:{id:'own'}}, 'variables', {}), /PROFILE/);
});
