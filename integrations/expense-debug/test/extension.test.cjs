'use strict';
// Unit tests exercise the launch policy and real file checks. Only the hosted
// VSCodium acceptance launches the bundled adapter and observes its debug UI.
const test = require('node:test');
const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const {readFileSync} = require('node:fs');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const {compileFunction} = require('node:vm');
const pkg = require('../package.json');
const filename = path.resolve(__dirname, '../extension.cjs');
const load = compileFunction(readFileSync(filename, 'utf8'), ['exports','require','__dirname','process'], {filename});
const sha = bytes => createHash('sha256').update(bytes).digest('hex');
const windows = process.platform === 'win32';
const system = windows ? 'win32' : 'linux';
const type = 'rentgen-expense';
const command = 'rentgenExpense.debugDemo';
const savedCommands = ['rentgenExpense.debugSave1', 'rentgenExpense.debugSave2'];
const registration = () => ({dispose() {}});

function event(f, name) {
  const listeners = new Set();
  f[name] = value => Promise.all([...listeners].map(fn => fn(value)));
  f[name].listeners = listeners;
  return fn => {
    listeners.add(fn);
    return {dispose() { listeners.delete(fn); }};
  };
}

async function fixture(t, options = {}) {
  const profile = await fs.mkdtemp(path.join(await fs.realpath(os.tmpdir()), 'expense debug-'));
  t.after(() => fs.rm(profile, {recursive:true, force:true}));
  const root = path.join(profile, 'extensions', 'rentgen.expense-debug-0.0.1');
  await fs.mkdir(root, {recursive:true});
  const cli = path.join(root, 'bin', windows ? 'rentgen-expense.exe' : 'rentgen-expense');
  const input = path.join(root, 'data', 'expense.json');
  const manifest = path.join(root, 'inputs.json');
  const second = path.join(root, 'bin', windows ? 'rentgen-expense-2.exe' : 'rentgen-expense-2');
  const snapshot = path.join(root, 'bin', windows ? 'rentgen-expense-snapshot.exe' : 'rentgen-expense-snapshot');
  const ids = options.history ? [...savedCommands, 'rentgenExpense.debugSnapshot'] : savedCommands;
  const pair = options.paired ? {schema:2, second_cli_sha256:sha('second bytes'),
    build_inputs_id:sha('first'), second_build_inputs_id:sha('second')} : {};
  if (options.history) Object.assign(pair, {schema:3, snapshot_cli_sha256:sha('snapshot bytes'),
    snapshot_source_sha256:sha('\uFEFF' + snapshotText), snapshot_build_inputs_id:sha('snapshot')});
  const pins = {schema:1, platform:system + '-x64', cli_sha256:sha('test bytes'),
    scenario_sha256:sha('scenario'), source_sha256:sha('\uFEFF' + entryText), ...pair, ...options.pins};
  await fs.mkdir(path.dirname(cli));
  await fs.mkdir(path.dirname(input));
  await fs.writeFile(cli, 'test bytes', {mode:options.mode ?? 0o755});
  if (options.paired) await fs.writeFile(second, 'second bytes', {mode:0o755});
  if (options.history) await fs.writeFile(snapshot, 'snapshot bytes', {mode:0o755});
  await fs.writeFile(input, 'scenario');
  const json = JSON.stringify(pins);
  await fs.writeFile(manifest, options.duplicate ? '{"schema":2,' + json.slice(1) : options.raw ?? json);
  const f = {root, cli, input, manifest, pins, requests:[], adapters:[], messages:[], stopped:[], second, snapshot, saves:[]};
  const workspace = {isTrusted:true, onDidChangeWorkspaceFolders(fn) { f.changed = fn; return registration(); }};
  const debug = {
    onDidChangeActiveStackItem:event(f, 'frameChanged'),
    onDidChangeActiveDebugSession:event(f, 'focusChanged'),
    onDidStartDebugSession(fn) { f.started = fn; return registration(); },
    onDidTerminateDebugSession(fn) { f.ended = fn; return registration(); },
    stopDebugging(session) { f.stopped.push(session); },
    registerDebugConfigurationProvider(id, provider) {
      assert.equal(id, type);
      f.resolve = provider.resolveDebugConfiguration;
      return registration();
    },
    registerDebugAdapterDescriptorFactory(id, factory) {
      assert.equal(id, type);
      f.descriptor = factory.createDebugAdapterDescriptor;
      return registration();
    },
    async startDebugging(folder, request) {
      f.requests.push(request);
      await f.beforeResolve?.(request);
      const config = f.resolve(folder, {...request, __configurationTarget:1});
      if (!config) return false;
      const session = {id:'debug-' + f.requests.length, type, configuration:config};
      f.session = session;
      f.prepare(session);
      if (options.early) f.started(session);
      await f.beforeDescriptor?.(session);
      await f.descriptor(session, options.executable);
      await f.afterDescriptor?.(session);
      if (!options.early) f.started(session);
      debug.activeDebugSession = session;
      return true;
    }
  };
  f.prepare = session => {
    const uri = {scheme:'debug',path:'/Module.bsl',query:'session=' + session.id + '&ref=1'};
    const original = options.history && session.configuration.buildInputsId === pins.snapshot_build_inputs_id;
    const model = {uri, isClosed:false, isDirty:false, languageId:'rentgen-expense-bsl', getText:() => original ? snapshotText : entryText};
    f.ready = [];
    debug.asDebugSourceUri = (value, owner) => {
      assert.equal(owner, session);
      assert.deepEqual(value, {name:'Module.bsl', path:'/Module.bsl', sourceReference:1});
      return uri;
    };
    workspace.openTextDocument = async value => {
      assert.equal(value, uri);
      await f.duringOpen?.(model);
      return model;
    };
    session.customRequest = async (name, args) => {
      f.ready.push([name,args]);
      assert.equal(name, 'rentgenModelReady');
      const binding = options.paired ? {buildInputsId:session.configuration.buildInputsId} : {};
      assert.deepEqual(args, {sourceSha256:original ? pins.snapshot_source_sha256 : pins.source_sha256, ...binding});
      await f.beforeReady?.(session);
      return {};
    };
  };
  const api = {
    debug, workspace, env:{uiKind:1}, UIKind:{Desktop:1}, ExtensionMode:{Production:1}, ViewColumn:{One:1},
    window:{
      onDidChangeActiveTextEditor:event(f, 'editorChanged'),
      onDidChangeTextEditorSelection:event(f, 'selectionChanged'),
      showErrorMessage(text) {
        f.messages.push(text);
        // A command refusal must not wait for the user to dismiss a toast.
        return new Promise(() => {});
      }
    },
    commands:{registerCommand(id, run) {
      if (options.paired) {
        assert.equal(id, ids[f.saves.length]);
        f.saves.push(run);
      } else {
        assert.equal(id, command);
        f.run = run;
      }
      return registration();
    }},
    DebugAdapterExecutable:class {
      constructor(file, args, opts) { f.adapters.push({file, args, opts}); }
    }
  };
  const packageJSON = options.paired ? {...pkg, contributes:{...pkg.contributes,
    commands:ids.map(command => ({command}))}} : pkg;
  const context = {subscriptions:[], extensionMode:1, extensionPath:root,
    extensionUri:{scheme:'file', fsPath:root}, extension:{id:'rentgen.expense-debug', packageJSON},
    ...options.context};
  options.adjustPaths?.(context, root);
  const extension = {};
  load(extension, name => name === 'vscode' ? api : require(name), root,
    {platform:system, arch:options.arch ?? 'x64', env:{
      PATH:path.join(profile, 'other'), RENTGEN_EXPENSE_PROFILE:path.join(profile, 'observer'),
      RENTGEN_EXPENSE_EXTENSION:path.join(profile, 'other'), RENTGEN_EXPENSE_CLI_SHA256:sha('other')
    }});
  f.product = await extension.activate(context);
  t.after(() => context.subscriptions.reverse().forEach(item => item.dispose()));
  return Object.assign(f, {api, workspace, debug});
}

test('the native package binds both fixed commands to distinct saves of identical module bytes', async t => {
  const f = await fixture(t, {paired:true});
  const ids = [f.pins.build_inputs_id, f.pins.second_build_inputs_id];
  assert.equal(await f.saves[1]({buildInputsId:ids[0]}), false);
  assert.equal(f.requests.length, 0);
  for (const i of [0, 1]) {
    f.beforeResolve = value => {
      assert.equal(f.resolve(undefined, {...value, buildInputsId:ids[1-i]}), null);
      const {buildInputsId, ...other} = value;
      assert.equal(buildInputsId, ids[i]);
      assert.equal(f.resolve(undefined, other), null);
    };
    assert.equal(await f.saves[i](), true);
    assert.equal(await f.saves[1-i](), false);
    assert.deepEqual(f.adapters[i], {file:i ? f.second : f.cli, args:['dap', f.input, '6'], opts:{cwd:f.root}});
    assert.equal(f.session.configuration.buildInputsId, ids[i]);
    assert.equal(f.session.configuration.sourceSha256, f.pins.source_sha256);
    assert.deepEqual(f.ready, [['rentgenModelReady',{sourceSha256:f.pins.source_sha256, buildInputsId:ids[i]}]]);
    f.debug.activeDebugSession = undefined;
    f.ended(f.session);
  }
  assert.equal(f.requests.length, 2);
  // Changing even the other binary after resolution invalidates the activation.
  f.beforeResolve = undefined;
  f.beforeDescriptor = () => fs.writeFile(f.second, 'replacement');
  assert.equal(await f.saves[0](), false);
  assert.equal(f.adapters.length, 2);
});

test('switching from saves to the snapshot requires the original model and a third binary', async t => {
  const f = await fixture(t, {paired:true, history:true});
  const rows = [
    [f.pins.build_inputs_id, f.pins.source_sha256, f.cli],
    [f.pins.second_build_inputs_id, f.pins.source_sha256, f.second],
    [f.pins.snapshot_build_inputs_id, f.pins.snapshot_source_sha256, f.snapshot],
  ];
  assert.equal(await f.saves[2]({sourceSha256:f.pins.source_sha256}), false);
  assert.equal(f.requests.length, 0);
  for (const index of [0,1,2,0]) {
    const [id, moduleHash, program] = rows[index];
    const other = rows[index === 2 ? 1 : 2];
    f.beforeResolve = value => {
      assert.equal(f.resolve(undefined, {...value, buildInputsId:other[0]}), null);
      assert.equal(f.resolve(undefined, {...value, sourceSha256:other[1]}), null);
    };
    assert.equal(await f.saves[index](), true);
    assert.equal(f.session.configuration.buildInputsId, id);
    assert.equal(f.session.configuration.sourceSha256, moduleHash);
    assert.deepEqual(f.adapters.at(-1), {file:program, args:['dap', f.input, '6'], opts:{cwd:f.root}});
    assert.deepEqual(f.ready, [['rentgenModelReady', {sourceSha256:moduleHash, buildInputsId:id}]]);
    f.debug.activeDebugSession = undefined;
    f.ended(f.session);
  }
  f.beforeResolve = undefined;
  f.beforeDescriptor = () => fs.writeFile(f.snapshot, 'new snapshot');
  assert.equal(await f.saves[1](), false);
  assert.equal(f.adapters.length, 4);
});

test('a model left over from a save must never acknowledge the snapshot or vice versa', async t => {
  for (const index of [0,2]) {
    const f = await fixture(t, {paired:true, history:true});
    f.duringOpen = doc => { doc.getText = () => index === 2 ? entryText : snapshotText; };
    assert.equal(await f.saves[index](), false);
    assert.deepEqual(f.ready, []);
    assert.deepEqual(f.stopped, [f.session]);
  }
});

test('snapshot pins are mandatory, distinct from both saves and absent in legacy manifests', async t => {
  for (const pins of [{schema:2}, {snapshot_cli_sha256:sha('second bytes')},
    {snapshot_cli_sha256:sha('test bytes')}, {snapshot_cli_sha256:sha('missing')},
    {snapshot_build_inputs_id:sha('first')}, {snapshot_build_inputs_id:sha('second')},
    {snapshot_source_sha256:sha('\uFEFF' + entryText)}, {snapshot_source_sha256:undefined}]) {
    const f = await fixture(t, {paired:true, history:true, pins});
    assert.equal(await f.saves[2](), false);
    assert.equal(f.requests.length, 0);
  }
  const f = await fixture(t, {paired:true, pins:{snapshot_cli_sha256:sha('snapshot bytes')}});
  assert.equal(await f.saves[0](), false);
  assert.equal(f.requests.length, 0);
});

test('a pair needs a closed manifest, two executable hashes and two save identities', async t => {
  for (const options of [{duplicate:true}, {pins:{schema:1}}, {pins:{second_build_inputs_id:sha('first')}},
    {pins:{platform:windows ? 'linux-x64' : 'win32-x64'}},
    {pins:{second_cli_sha256:sha('test bytes')}}, {pins:{build_inputs_id:'0'.repeat(63)}},
    {pins:{second_build_inputs_id:null}}, {pins:{path:'other'}}, {pins:{second_cli_sha256:sha('absent')}}]) {
    const f = await fixture(t, {paired:true, ...options});
    assert.equal(await f.saves[1](), false);
    assert.equal(f.requests.length, 0);
    assert.equal(f.adapters.length, 0);
  }
});

test('only Windows drive case may differ from the installed directory', async t => {
  const f = await fixture(t, {adjustPaths(context, root) {
    const drive = root[0] === root[0].toUpperCase() ? root[0].toLowerCase() : root[0].toUpperCase();
    context.extensionUri.fsPath = context.extensionPath = drive + root.slice(1);
  }});
  assert.equal(await f.run(), true);
  for (const other of [root => root + path.sep + '.', root => root.replace('expense-debug', 'Expense-Debug')]) {
    const mismatch = await fixture(t, {adjustPaths(context, root) {
      context.extensionUri.fsPath = other(root);
    }});
    assert.equal(await mismatch.run(), false);
    assert.equal(mismatch.adapters.length, 0);
  }
});

test('one local command, no declarative program, task, variable or workspace setting', () => {
  assert.equal(pkg.publisher + '.' + pkg.name, 'rentgen.expense-debug');
  assert.equal(pkg.version, '0.0.1');
  assert.deepEqual(pkg.extensionKind, ['ui']);
  assert.equal(pkg.capabilities.untrustedWorkspaces.supported, false);
  assert.equal(pkg.capabilities.virtualWorkspaces.supported, false);
  assert.deepEqual(Object.keys(pkg.contributes).sort(), ['breakpoints','commands','debuggers','languages']);
  assert.deepEqual(pkg.contributes.languages, [{id:'rentgen-expense-bsl', aliases:['BSL · Рентген'],
    mimetypes:['text/x-rentgen-expense-bsl']}]);
  assert.deepEqual(pkg.contributes.breakpoints, [{language:'rentgen-expense-bsl'}]);
  assert.deepEqual(pkg.contributes.commands.map(c => c.command), [command]);
  assert.deepEqual(pkg.contributes.debuggers, [{type, label:'Рентген. Учебная расходная накладная'}]);
});

for (const early of [false, true]) test('fixed adapter and a single-use launch, early session = ' + early,
  {timeout:10000}, async t => {
    const f = await fixture(t, {early});
    const first = f.run();
    assert.equal(await f.run(), false);
    assert.equal(await first, true);
    assert.deepEqual(f.adapters, [{file:f.cli, args:['dap', f.input, '6'], opts:{cwd:f.root}}]);
    assert.deepEqual(f.session.configuration, {type, request:'launch', name:'Расходная накладная · шаг 6',
      stopOnEntry:true, rentgenWaitForModel:true, scenarioSha256:f.pins.scenario_sha256, sourceSha256:f.pins.source_sha256,
      __configurationTarget:1});
    assert.equal(f.resolve(undefined, f.requests[0]), null);
    await assert.rejects(f.descriptor(f.session));
    assert.equal(await f.run(), false);
    f.debug.activeDebugSession = undefined;
    assert.equal(await f.run(), false);
    assert.equal(f.requests.length, 1);
    f.ended(f.session);
    assert.equal(await f.run(), true);
    assert.notEqual(f.requests[0].rentgenTicket, f.requests[1].rentgenTicket);
    assert.equal(f.adapters.length, 2);
  });

for (const delayed of [false, true]) test('the editor accepts launch before descriptor completion, delayed factory = ' + delayed,
  {timeout:10000}, async t => {
    const f = await fixture(t);
    const snapshot = () => Promise.all([f.cli, f.input, f.manifest].map(async file =>
      [sha(await fs.readFile(file)), (await fs.stat(file)).mode]));
    const before = await snapshot();
    const original = f.debug.startDebugging;
    let completed;
    f.debug.startDebugging = async (folder, request) => {
      const session = {id:'accepted', type, configuration:f.resolve(folder, request)};
      f.prepare(session);
      const issue = async () => {
        if (delayed) await new Promise(resolve => setImmediate(resolve));
        await f.descriptor(session);
        f.started(session);
        f.debug.activeDebugSession = session;
      };
      completed = issue().then(() => true, () => false);
      return true;
    };
    assert.equal(await f.run(), true);
    assert.equal(await completed, true);
    assert.equal(await f.run(), false);
    const prior = f.debug.activeDebugSession;
    f.debug.activeDebugSession = undefined;
    f.ended(prior);
    await assert.rejects(f.descriptor(prior));
    f.debug.startDebugging = original;
    assert.equal(await f.run(), true);
    assert.equal(f.adapters.length, 2);
    assert.deepEqual(await snapshot(), before);
  });

test('termination revokes an accepted launch while waiting for its descriptor', {timeout:5000}, async t => {
  const f = await fixture(t);
  const original = f.debug.startDebugging;
  let session;
  f.debug.startDebugging = async (folder, request) => {
    session = {id:'closed', type, configuration:f.resolve(folder, request)};
    f.started(session);
    setImmediate(() => f.ended(session));
    return true;
  };
  assert.equal(await f.run(), false);
  await assert.rejects(f.descriptor(session));
  assert.equal(f.adapters.length, 0);
  assert.deepEqual(f.stopped, []);
  f.debug.startDebugging = original;
  assert.equal(await f.run(), true);
});

test('no launch.json, caller parameters or substituted adapter', async t => {
  const f = await fixture(t);
  assert.equal(await f.run({program:'other'}), false);
  assert.equal(f.resolve(undefined, {type, request:'launch'}), null);
  await assert.rejects(f.descriptor({type, id:'forged'}));
  const refused = [];
  f.beforeResolve = value => {
    refused.push(f.resolve({}, value));
    for (const extra of [{program:'other'}, {args:[]}, {env:{}}, {cwd:'elsewhere'}, {runtime:'other'},
      {debugServer:1234}, {preLaunchTask:'task'}, {postDebugTask:'task'}, {noDebug:true},
      {request:'attach'}, {rentgenWaitForModel:false}, {rentgenTicket:'wrong'}, {sourceSha256:sha('wrong')}]) {
      refused.push(f.resolve(undefined, {...value, ...extra}));
    }
  };
  assert.equal(await f.run(), true);
  assert.equal(refused.length, 14);
  assert.ok(refused.every(value => value === null));
  const external = await fixture(t, {executable:{command:'other'}});
  assert.equal(await external.run(), false);
  assert.equal(external.adapters.length, 0);
});

test('closed outside the supported production installation, with a visible explanation', async t => {
  for (const options of [{arch:'arm64'}, {context:{extensionMode:2}}, {context:{extensionPath:'other'}},
    {pins:{platform:windows ? 'linux-x64' : 'win32-x64'}}, {pins:{schema:2}},
    {pins:{source_sha256:'abc'}}, {pins:{executable:'other'}}, {duplicate:true}, {raw:'{'}, {raw:' '.repeat(4097)}]) {
    const f = await fixture(t, options);
    assert.equal(await f.run(), false);
    assert.equal(f.requests.length, 0);
    assert.equal(f.messages.length, 1);
    assert.ok(!f.messages[0].includes(f.root));
  }
});

test('no project, remote host, untrusted window or competing session', async t => {
  const f = await fixture(t);
  for (const [target, key, value] of [[f.workspace,'workspaceFile',{}], [f.workspace,'workspaceFolders',[{}]],
    [f.workspace,'isTrusted',false], [f.api.env,'remoteName','ssh-remote'], [f.api.env,'uiKind',2],
    [f.debug,'activeDebugSession',{id:'other'}], [f.debug,'activeStackItem',{session:{id:'other'}}]]) {
    const old = target[key];
    target[key] = value;
    assert.equal(await f.run(), false);
    target[key] = old;
  }
  f.started({id:'other'});
  assert.equal(await f.run(), false);
  assert.equal(f.requests.length, 0);
  f.ended({id:'other'});
  assert.equal(await f.run(), true);
  f.changed();
  assert.deepEqual(f.stopped, [f.session]);
});

test('opening a project during launch stops only the adapter already issued for this command', async t => {
  const f = await fixture(t, {early:true});
  f.afterDescriptor = () => {
    f.workspace.workspaceFolders = [{}];
    f.changed();
    f.started({id:'other'});
  };
  assert.equal(await f.run(), false);
  assert.equal(f.adapters.length, 1);
  assert.deepEqual(f.stopped, [f.session]);
});

test('the command rechecks the installed pins and file identity after activation', async t => {
  for (const change of [
    f => fs.writeFile(f.cli, 'modified'),
    f => fs.writeFile(f.input, 'modified'),
    f => fs.link(f.cli, path.join(f.root, 'alias')),
    async f => {
      await fs.writeFile(f.cli, 'modified');
      await fs.writeFile(f.manifest, JSON.stringify({...f.pins, cli_sha256:sha('modified')}));
    }
  ]) {
    const f = await fixture(t);
    await change(f);
    assert.equal(await f.run(), false);
    assert.equal(f.requests.length, 0);
  }
});

test('a changed launch or changed files fail at the descriptor boundary', async t => {
  for (const change of [
    f => fs.writeFile(f.cli, 'modified'),
    f => fs.writeFile(f.input, 'modified'),
    f => fs.writeFile(f.manifest, '{}'),
    f => { f.session.configuration.program = 'other'; },
    f => { f.session.workspaceFolder = {}; },
    f => { f.session.parentSession = {id:'other'}; },
    f => { f.workspace.workspaceFolders = [{}]; },
    f => { f.changed(); },
    f => { f.started({id:'other'}); }
  ]) {
    const f = await fixture(t);
    f.beforeDescriptor = () => change(f);
    assert.equal(await f.run(), false);
    assert.equal(f.requests.length, 1);
    assert.equal(f.adapters.length, 0);
  }
});

const entryText = 'Процедура Пример()\n    Возврат;\nКонецПроцедуры\n';
const snapshotText = '// Снимок\n' + entryText;

function entry(f, session, bom = false) {
  const source = {name:'Module.bsl', path:'/Module.bsl', sourceReference:1,
    checksums:[{algorithm:'SHA256', checksum:f.pins.source_sha256}]};
  const frame = {id:53, source, line:2, column:5};
  const uri = {scheme:'debug', path:'/Module.bsl', query:'session=' + session.id + '&ref=1'};
  const doc = {uri, isClosed:false, isDirty:false, languageId:'rentgen-expense-bsl',
    getText:() => (bom ? '\uFEFF' : '') + entryText, lineCount:4,
    lineAt:index => ({text:entryText.split('\n')[index]})};
  const requests = [], opened = [], shown = [];
  session.customRequest = async (cmd, args) => {
    requests.push([cmd,args]);
    return {stackFrames:[frame],totalFrames:2};
  };
  f.debug.asDebugSourceUri = (value, owner) => {
    assert.equal(owner, session);
    assert.equal(value, source);
    return uri;
  };
  f.debug.activeStackItem = {session,threadId:1,frameId:frame.id};
  f.workspace.openTextDocument = async item => { opened.push(item); return doc; };
  f.api.Range = class { constructor(...args) { this.args = args; } };
  f.api.window.showTextDocument = async (value, opts) => { shown.push([value,opts]); };
  return {source,frame,uri,doc,requests,opened,shown};
}

const entryFixture = t => fixture(t, {pins:{source_sha256:sha('\uFEFF' + entryText)}});

for (const early of [true,false]) test('reveal the verified debug URI once at the requested coordinates, early = ' + early, async t => {
  const f = await entryFixture(t);
  let state;
  if (early) f.beforeReady = session => {
    state = entry(f, session, true);
    f.frameChanged();
  };
  assert.equal(await f.run(), true);
  if (!early) {
    state = entry(f, f.session);
    await f.frameChanged();
  } else {
    await new Promise(resolve => setImmediate(resolve));
  }
  assert.deepEqual(state.requests, [['stackTrace',{threadId:1,startFrame:0,levels:1}]]);
  assert.deepEqual(state.opened, [state.uri]);
  assert.equal(state.shown.length, 1);
  const [doc, opts] = state.shown[0];
  assert.equal(doc, state.doc);
  assert.deepEqual(opts.selection.args, [1,4,1,4]);
  assert.equal(opts.preserveFocus, false);
  assert.equal(opts.preview, false);
  assert.equal(opts.viewColumn, f.api.ViewColumn.One);
  await f.focusChanged();
  f.debug.activeStackItem.frameId += 4;
  await f.frameChanged();
  assert.equal(state.requests.length, 1);
  assert.equal(state.shown.length, 1);
  assert.deepEqual(f.messages, []);
});

test('cold launch resolves and verifies the debug model before releasing the first frame', async t => {
  const f = await entryFixture(t);
  let attempts = 0;
  f.duringOpen = model => {
    assert.deepEqual(f.ready, []);
    assert.equal(f.debug.activeStackItem, undefined);
    assert.equal(f.product.entryStage, 'PENDING');
    if (++attempts === 1) throw new Error('debug provider pending');
    model.getText = () => '\uFEFF' + entryText;
  };
  assert.equal(await f.run(), true);
  assert.equal(attempts, 2);
  assert.deepEqual(f.ready, [['rentgenModelReady',{sourceSha256:f.pins.source_sha256}]]);
  assert.deepEqual(f.messages, []);
});

test('a bad model, a different project or navigation cannot release the first stop', async t => {
  for (const change of [
    (_, doc) => { doc.getText = () => 'another module'; },
    (_, doc) => { doc.isDirty = true; },
    (_, doc) => { doc.isClosed = true; },
    (_, doc) => { doc.languageId = 'plaintext'; },
    (_, doc) => { doc.uri = {...doc.uri, query:'session=another&ref=1'}; },
    (_, doc) => { doc.uri = {...doc.uri, scheme:'file'}; },
    f => { f.api.window.activeTextEditor = {}; },
    f => { f.api.window.tabGroups = {activeTabGroup:{activeTab:{}}}; },
    f => { f.workspace.workspaceFolders = [{}]; f.changed(); },
    f => { f.started({id:'other'}); }
  ]) {
    const f = await entryFixture(t);
    let reads = 0;
    f.duringOpen = doc => { reads++; change(f, doc); };
    assert.equal(await f.run(), false);
    assert.equal(reads, 1);
    assert.deepEqual(f.ready, []);
    assert.deepEqual(f.stopped, [f.session]);
    assert.equal(f.product.entryStage, 'IDLE');
  }
});

test('ending a session or refusing readiness cannot start another launch', async t => {
  const f = await entryFixture(t);
  f.duringOpen = () => { f.ended(f.session); };
  assert.equal(await f.run(), false);
  assert.deepEqual(f.ready, []);
  assert.deepEqual(f.stopped, []);
  f.debug.activeDebugSession = undefined;
  delete f.duringOpen;
  f.beforeReady = () => { throw new Error('not ready'); };
  assert.equal(await f.run(), false);
  assert.equal(f.ready.length, 1);
  assert.deepEqual(f.stopped, [f.session]);
});

test('a cold workbench can resolve a reopened debug document after the first stop', async t => {
  const f = await entryFixture(t);
  assert.equal(await f.run(), true);
  const state = entry(f, f.session);
  const open = f.workspace.openTextDocument;
  let attempts = 0;
  f.workspace.openTextDocument = async uri => {
    assert.equal(uri, state.uri);
    if (!attempts++) {
      f.frameChanged();
      throw new Error('debug provider pending');
    }
    return open(uri);
  };
  await f.frameChanged();
  assert.equal(attempts, 2);
  assert.equal(state.requests.length, 1);
  assert.equal(state.shown.length, 1);
  assert.deepEqual(f.messages, []);
});

test('one immutable status and the verified native model avoid a second provider request', async t => {
  const f = await entryFixture(t);
  assert.deepEqual(Object.keys(f.product), ['entryStage']);
  assert.ok(Object.isFrozen(f.product));
  assert.equal(f.product.entryStage, 'IDLE');
  assert.equal(await f.run(), true);
  assert.equal(f.product.entryStage, 'PENDING');
  const state = entry(f, f.session);
  const stale = {...state.doc, uri:{...state.uri,query:'session=other&ref=1'}};
  f.workspace.textDocuments = [stale, {...state.doc,isClosed:true}, state.doc];
  const {editor} = openingEditor(f, state, 0, false);
  await f.frameChanged();
  assert.deepEqual(state.opened, []);
  assert.equal(state.shown.length, 1);
  assert.equal(state.shown[0][0], editor.document);
  assert.equal(f.product.entryStage, 'REVEALED');
  f.ended(f.session);
  assert.equal(f.product.entryStage, 'IDLE');
});

test('never bypass checks or replace an invalid existing model', async t => {
  for (const change of [{isDirty:true}, {languageId:'plaintext'}, {getText:() => 'private'}]) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    f.workspace.textDocuments = [{...state.doc,...change}];
    await f.frameChanged();
    await f.focusChanged();
    assert.deepEqual([state.opened,state.shown], [[],[]]);
    assert.equal(state.requests.length, 1);
    assert.equal(f.messages.length, 1);
    assert.equal(f.product.entryStage, 'MODEL');
  }
});

test('the initial session can regain focus once before display, never after conflicting navigation', async t => {
  for (const resume of ['same', 'sameCached', 'other', 'caller', 'late', 'lostTwice', 'project']) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    const original = f.debug.activeStackItem;
    const open = f.workspace.openTextDocument;
    f.workspace.openTextDocument = async uri => {
      f.debug.activeDebugSession = undefined;
      await f.focusChanged();
      f.workspace.openTextDocument = open;
      return open(uri);
    };
    await f.frameChanged();
    assert.equal(f.product.entryStage, 'FOCUS');
    assert.deepEqual(state.shown, []);
    if (resume === 'sameCached' || resume === 'lostTwice') f.workspace.textDocuments = [state.doc];
    if (resume === 'lostTwice') {
      const request = f.session.customRequest;
      f.session.customRequest = async (...args) => {
        f.debug.activeDebugSession = undefined;
        return request(...args);
      };
    }
    if (resume === 'other') {
      f.debug.activeDebugSession = {id:'different'};
      await f.focusChanged();
    }
    if (resume === 'caller') {
      f.debug.activeStackItem = {...original,frameId:original.frameId + 4};
      await f.frameChanged();
      f.debug.activeStackItem = original;
    }
    if (resume === 'project') f.changed();
    if (resume === 'late') {
      const now = Date.now();
      t.mock.method(Date, 'now', () => now + 2000);
    }
    f.debug.activeDebugSession = f.session;
    await f.focusChanged();
    f.debug.activeDebugSession = f.session;
    await f.focusChanged();
    const display = resume === 'same' || resume === 'sameCached';
    const retry = display || resume === 'lostTwice';
    assert.equal(state.requests.length, retry ? 2 : 1, resume);
    assert.equal(state.opened.length, resume === 'same' ? 2 : 1, resume);
    assert.equal(state.shown.length, display ? 1 : 0, resume);
    assert.deepEqual(f.messages, []);
    if (resume === 'late') t.mock.restoreAll();
  }
});

test('the deadline limits the wait for focus, not work after the same frame returns', async t => {
  const f = await entryFixture(t);
  assert.equal(await f.run(), true);
  const state = entry(f, f.session);
  const open = f.workspace.openTextDocument;
  f.workspace.openTextDocument = async uri => {
    f.debug.activeDebugSession = undefined;
    return open(uri);
  };
  await f.frameChanged();
  f.workspace.textDocuments = [state.doc];
  f.debug.activeDebugSession = f.session;
  const request = f.session.customRequest;
  f.session.customRequest = async (...args) => {
    const now = Date.now();
    t.mock.method(Date, 'now', () => now + 2000);
    await f.frameChanged();
    return request(...args);
  };
  await f.focusChanged();
  assert.equal(state.requests.length, 2);
  assert.deepEqual(state.opened, [state.uri]);
  assert.equal(state.shown.length, 1);
  assert.equal(f.product.entryStage, 'SHOW_RETURNED');
});

test('a returning session cannot replace a new selection in the same debug document', async t => {
  for (const action of ['caret', 'range', 'many']) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    const {editor,written,revealed} = openingEditor(f, state, action === 'caret' ? 2 : 0, true);
    const open = f.workspace.openTextDocument;
    f.workspace.openTextDocument = async uri => {
      f.debug.activeDebugSession = undefined;
      return open(uri);
    };
    await f.frameChanged();
    f.workspace.textDocuments = [state.doc];
    f.api.window.activeTextEditor = editor;
    if (action === 'range') editor.selections = [{active:{line:0,character:0},isEmpty:false}];
    if (action === 'many') editor.selections.push(editor.selection);
    f.debug.activeDebugSession = f.session;
    await f.focusChanged();
    assert.equal(f.product.entryStage, 'OTHER');
    assert.deepEqual([state.shown,written,revealed], [[],[],[]]);
    assert.deepEqual(state.opened, [state.uri]);
  }
});

test('a foreign session observed during resolution revokes a later return to the initial frame', async t => {
  const f = await entryFixture(t);
  assert.equal(await f.run(), true);
  const state = entry(f, f.session);
  const open = f.workspace.openTextDocument;
  f.workspace.openTextDocument = async uri => {
    f.debug.activeDebugSession = {id:'other'};
    await f.focusChanged();
    f.debug.activeDebugSession = f.session;
    await f.focusChanged();
    return open(uri);
  };
  await f.frameChanged();
  await f.focusChanged();
  assert.deepEqual(state.opened, [state.uri]);
  assert.deepEqual(state.shown, []);
  assert.equal(f.product.entryStage, 'GONE');
});

test('retry a transient thread-only focus only for the initial frame', async t => {
  for (const offset of [0,4]) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    const request = f.session.customRequest;
    const top = f.debug.activeStackItem;
    f.session.customRequest = async (...args) => {
      f.debug.activeStackItem = {session:f.session,threadId:1};
      f.session.customRequest = request;
      return request(...args);
    };
    await f.frameChanged();
    assert.deepEqual(state.opened, []);
    f.debug.activeStackItem = {...top,frameId:top.frameId+offset};
    await f.frameChanged();
    await f.focusChanged();
    assert.equal(state.shown.length, offset ? 0 : 1);
    assert.equal(state.requests.length, offset ? 1 : 2);
  }
});

test('do not retry after the session or authority changes during a missing-provider failure', async t => {
  for (const change of [f => f.ended(f.session), f => { f.workspace.isTrusted = false; },
    f => { f.debug.activeStackItem.frameId++; }]) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    let attempts = 0;
    f.workspace.openTextDocument = async () => {
      attempts++;
      change(f);
      throw new Error('resolution pending');
    };
    await f.frameChanged();
    await f.focusChanged();
    assert.equal(attempts, 1);
    assert.deepEqual(state.shown, []);
    assert.deepEqual(f.messages, []);
  }
});

test('reject a foreign source, wrong URI, unverified text and invalid coordinates', async t => {
  for (const [opened, change] of [
    [0,s => { s.source.path = 'Module.bsl'; }],
    [0,s => { s.source.path = '//Module.bsl'; }],
    [0,s => { s.source.path = '/tmp/Module.bsl'; }],
    [0,s => { s.source.sourceReference = 2; }],
    [0,s => { s.source.checksums[0].checksum = sha(entryText); }],
    [0,s => { s.uri.scheme = 'file'; }],
    [0,s => { s.uri.query = 'session=someone-else&ref=1'; }],
    [1,s => { s.doc.uri = {...s.uri, path:'other.bsl'}; }],
    [1,s => { s.doc.isDirty = true; }],
    [1,s => { s.doc.languageId = 'plaintext'; }],
    [1,s => { s.doc.getText = () => entryText.trimEnd(); }],
    [1,s => { s.frame.line = 5; }],
    [1,s => { s.frame.column = 900; }]
  ]) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    change(state);
    await f.frameChanged();
    assert.equal(state.opened.length, opened);
    assert.equal(state.shown.length, 0);
    assert.equal(f.messages.length, 1);
  }
});

test('show an offscreen active line and reduce multiple selections to the adapter location', async t => {
  for (const [visible, count] of [[false,1],[true,2]]) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    f.api.window.activeTextEditor = {document:state.doc, selection:{active:{line:1}},
      selections:Array(count).fill({}), visibleRanges:[{contains:() => visible}]};
    await f.frameChanged();
    assert.equal(state.shown.length, 1);
    assert.deepEqual(state.shown[0][1].selection.args, [1,4,1,4]);
  }
});

function openingEditor(f, state, line, visible, activate = true) {
  const revealed = [], written = [];
  f.api.Selection = class {
    constructor(l, c, endLine, endChar) {
      assert.equal(l, endLine);
      assert.equal(c, endChar);
      this.active = {line:l, character:c};
      this.isEmpty = true;
    }
    isEqual(other) {
      return this.isEmpty === other.isEmpty && this.active.line === other.active.line &&
        this.active.character === other.active.character;
    }
  };
  f.api.TextEditorRevealType = {InCenterIfOutsideViewport:2};
  const cursor = new f.api.Selection(line, 0, line, 0);
  const editor = {document:state.doc, selections:[cursor], visibleRanges:[{contains:() => visible}],
    get selection() { return this.selections[0]; },
    set selection(s) { written.push(s.active); this.selections = [s]; },
    revealRange:(range, how) => revealed.push([range.args, how])};
  f.api.window.showTextDocument = async (doc, options) => {
    state.shown.push([doc, options]);
    if (activate) f.api.window.activeTextEditor = editor;
    return editor;
  };
  return {editor, written, revealed};
}

async function nativeTabFixture(t, {relative = false, absent = false, previous = false} = {}) {
  const f = await entryFixture(t);
  const {window} = f.api;
  f.api.TabInputText = class { constructor(uri) { this.uri = uri; } };
  const group = {viewColumn:2, isActive:true, tabs:[]};
  const makeTab = uri => ({input:new f.api.TabInputText(uri), group,
    get isActive() { return group.activeTab === this; }});
  const other = makeTab({scheme:'file', path:'/other.txt'});
  if (previous) {
    group.activeTab = other;
    group.tabs.push(other);
  }
  window.tabGroups = {
    all:[group], activeTabGroup:group,
    onDidChangeTabs:event(f, 'tabsChanged'), onDidChangeTabGroups:event(f, 'groupsChanged')
  };
  assert.equal(await f.run(), true);
  const state = entry(f, f.session);
  if (relative) state.doc.uri = {...state.uri, path:state.uri.path.slice(1)};
  const tab = makeTab(state.doc.uri);
  if (!absent) {
    group.activeTab = tab;
    group.tabs.push(tab);
  }
  const select = next => {
    const changed = group.activeTab ? [group.activeTab] : [];
    const opened = group.tabs.includes(next) ? [] : [next];
    if (!opened.length) changed.push(next);
    group.tabs.push(...opened);
    group.activeTab = next;
    return f.tabsChanged({opened, changed, closed:[]});
  };
  t.mock.timers.enable({apis:['setTimeout']});
  const pending = f.frameChanged();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(f.product.entryStage, 'WAIT_TAB');
  assert.deepEqual([state.opened, state.shown], [[], []]);
  return {f, state, group, tab, other, select, pending};
}

function nativeTabFinished(f, state, messages = []) {
  assert.equal(state.requests.length, 1);
  for (const name of ['editorChanged', 'selectionChanged', 'tabsChanged', 'groupsChanged'])
    assert.equal(f[name].listeners.size, 0);
  assert.equal(f.frameChanged.listeners.size, 1);
  assert.equal(f.focusChanged.listeners.size, 1);
  assert.deepEqual(f.messages, messages);
}

test('let a pending workbench tab become a verified visible editor without competing requests', async t => {
  const {f, state, pending} = await nativeTabFixture(t, {relative:true});
  const {editor} = openingEditor(f, state, 1, true);
  f.workspace.textDocuments = [state.doc];
  f.api.window.activeTextEditor = editor;
  await f.editorChanged(editor);
  await pending;
  assert.equal(f.product.entryStage, 'NATIVE');
  assert.deepEqual([state.opened, state.shown], [[], []]);
  nativeTabFinished(f, state);
});

test('an unresolved native tab gets one fallback in its own column and exact debug URI', async t => {
  const {f, state, pending} = await nativeTabFixture(t, {relative:true});
  const {written} = openingEditor(f, state, 0, false);
  t.mock.timers.tick(600);
  await pending;
  assert.deepEqual(state.opened, [state.doc.uri]);
  assert.equal(state.shown.length, 1);
  assert.equal(state.shown[0][1].viewColumn, 2);
  assert.deepEqual(written, [{line:1, character:4}]);
  assert.equal(f.product.entryStage, 'REVEALED');
  nativeTabFinished(f, state);
});

for (const previous of [true, false]) {
  for (const activate of [true, false]) {
    test(`inactive module tab waits for activation, previous=${previous}, activate=${activate}`, async t => {
      const {f, state, group, tab, select, pending} = await nativeTabFixture(t, {absent:true, previous});
      group.tabs.push(tab);
      await f.tabsChanged({opened:[tab], changed:[], closed:[]});
      t.mock.timers.tick(599);
      await new Promise(resolve => setImmediate(resolve));
      assert.equal(f.product.entryStage, 'WAIT_TAB');
      assert.deepEqual([state.opened, state.shown], [[], []]);
      const {written} = openingEditor(f, state, 0, false);
      if (activate) await select(tab);
      t.mock.timers.tick(1);
      await pending;
      await f.frameChanged();
      assert.equal(f.product.entryStage, activate ? 'REVEALED' : 'TAB_CHANGED');
      assert.deepEqual(state.opened, activate ? [state.uri] : []);
      assert.equal(state.shown.length, activate ? 1 : 0);
      if (activate) assert.equal(state.shown[0][1].viewColumn, group.viewColumn);
      assert.deepEqual(written, activate ? [{line:1, character:4}] : []);
      nativeTabFinished(f, state);
    });
  }
}

for (const kind of ['switch back', 'late match', 'late relative']) {
  test('recheck the module tab during a pending model request, ' + kind, async t => {
    const {f, state, group, tab, other, select, pending} =
      await nativeTabFixture(t, {absent:kind !== 'switch back'});
    const {written} = openingEditor(f, state, 0, false);
    let release;
    const ready = new Promise(resolve => { release = resolve; });
    f.workspace.openTextDocument = async uri => {
      state.opened.push(uri);
      await ready;
      return state.doc;
    };
    t.mock.timers.tick(600);
    await new Promise(resolve => setImmediate(resolve));
    assert.equal(f.product.entryStage, 'OPEN');
    assert.deepEqual(state.opened, [state.uri]);
    if (kind === 'switch back') await select(other);
    if (kind === 'late relative') tab.input = new f.api.TabInputText({...state.uri, path:state.uri.path.slice(1)});
    await select(tab);
    assert.deepEqual(state.shown, []);
    release();
    await pending;
    await f.frameChanged();
    const show = kind === 'late match';
    assert.equal(f.product.entryStage, show ? 'REVEALED' : 'TAB_CHANGED');
    assert.deepEqual(state.opened, [state.uri]);
    assert.equal(state.shown.length, show ? 1 : 0);
    if (show) assert.equal(state.shown[0][1].viewColumn, group.viewColumn);
    assert.deepEqual(written, show ? [{line:1, character:4}] : []);
    nativeTabFinished(f, state);
  });
}

for (const kind of ['switch', 'group', 'close', 'selection', 'editor', 'frame']) {
  test('abandon a pending source tab after a competing ' + kind, async t => {
    const {f, state, group, tab, other, select, pending} = await nativeTabFixture(t);
    if (kind === 'switch') {
      await select(other);
      await select(tab);
    } else if (kind === 'group') {
      const groups = f.api.window.tabGroups;
      const next = {viewColumn:1, isActive:true, tabs:[]};
      groups.all.unshift(next);
      group.isActive = false;
      groups.activeTabGroup = next;
      await f.groupsChanged({opened:[next], changed:[group], closed:[]});
      group.isActive = true;
      next.isActive = false;
      groups.activeTabGroup = group;
      await f.groupsChanged({opened:[], changed:[group, next], closed:[]});
    } else if (kind === 'close') {
      group.activeTab = undefined;
      group.tabs.length = 0;
      await f.tabsChanged({opened:[], changed:[], closed:[tab]});
    } else if (kind === 'selection') {
      await f.selectionChanged({textEditor:{document:state.doc}, kind:2});
    } else if (kind === 'editor') {
      f.api.window.activeTextEditor = {document:{uri:{scheme:'file'}}};
      await f.editorChanged(f.api.window.activeTextEditor);
      delete f.api.window.activeTextEditor;
    } else {
      f.debug.activeStackItem.frameId += 1;
      await f.frameChanged();
      f.debug.activeStackItem.frameId -= 1;
    }
    await pending;
    await f.frameChanged();
    assert.equal(f.product.entryStage, kind === 'frame' ? 'GONE' : 'TAB_CHANGED');
    assert.deepEqual([state.opened, state.shown], [[], []]);
    nativeTabFinished(f, state);
  });
}

async function delayedEditor(t, previous) {
  const f = await entryFixture(t);
  f.api.window.activeTextEditor = previous;
  assert.equal(await f.run(), true);
  const state = entry(f, f.session);
  const result = openingEditor(f, state, 0, false, false);
  f.activateEditor = editor => {
    f.api.window.activeTextEditor = editor;
    return f.editorChanged(editor);
  };
  const pending = f.frameChanged();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(f.editorChanged.listeners.size, 1);
  return {f, state, pending, ...result};
}

async function checkFinished({f, state, pending}) {
  await pending;
  assert.equal(f.editorChanged.listeners.size, 0);
  assert.equal(f.selectionChanged.listeners.size, 0);
  assert.equal(f.frameChanged.listeners.size, 1);
  assert.equal(f.focusChanged.listeners.size, 1);
  await f.frameChanged();
  assert.deepEqual(state.opened, [state.uri]);
  assert.equal(state.shown.length, 1);
}

test('a later active-editor event completes the original display once', async t => {
  for (const prior of [undefined, {document:{}}]) {
    const delayed = await delayedEditor(t, prior);
    const {f, editor, written, revealed} = delayed;
    assert.deepEqual(written, []);
    await f.activateEditor(editor);
    await checkFinished(delayed);
    assert.deepEqual(written, [{line:1, character:4}]);
    assert.deepEqual(revealed, [[[1,4,1,4],2]]);
    assert.deepEqual(f.messages, []);
  }
});

test('a late editor cannot reclaim a tab, a changed selection or a different frame', async t => {
  for (const interrupt of [
    f => f.activateEditor({document:{}}),
    f => { f.debug.activeStackItem.frameId++; f.frameChanged(); },
    f => { f.debug.activeStackItem = {session:f.session, threadId:1}; f.frameChanged(); },
    f => { f.debug.activeDebugSession = undefined; f.focusChanged(); },
    (f,e) => f.selectionChanged({textEditor:e, kind:1}),
    (f,e) => { e.selections = [new f.api.Selection(2,0,2,0)]; },
    (f,e) => { e.document.version = 2; }
  ]) {
    const delayed = await delayedEditor(t);
    const {f, editor, written, revealed} = delayed;
    const frame = {...f.debug.activeStackItem};
    interrupt(f, editor);
    f.debug.activeStackItem = frame;
    f.debug.activeDebugSession = f.session;
    await f.activateEditor(editor);
    await checkFinished(delayed);
    assert.deepEqual(written, []);
    assert.deepEqual(revealed, []);
    assert.deepEqual(f.messages, []);
  }
});

test('missing editor activation has a deadline and reports the failure once', async t => {
  t.mock.timers.enable({apis:['setTimeout']});
  const delayed = await delayedEditor(t);
  const {f, editor, written, revealed} = delayed;
  t.mock.timers.tick(1499);
  assert.equal(f.editorChanged.listeners.size, 1);
  t.mock.timers.tick(1);
  await checkFinished(delayed);
  await f.activateEditor(editor);
  assert.equal(f.product.entryStage, 'ACTIVATION_TIMEOUT');
  assert.equal(f.messages.length, 1);
  assert.deepEqual(written, []);
  assert.deepEqual(revealed, []);
});

const displayRefusal = 'Не удалось открыть проверенный исходник учебной накладной.';
const lostEditor = ' because another editor opened in the meantime.';

for (const code of ['NO_PANE', 'LOST_EDITOR']) {
  for (const suffix of ['', '_AWAY', '_VISIBLE', '_BLUR']) {
    test('record the display rejection once at the time of failure, ' + code + suffix, async t => {
      const {f, state, tab, other, select, pending} = await nativeTabFixture(t, {relative:code === 'LOST_EDITOR'});
      const {window} = f.api;
      const uri = 'debug:' + state.doc.uri.path + '?session%3D' + f.session.id + '%26ref%3D1';
      state.doc.uri.toString = () => uri;
      window.showTextDocument = async (...args) => {
        state.shown.push(args);
        // An away tab takes precedence over visibility, then window focus.
        window.state = {focused:suffix === ''};
        window.visibleTextEditors = [{document:['_AWAY', '_VISIBLE'].includes(suffix) ? state.doc : {...state.doc}}];
        if (suffix === '_AWAY') await select(other);
        throw new Error('Could NOT open editor for "' + uri + '"' + (code === 'NO_PANE' ? '.' : lostEditor));
      };
      t.mock.timers.tick(600);
      await pending;
      if (suffix === '_AWAY') await select(tab);
      window.state = {focused:true};
      window.visibleTextEditors = [];
      await f.frameChanged();
      await f.focusChanged();
      assert.equal(f.product.entryStage, code + suffix);
      assert.deepEqual(state.opened, [state.doc.uri]);
      assert.equal(state.shown.length, 1);
      nativeTabFinished(f, state, [displayRefusal]);
    });
  }
}

test('an unchanged previous tab does not imply navigation after a display failure', async t => {
  const {f, state, pending} = await nativeTabFixture(t, {absent:true, previous:true});
  state.doc.uri.toString = () => 'debug:/Module.bsl?session%3Ddebug-1%26ref%3D1';
  f.api.window.showTextDocument = async (...args) => {
    state.shown.push(args);
    throw new Error('Could NOT open editor for "' + state.doc.uri.toString() + '".');
  };
  t.mock.timers.tick(600);
  await pending;
  assert.equal(f.product.entryStage, 'NO_PANE');
  assert.equal(state.shown.length, 1);
  nativeTabFinished(f, state, [displayRefusal]);
});

test('only exact asynchronous host errors for this document receive a specific code', async t => {
  const uri = 'debug:/Module.bsl?session%3Ddebug-1%26ref%3D1';
  const prefix = 'Could NOT open editor for "' + uri + '"';
  const synchronous = new Error(prefix + '.');
  for (const error of [
    new Error(prefix + '.\nprivate'),
    new Error(prefix + lostEditor + ' '),
    new Error(prefix.replace('debug-1', 'other') + '.'),
    new Error(prefix.replace('/Module.bsl', 'Module.bsl') + lostEditor),
    {message:{toString:() => prefix + '.'}},
    {get message() { throw new Error('private'); }},
    null,
    synchronous
  ]) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    state.doc.uri.toString = () => uri;
    f.api.window.showTextDocument = (...args) => {
      state.shown.push(args);
      if (error === synchronous) throw error;
      return Promise.reject(error);
    };
    await checkFinished({f, state, pending:f.frameChanged()});
    assert.equal(f.product.entryStage, error === synchronous ? 'SHOW_THROW' : 'SHOW_REJECTED');
    assert.deepEqual(f.messages, [displayRefusal]);
  }
});

test('a rejected display or thread-only focus during display never reopens the source', async t => {
  for (const reject of [true, false]) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    const frame = f.debug.activeStackItem;
    const show = f.api.window.showTextDocument;
    f.api.window.showTextDocument = async (...args) => {
      await show(...args);
      if (reject) throw new Error('display refused');
      f.debug.activeStackItem = {session:f.session, threadId:1};
    };
    await f.frameChanged();
    f.debug.activeStackItem = frame;
    await checkFinished({f, state});
    assert.equal(f.messages.length, reject ? 1 : 0);
    assert.equal(f.product.entryStage, reject ? 'SHOW_REJECTED' : 'SHOW_RETURNED');
  }
});

test('complete a cold reveal once and leave a native visible selection alone', async t => {
  for (const [line, visible, writes, reveals] of [[0,true,1,1], [1,false,0,1], [1,true,0,0], [2,false,0,0]]) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    const {written, revealed} = openingEditor(f, state, line, visible);
    await f.frameChanged();
    await f.focusChanged();
    assert.equal(state.shown.length, 1);
    assert.deepEqual(written, writes ? [{line:1, character:4}] : []);
    assert.deepEqual(revealed, reveals ? [[[1,4,1,4],2]] : []);
    assert.deepEqual(f.messages, []);
  }
});

test('never move the caret after a late change of focus, selection, session or source', async t => {
  for (const change of [
    f => { f.api.window.activeTextEditor = {document:{}}; },
    f => { f.debug.activeStackItem.frameId++; },
    f => { f.workspace.isTrusted = false; },
    (f,e) => { e.document = {}; },
    (f,e) => { e.document.isDirty = true; },
    (f,e) => { e.document.version = 2; },
    (f,e) => { e.document.languageId = 'plaintext'; },
    (f,e) => { e.selections.push(e.selection); },
    (f,e) => { e.selection.isEmpty = false; }
  ]) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    const {written, revealed} = openingEditor(f, state, 0, false);
    const show = f.api.window.showTextDocument;
    f.api.window.showTextDocument = async (...args) => {
      const editor = await show(...args);
      change(f, editor);
      return editor;
    };
    await f.frameChanged();
    assert.equal(state.shown.length, 1);
    assert.deepEqual(written, []);
    assert.deepEqual(revealed, []);
    assert.deepEqual(f.messages, []);
  }
});

test('a changed active frame or a terminated launch cannot open a stale document', async t => {
  for (const change of [f => f.ended(f.session), f => { f.debug.activeStackItem.frameId++; }]) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    const request = f.session.customRequest;
    f.session.customRequest = async (...args) => {
      change(f);
      return request(...args);
    };
    await f.frameChanged();
    assert.equal(state.requests.length, 1);
    assert.deepEqual(state.opened, []);
    assert.deepEqual(state.shown, []);
    assert.deepEqual(f.messages, []);
  }
});

test('never displace another editor, a native reveal, or a different session during entry', async t => {
  for (const change of [
    f => f.ended(f.session),
    f => { f.debug.activeStackItem.frameId++; },
    f => { f.debug.activeDebugSession = {id:'elsewhere'}; },
    f => { f.workspace.isTrusted = false; },
    f => { f.changed(); },
    f => { f.api.window.activeTextEditor = {document:{}}; },
    (f,s) => { f.api.window.activeTextEditor = {document:s.doc, selection:{active:{line:1}},
      selections:[{}], visibleRanges:[{contains:() => true}]}; }
  ]) {
    const f = await entryFixture(t);
    assert.equal(await f.run(), true);
    const state = entry(f, f.session);
    const open = f.workspace.openTextDocument;
    f.workspace.openTextDocument = async uri => {
      change(f,state);
      return open(uri);
    };
    await f.frameChanged();
    assert.deepEqual(state.opened, [state.uri]);
    assert.deepEqual(state.shown, []);
    assert.deepEqual(f.messages, []);
  }
});

if (!windows) test('Linux requires executable permissions and plain files and directories', async t => {
  const nonExecutable = await fixture(t, {mode:0o644});
  assert.equal(await nonExecutable.run(), false);
  assert.equal(nonExecutable.requests.length, 0);
  for (const name of ['bin', 'data/expense.json', 'inputs.json']) {
    const f = await fixture(t);
    const original = path.join(f.root, name);
    const alias = path.join(f.root, 'moved');
    await fs.rename(original, alias);
    await fs.symlink(alias, original);
    assert.equal(await f.run(), false);
    assert.equal(f.requests.length, 0);
  }
});
