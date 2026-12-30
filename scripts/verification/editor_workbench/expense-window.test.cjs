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
  '\nreturn {layout, privateRoot, installed, wait, request, sameFile, observe, moduleSource, moduleUri, tracker, inspect};',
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

const content = '\uFEFFМодуль\n';
const checksum = createHash('sha256').update(content).digest('hex');

function sourceProbe(clock) {
  const f = fixture('D:\\Runner', 'win32', {env:{RENTGEN_EXPENSE_SOURCE_SHA256:checksum}, clock});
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
  for (const failure of [{failure:'ADAPTER_ERROR'}, {closed:true}]) {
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
