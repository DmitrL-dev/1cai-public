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
  '\nreturn {layout, privateRoot, installed, wait, request, sameFile, observe, moduleSource, moduleUri, tracker};',
  ['exports','require','__dirname','process'], {filename});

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
    workspace:{isTrusted:true}, debug:{}};
  const id = 'rentgen.expense-window-observer';
  const context = {extensionMode:2, extension:{id}, extensionPath:observer,
    extensionUri:{scheme:'file', fsPath:observer},
    globalStorageUri:{scheme:'file', fsPath:paths.join(user, 'User', 'globalStorage', id)}};
  const product = {id:'rentgen.expense-debug', packageJSON:{version:'0.0.1'},
    extensionPath:extension, extensionUri:{scheme:'file', fsPath:extension}};
  const guards = load({}, name => name === 'vscode' ? api : name === 'node:path' ? paths : require(name),
    options.observer ?? observer, {platform, arch:options.arch ?? 'x64', env,
      getuid:windows ? undefined : process.getuid});
  return {base, observer, profile, user, extension, context, product, api, ...guards};
}

const content = '\uFEFFМодуль\n';
const checksum = createHash('sha256').update(content).digest('hex');

function sourceProbe() {
  const f = fixture('D:\\Runner', 'win32', {env:{RENTGEN_EXPENSE_SOURCE_SHA256:checksum}});
  const state = {stops:[]};
  const probe = f.tracker(state);
  return {f, state,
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
  const value = {name:'Module.bsl', path:'Module.bsl', sourceReference:1, checksums:[{algorithm:'SHA256', checksum}]};
  assert.equal(f.moduleSource(value), true);
  for (const change of [{name:'Other.bsl'}, {path:undefined}, {path:'/Module.bsl'}, {path:'../Module.bsl'},
    {sourceReference:2}, {checksums:[]}, {checksums:[{algorithm:'SHA256', checksum:'0'.repeat(64)}]}]) {
    assert.equal(f.moduleSource({...value, ...change}), false);
  }
  const uri = {scheme:'debug', path:'Module.bsl', query:'session=one&ref=1'};
  assert.equal(f.moduleUri(uri), true);
  assert.equal(f.moduleUri({...uri, path:'/Module.bsl'}), true);
  for (const change of [{scheme:'file'}, {path:''}, {path:'/other/Module.bsl'}, {authority:'host'},
    {query:''}, {fragment:'other'}]) assert.equal(f.moduleUri({...uri, ...change}), false);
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
  f.api.debug.activeDebugSession = {id:'other'};
  assert.throws(() => f.request({session:{id:'own'}}, 'variables', {}), /PROFILE/);
});
