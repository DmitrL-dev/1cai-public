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
const registration = () => ({dispose() {}});

async function fixture(t, options = {}) {
  const profile = await fs.mkdtemp(path.join(await fs.realpath(os.tmpdir()), 'expense debug-'));
  t.after(() => fs.rm(profile, {recursive:true, force:true}));
  const root = path.join(profile, 'extensions', 'rentgen.expense-debug-0.0.1');
  await fs.mkdir(root, {recursive:true});
  const cli = path.join(root, 'bin', windows ? 'rentgen-expense.exe' : 'rentgen-expense');
  const input = path.join(root, 'data', 'expense.json');
  const manifest = path.join(root, 'inputs.json');
  const pins = {schema:1, platform:system + '-x64', cli_sha256:sha('test bytes'),
    scenario_sha256:sha('scenario'), source_sha256:sha('source'), ...options.pins};
  await fs.mkdir(path.dirname(cli));
  await fs.mkdir(path.dirname(input));
  await fs.writeFile(cli, 'test bytes', {mode:options.mode ?? 0o755});
  await fs.writeFile(input, 'scenario');
  const json = JSON.stringify(pins);
  await fs.writeFile(manifest, options.duplicate ? '{"schema":2,' + json.slice(1) : options.raw ?? json);
  const f = {root, cli, input, manifest, pins, requests:[], adapters:[], messages:[], stopped:[]};
  const workspace = {isTrusted:true, onDidChangeWorkspaceFolders(fn) { f.changed = fn; return registration(); }};
  const debug = {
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
      if (options.early) f.started(session);
      await f.beforeDescriptor?.(session);
      await f.descriptor(session, options.executable);
      await f.afterDescriptor?.(session);
      if (!options.early) f.started(session);
      debug.activeDebugSession = session;
      return true;
    }
  };
  const api = {
    debug, workspace, env:{uiKind:1}, UIKind:{Desktop:1}, ExtensionMode:{Production:1},
    window:{showErrorMessage(text) {
      f.messages.push(text);
      // A command refusal must not wait for the user to dismiss a toast.
      return new Promise(() => {});
    }},
    commands:{registerCommand(id, run) {
      assert.equal(id, command);
      f.run = run;
      return registration();
    }},
    DebugAdapterExecutable:class {
      constructor(file, args, opts) { f.adapters.push({file, args, opts}); }
    }
  };
  const context = {subscriptions:[], extensionMode:1, extensionPath:root,
    extensionUri:{scheme:'file', fsPath:root}, extension:{id:'rentgen.expense-debug', packageJSON:pkg},
    ...options.context};
  options.adjustPaths?.(context, root);
  const extension = {};
  load(extension, name => name === 'vscode' ? api : require(name), root,
    {platform:system, arch:options.arch ?? 'x64', env:{
      PATH:path.join(profile, 'other'), RENTGEN_EXPENSE_PROFILE:path.join(profile, 'observer'),
      RENTGEN_EXPENSE_EXTENSION:path.join(profile, 'other'), RENTGEN_EXPENSE_CLI_SHA256:sha('other')
    }});
  await extension.activate(context);
  t.after(() => context.subscriptions.reverse().forEach(item => item.dispose()));
  return Object.assign(f, {api, workspace, debug});
}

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
      stopOnEntry:true, scenarioSha256:f.pins.scenario_sha256, sourceSha256:f.pins.source_sha256,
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
      {request:'attach'}, {rentgenTicket:'wrong'}, {sourceSha256:sha('wrong')}]) {
      refused.push(f.resolve(undefined, {...value, ...extra}));
    }
  };
  assert.equal(await f.run(), true);
  assert.equal(refused.length, 13);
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
